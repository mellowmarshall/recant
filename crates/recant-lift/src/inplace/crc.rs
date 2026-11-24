//! The reflected-CRC bit step of an in-place loop (#749): LLVM's
//! `x' = (x >> 1) ^ (c ? K : 0)` with `c = (x & 1) ^ d` and bit 31 of the
//! constant `K` set, in one of the two forms rustc gives for RV32IM.
//!
//! - **Form A** (`crc32::checksum`, `kernels::crc32::checksum`):
//!   `%s = lshr i32 %u, 1`, `%l = trunc i32 %u to i1`,
//!   `%c = xor i1 %l, %d` (either order), `%y = xor i32 %s, K` (either
//!   order), and the step's last instruction `select i1 %c, i32 %y, i32 %s`.
//! - **Form B** (`suite::checksum::crc32c_word`): `%a = and i32 %u, 1`
//!   (either order), `%s = lshr i32 %u, 1`, `%z = icmp eq i32 %a, 0` (either
//!   order), `%m = select i1 %z, i32 0, i32 K`, and the step's last
//!   instruction `xor i32 %m, %s` (either order). Here `d` is none.
//!
//! The shift drops bit 0, so the step alone is not a bijection of `x`: the
//! lifter refused it as lossy. With `c` in bit 31 it is one. The step is
//! `crate::rules::crc_step` on `u`'s state variable `x` and a clean
//! temporary `t`: `[x ^= d;] x rotr= 1; t ^= x >> 31; x ^= (0 - t) & k;
//! t ^= x >> 31`, `k = K & 0x7fff_ffff`. The rotation puts `c` in bit 31;
//! `k` leaves bit 31 as it is, so the first `t ^=` sets `t` to `c` and the
//! second gives it 0 again; `x` ends as `(u >> 1) ^ (c ? K : 0)`.
//!
//! The step is taken only where it is an update in place: `x` holds `u`
//! now, `u` and every other instruction of the step are read by no later
//! instruction, phi or terminator (`Walk::dies_at`), and `d`'s read does
//! not read `x` or a temporary of the loop. The step's other instructions
//! stay pure (`super::Loc::Pure`) under their own rules; only the last
//! instruction updates `x`. When two or more steps of one body share `k`,
//! one more clean temporary `kp` holds it, set right before the loop and
//! given back its 0 right after it ([`hoisted`], `super::temps`).

use super::{Loc, LoopCtx};
use crate::error::Error;
use crate::llvm::{Bin, Block, Inst, Op, Operand, Pred};
use crate::ops;
use crate::walk::Walk;
use recant_syntax::ast::Expr;

/// The high bit the polynomial must have.
const TOP: u32 = 0x8000_0000;

/// A reflected-CRC step read at its last instruction.
pub(super) struct Shape {
    /// The value the step shifts (a value a state variable holds).
    pub(super) u: String,
    /// The control bit's other operand (Form A), or none (Form B).
    pub(super) d: Option<Operand>,
    /// The polynomial's low 31 bits.
    pub(super) k: u32,
    /// The step's other instructions.
    pub(super) parts: Vec<String>,
}

/// The instruction of `blk` before `i` that defines `o`.
pub(super) fn def<'a>(blk: &'a Block, i: usize, o: &Operand) -> Option<&'a Inst> {
    let Operand::Local(n) = o else { return None };
    blk.insts[..i].iter().find(|d| d.name == *n)
}

/// `o` as `lshr i32 u, 1`: `u`.
fn halved<'a>(blk: &'a Block, i: usize, o: &Operand) -> Option<&'a str> {
    match def(blk, i, o) {
        Some(Inst {
            width: 32,
            op: Op::Bin(Bin::Lshr, Operand::Local(u), Operand::Const(1)),
            ..
        }) => Some(u),
        _ => None,
    }
}

fn name(o: &Operand) -> String {
    match o {
        Operand::Local(n) => n.clone(),
        _ => String::new(),
    }
}

/// Instruction `i` of `blk` as the last instruction of a reflected-CRC
/// step (module doc), if it is one.
pub(super) fn shape(blk: &Block, i: usize) -> Option<Shape> {
    let fin = &blk.insts[i];
    if fin.width != 32 {
        return None;
    }
    match &fin.op {
        Op::Select(c, y, s) => form_a(blk, i, c, y, s),
        Op::Bin(Bin::Xor, a, b) => form_b(blk, i, a, b).or_else(|| form_b(blk, i, b, a)),
        _ => None,
    }
}

fn form_a(blk: &Block, i: usize, c: &Operand, y: &Operand, s: &Operand) -> Option<Shape> {
    let u = halved(blk, i, s)?;
    let big = match &def(blk, i, y)?.op {
        Op::Bin(Bin::Xor, a, Operand::Const(k)) | Op::Bin(Bin::Xor, Operand::Const(k), a)
            if a == s =>
        {
            *k
        }
        _ => return None,
    };
    let ci = def(blk, i, c)?;
    let Op::Bin(Bin::Xor, p, q) = &ci.op else {
        return None;
    };
    if ci.width != 1 || big & TOP == 0 || def(blk, i, y)?.width != 32 {
        return None;
    }
    let lsb = |o: &Operand| matches!(def(blk, i, o), Some(Inst { width: 1, arg_width: 32, op: Op::Trunc(Operand::Local(v)), .. }) if v == u);
    let (l, d) = match (lsb(p), lsb(q)) {
        (true, false) => (p, q),
        (false, true) => (q, p),
        _ => return None,
    };
    Some(Shape {
        u: u.to_string(),
        d: Some(d.clone()),
        k: big & crate::rules::CRC_LOW,
        parts: vec![name(s), name(y), name(c), name(l)],
    })
}

fn form_b(blk: &Block, i: usize, m: &Operand, s: &Operand) -> Option<Shape> {
    let u = halved(blk, i, s)?;
    let mi = def(blk, i, m)?;
    let Op::Select(z, Operand::Const(0), Operand::Const(big)) = &mi.op else {
        return None;
    };
    let zi = def(blk, i, z)?;
    let a = match &zi.op {
        Op::Icmp(Pred::Eq, a, Operand::Const(0)) | Op::Icmp(Pred::Eq, Operand::Const(0), a) => a,
        _ => return None,
    };
    let ai = def(blk, i, a)?;
    let one = match &ai.op {
        Op::Bin(Bin::And, Operand::Local(v), Operand::Const(1))
        | Op::Bin(Bin::And, Operand::Const(1), Operand::Local(v)) => v == u,
        _ => false,
    };
    if !one || mi.width != 32 || ai.width != 32 || zi.arg_width != 32 || big & TOP == 0 {
        return None;
    }
    Some(Shape {
        u: u.to_string(),
        d: None,
        k: big & crate::rules::CRC_LOW,
        parts: vec![name(s), name(m), name(z), name(a)],
    })
}

/// The `k` that two or more reflected-CRC steps of `blk` share, if one
/// does (the one most steps share; the smallest on a tie): one clean
/// temporary holds it through the body.
pub(super) fn hoisted(blk: &Block) -> Option<u32> {
    let mut ks: Vec<u32> = (0..blk.insts.len())
        .filter_map(|i| shape(blk, i).map(|s| s.k))
        .collect();
    ks.sort_unstable();
    let mut best: Option<(usize, u32)> = None;
    for k in &ks {
        let n = ks.iter().filter(|x| *x == k).count();
        if n >= 2 && best.is_none_or(|(m, _)| n > m) {
            best = Some((n, *k));
        }
    }
    best.map(|(_, k)| k)
}

impl Walk<'_> {
    /// Instruction `i` of loop block `b` as a reflected-CRC step in place
    /// (module doc): the state variable, `d`'s read and the step's shape;
    /// `None` if it is not one. `temps` are the body's clean temporaries,
    /// which `d` must not read (the
    /// control bit's and `kp`; it reads the load's).
    pub(super) fn crc(
        &self,
        b: usize,
        i: usize,
        ctx: &LoopCtx,
        (frozen, temps): (&[String], &[String]),
    ) -> Result<Option<(String, Option<Expr>, Shape)>, Error> {
        let Some(sh) = shape(&self.f.blocks[b], i) else {
            return Ok(None);
        };
        let Some(Loc::Version(x)) = ctx.loc.get(&sh.u) else {
            return Ok(None);
        };
        let live = |n: &str| self.dies_at(n, b, i);
        if ctx.cur.get(x) != Some(&sh.u)
            || frozen.contains(x)
            || !live(&sh.u)
            || !sh.parts.iter().all(|p| live(p))
        {
            return Ok(None);
        }
        let d = match &sh.d {
            Some(d) => {
                let e = self.read(d, Some(ctx))?.e;
                if ops::reads(&e, x) || temps.iter().any(|t| ops::reads(&e, t)) {
                    return Ok(None);
                }
                Some(e)
            }
            None => None,
        };
        Ok(Some((x.clone(), d, sh)))
    }
}
