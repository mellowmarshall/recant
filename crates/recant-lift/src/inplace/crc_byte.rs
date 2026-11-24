//! The reflected-CRC byte step of an in-place loop (#765): eight Form-A
//! reflected-CRC bit steps (`super::crc`) in a row whose data bits are
//! bits 0 to 7, LSB first, of one byte `%b` that the body loaded
//! (`kernels::crc32::checksum`, `recant_workloads::crc32::checksum`).
//!
//! - **The steps**: step `m`'s last instruction ends a Form-A step of the
//!   value step `m - 1` ended with (step 0 of a value a state variable
//!   holds), all with the same `k`.
//! - **The data bits**: step `m`'s `d` is bit `m` of the same `i8` value
//!   `%b`: `trunc i8 %b to i1` (bit 0), `icmp slt i8 %b, 0` (bit 7), or
//!   `icmp ne (and i8 %b, 1 << m), 0` (either operand order). `%b` is a
//!   width-8 load of the block whose bracket (`super::temps`) is open, so
//!   its temporary `bv` holds the byte zero-extended (rule `load`).
//! - **Contiguity**: from step 0's last instruction to step 7's, every
//!   instruction is one of the steps' or of the data bits'.
//!
//! Then the 8 steps are `crate::rules::crc_byte`: `x ^= bv` once, then 8
//! zero-data steps (33 statements, not 8 × 5 = 40). Bit `m` of `bv` xored
//! into `x` up front reaches bit 0 at step `m`, where the step with data
//! would xor it into its control bit. The steps' last instructions but the
//! last stay pure (no statement, `x` holds step 0's `u`); every value of
//! the chain but the last dies by step 7, so no read sees them. Step 7's
//! last instruction emits the 33 statements and updates `x`.

use super::crc::{self, def};
use super::temps::Temps;
use super::{Loc, LoopCtx};
use crate::llvm::{Bin, Block, Op, Operand, Pred};
use crate::ops;
use crate::walk::Walk;
use recant_syntax::ast::Stmt;
use std::collections::HashSet;

/// A byte chain taken at its first step (module doc).
pub(super) struct Chain {
    /// The steps' last instructions, in order.
    fins: [usize; 8],
    /// The state variable.
    x: String,
    /// The byte's temporary.
    bv: String,
    /// The polynomial's low 31 bits.
    k: u32,
}

fn local(o: &Operand) -> Option<String> {
    match o {
        Operand::Local(n) => Some(n.clone()),
        _ => None,
    }
}

/// `d` (an operand of instruction `i` of `blk`) as bit `m` of an `i8`
/// value (module doc): the value, and the extract's instructions.
fn bit(blk: &Block, i: usize, d: &Operand, m: u32) -> Option<(String, Vec<String>)> {
    let di = def(blk, i, d)?;
    if di.width != 1 || di.arg_width != 8 {
        return None;
    }
    match &di.op {
        Op::Trunc(b) if m == 0 => return Some((local(b)?, vec![di.name.clone()])),
        Op::Icmp(Pred::Slt, b, Operand::Const(0)) if m == 7 => {
            return Some((local(b)?, vec![di.name.clone()]));
        }
        _ => {}
    }
    let a = match &di.op {
        Op::Icmp(Pred::Ne, a, Operand::Const(0)) | Op::Icmp(Pred::Ne, Operand::Const(0), a) => a,
        _ => return None,
    };
    let ai = def(blk, i, a)?;
    let b = match &ai.op {
        Op::Bin(Bin::And, b, Operand::Const(c)) | Op::Bin(Bin::And, Operand::Const(c), b)
            if *c == 1 << m && ai.width == 8 =>
        {
            b
        }
        _ => return None,
    };
    Some((local(b)?, vec![di.name.clone(), ai.name.clone()]))
}

/// The byte chain whose step 0 ends at instruction `i0` of `blk` (module
/// doc): the steps' last instructions, `%b`, `k` and the instructions
/// that must die by step 7.
fn chain(blk: &Block, i0: usize) -> Option<([usize; 8], String, u32, Vec<String>)> {
    let mut fins = [i0; 8];
    let (mut b, mut k) = (None::<String>, None::<u32>);
    let mut allowed = HashSet::new();
    let mut dead = Vec::new();
    for m in 0..8 {
        let i = match m {
            0 => i0,
            _ => {
                let prev = &blk.insts[fins[m - 1]].name;
                (fins[m - 1] + 1..blk.insts.len())
                    .find(|&j| crc::shape(blk, j).is_some_and(|s| s.u == *prev))?
            }
        };
        let sh = crc::shape(blk, i)?;
        let (bn, names) = bit(blk, i, sh.d.as_ref()?, m as u32)?;
        if *b.get_or_insert(bn.clone()) != bn || *k.get_or_insert(sh.k) != sh.k {
            return None;
        }
        fins[m] = i;
        allowed.extend(names);
        allowed.extend(sh.parts.iter().cloned());
        allowed.insert(blk.insts[i].name.clone());
        dead.push(sh.u);
        dead.extend(sh.parts);
    }
    let in_chain = |n: &String| allowed.contains(n);
    if !blk.insts[i0..=fins[7]].iter().all(|x| in_chain(&x.name)) {
        return None;
    }
    let b = b?;
    let ld = blk.insts[..i0].iter().find(|d| d.name == b)?;
    if !matches!(ld.op, Op::Load(..)) || ld.width != 8 {
        return None;
    }
    Some((fins, b, k?, dead))
}

impl Walk<'_> {
    /// Instruction `i` of loop block `b` in a byte chain (module doc),
    /// the chain `active` taken at its step 0: `true` when it is one of
    /// the steps' last instructions, which this walks (no statement until
    /// step 7's, then `crate::rules::crc_byte`'s 33).
    pub(super) fn crc_byte(
        &mut self,
        (b, i): (usize, usize),
        ctx: &mut LoopCtx,
        (frozen, temps, body): (&[String], &mut Temps, &mut Vec<Stmt>),
        active: &mut Option<Chain>,
    ) -> bool {
        if active.is_none() {
            *active = self.byte_chain((b, i), ctx, frozen, temps);
        }
        let f = self.f;
        let inst = &f.blocks[b].insts[i];
        let Some(m) = active
            .as_ref()
            .and_then(|c| c.fins.iter().position(|&j| j == i))
        else {
            return false;
        };
        if m < 7 {
            ctx.loc.insert(inst.name.clone(), Loc::Pure(i));
            return true;
        }
        let Some(c) = active.take() else {
            return false;
        };
        temps.close(Some(&c.x), ctx, body);
        let t = self.crc_temp(b, temps);
        let steps = crate::rules::crc_byte(&c.x, &t, ops::var(&c.bv), temps.k(c.k));
        body.extend(steps.into_iter().map(|s| self.at.place(s, inst.line)));
        ctx.cur.insert(c.x.clone(), inst.name.clone());
        ctx.loc.insert(inst.name.clone(), Loc::Version(c.x));
        true
    }

    /// The byte chain whose step 0 ends at instruction `i` of loop block
    /// `b`, if it is one in place: `x` holds step 0's `u` (not rotated),
    /// the byte's bracket is open on `bv`, and every value of the chain
    /// but the last dies by step 7.
    fn byte_chain(
        &self,
        (b, i): (usize, usize),
        ctx: &LoopCtx,
        frozen: &[String],
        temps: &Temps,
    ) -> Option<Chain> {
        let blk = &self.f.blocks[b];
        let (fins, bn, k, dead) = chain(blk, i)?;
        let u0 = crc::shape(blk, i)?.u;
        let Some(Loc::Version(x)) = ctx.loc.get(&u0) else {
            return None;
        };
        let bv = temps.open_b()?.to_string();
        let held = matches!(ctx.loc.get(&bn), Some(Loc::Version(v)) if *v == bv)
            && ctx.cur.get(&bv) == Some(&bn);
        let dies = dead.iter().all(|n| self.dies_at(n, b, fins[7]))
            && fins[..7]
                .iter()
                .all(|&j| self.dies_at(&blk.insts[j].name, b, fins[7]));
        let ok = held
            && dies
            && ctx.cur.get(x) == Some(&u0)
            && !frozen.contains(x)
            && *x != bv
            && !temps.barred().contains(&bv);
        ok.then(|| Chain {
            fins,
            x: x.clone(),
            bv,
            k,
        })
    }
}
