//! The clean temporaries of an in-place loop (#749, #777).
//!
//! - `t`: a reflected-CRC step's control bit (`super::crc`), 0 at the
//!   loop's top (`Holds::Zero`) and 0 again by the end of each pass.
//! - `kp`: the polynomial's low bits `k` that two or more steps share. It
//!   is hoisted: `kp ^= k` right before the loop and again right after
//!   it, and the body never writes it, so the header states it
//!   `Holds::Const(k)`. After the loop it is 0 again, but written: a later
//!   top states it `Holds::Any`.
//! - `b`: the word of a read-only slice load (`v ^= m[base + i]`, rule
//!   `load`), 0 at the top: the body opens it at the load and closes it
//!   with the same statement right before the first update of a variable
//!   its index reads (or, if none, last). Its value is read only while
//!   the bracket is open: closing it leaves `b` holding no value of the
//!   loop (an empty name), and a later read is refused. A byte load that
//!   feeds a byte chain directly takes no `b` (`super::crc_byte`).
//!
//! None of them is a state variable: none is in the loop's final state, so
//! no header after the loop states one as a value.

use super::crc_byte::Chain;
use super::{Loc, LoopCtx};
use crate::error::Error;
use crate::llvm::{Bin, Function, Op, Operand, Pred, Term};
use crate::ops;
use crate::walk::{Role, Walk, update};
use recant_syntax::ast::{Expr, Stmt, UpdateOp};

/// An open load bracket: its temporary, its index and its statement.
struct Bracket {
    b: String,
    idx: Expr,
    stmt: Stmt,
}

/// One body's clean temporaries.
#[derive(Default)]
pub(super) struct Temps {
    /// The control bit of the reflected-CRC steps.
    t: Option<String>,
    /// The temporary that holds `k`, and `k`.
    pub(super) kp: Option<(String, u32)>,
    /// The load's temporary, once the body loaded.
    b: Option<String>,
    /// The open load bracket.
    open: Option<Bracket>,
    /// The body loaded (bracketed or direct): one load per body.
    loaded: bool,
}

impl Temps {
    /// Every temporary taken so far.
    pub(super) fn names(&self) -> Vec<String> {
        let kp = self.kp.as_ref().map(|(v, _)| v.clone());
        [self.t.clone(), kp, self.b.clone()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The temporaries a step's `d` must not read: `t` and `kp`.
    pub(super) fn barred(&self) -> Vec<String> {
        let kp = self.kp.as_ref().map(|(v, _)| v.clone());
        [self.t.clone(), kp].into_iter().flatten().collect()
    }

    /// The open bracket's temporary, if one is open.
    pub(super) fn open_b(&self) -> Option<&str> {
        self.open.as_ref().map(|br| br.b.as_str())
    }

    /// `k` as the step reads it: `kp` where it holds `k`, else the literal.
    pub(super) fn k(&self, k: u32) -> Expr {
        match &self.kp {
            Some((v, held)) if *held == k => ops::var(v),
            _ => ops::lit(k),
        }
    }

    /// Close the open bracket into `body` when its index reads `x` (every
    /// bracket when `x` is `None`).
    pub(super) fn close(&mut self, x: Option<&str>, ctx: &mut LoopCtx, body: &mut Vec<Stmt>) {
        let reads = |br: &Bracket| x.is_none_or(|x| ops::reads(&br.idx, x));
        if let Some(br) = self.open.take_if(|br| reads(br)) {
            body.push(br.stmt);
            // `b` holds no value of the loop now
            ctx.cur.insert(br.b, String::new());
        }
    }

    /// Leave the loop: no temporary is part of its final state.
    pub(super) fn leave(&self, ctx: &mut LoopCtx) {
        for v in self.names() {
            ctx.cur.remove(&v);
        }
    }
}

/// Block `b` of `f` as a slice loop's counter `(i, ptr)`: a 32-bit phi `%i`
/// from 0 by 1 (`%n = add i32 %i, 1`) whose loop exits on `icmp eq %n, %len`
/// for a slice `(ptr, len)` of `f`.
fn slice_counter(f: &Function, b: usize) -> Option<(String, String)> {
    let blk = &f.blocks[b];
    let Term::CondBr(Operand::Local(c), t, e) = &blk.term else {
        return None;
    };
    if *t == blk.label || *e != blk.label {
        return None;
    }
    let local = |n: &str| blk.insts.iter().find(|i| i.name == n);
    let ci = local(c)?;
    let (n, len) = match &ci.op {
        Op::Icmp(Pred::Eq, Operand::Local(x), Operand::Local(y)) if ci.arg_width == 32 => (x, y),
        _ => return None,
    };
    let s = f.slices.iter().find(|s| s.len == *len)?;
    let ni = local(n)?;
    let i = match &ni.op {
        Op::Bin(Bin::Add, Operand::Local(i), Operand::Const(1)) if ni.width == 32 => i,
        _ => return None,
    };
    let phi = blk.phis.iter().find(|p| p.name == *i)?;
    let has_back = phi.incoming.iter().any(|(_, l)| l == &blk.label);
    let has_entry = phi.incoming.iter().any(|(_, l)| l != &blk.label);
    let ok = has_back
        && has_entry
        && phi.width == 32
        && phi.incoming.iter().all(|(v, l)| match l == &blk.label {
            true => *v == Operand::Local(n.clone()),
            false => *v == Operand::Const(0),
        });
    ok.then(|| (i.clone(), s.ptr.clone()))
}

impl Walk<'_> {
    /// The statement `kp ^= k` that sets `kp` (`temps.kp`) before loop
    /// block `b` when two or more of its reflected-CRC steps share `k`.
    pub(super) fn hoist(&mut self, b: usize, temps: &mut Temps) -> Option<Stmt> {
        let k = super::crc::hoisted(&self.f.blocks[b])?;
        let key = format!("crc.k.{}.{}", self.f.blocks[b].label, self.loops.len());
        let kp = self.aux_for(&key, Role::Temp);
        temps.kp = Some((kp.clone(), k));
        Some(update(UpdateOp::Xor, &kp, ops::lit(k)))
    }

    /// The control bit's temporary of loop block `b`.
    pub(super) fn crc_temp(&mut self, b: usize, temps: &mut Temps) -> String {
        if let Some(t) = &temps.t {
            return t.clone();
        }
        let key = format!("crc.t.{}.{}", self.f.blocks[b].label, self.loops.len());
        let t = self.aux_for(&key, Role::Temp);
        temps.t = Some(t.clone());
        t
    }

    /// Instruction `i` of loop block `b`, a load `(a, k, x)`, one load per
    /// body: the direct load of a byte chain (`super::crc_byte`, taken as
    /// `active`), or else opened as a bracket on a clean temporary; `false`
    /// when the array is no read-only slice (then no in-place step: the
    /// walk goes on and refuses the loop where it reads the load, or at a
    /// store). `frozen` are the rotated state variables.
    pub(super) fn open_load(
        &mut self,
        (b, i): (usize, usize),
        (a, k, x): (usize, u32, &Operand),
        (ctx, frozen): (&mut LoopCtx, &[String]),
        (temps, body, active): (&mut Temps, &mut Vec<Stmt>, &mut Option<Chain>),
    ) -> Result<bool, Error> {
        let inst = &self.f.blocks[b].insts[i];
        let refuse = |w: &Self, m: &str| {
            w.not_in_place(b, inst.line, format!("the load `%{}` {m}", inst.name))
        };
        let Some(m) = self.f.memory.as_ref() else {
            return Ok(false);
        };
        let arr = &m.arrays[a];
        let slice = self.f.slices.iter().any(|s| s.ptr == arr.param);
        if !slice || arr.shadow.is_some() {
            return Ok(false);
        }
        if temps.loaded {
            return Err(refuse(self, "is a second load of the loop's body"));
        }
        if k != 0 {
            return Err(refuse(self, "has a non-zero offset"));
        }
        if inst.arg_width != 32 {
            return Err(refuse(self, "has an index that is not 32 bits"));
        }
        let Some((ctr, ptr)) = slice_counter(self.f, b) else {
            return Err(refuse(self, "is in no slice counter loop"));
        };
        if *x != Operand::Local(ctr) || ptr != arr.param {
            return Err(refuse(self, "does not index the loop counter's slice"));
        }
        let idx = self.read(x, Some(ctx))?.e;
        let len = m.load_mask_len(a, k, false);
        let base = m.reached(a) + k;
        temps.loaded = true;
        if inst.width == 8
            && let Some(c) = self.direct((b, i), ctx, frozen, ((base, len), &idx))
        {
            *active = Some(c);
            return Ok(true);
        }
        let key = format!("load.b.{}.{}", self.f.blocks[b].label, self.loops.len());
        let v = self.aux_for(&key, Role::Temp);
        let s = self
            .at
            .place(crate::rules::load(&v, (base, len), idx.clone()), inst.line);
        body.push(s.clone());
        ctx.cur.insert(v.clone(), inst.name.clone());
        ctx.loc.insert(inst.name.clone(), Loc::Version(v.clone()));
        temps.b = Some(v.clone());
        temps.open = Some(Bracket { b: v, idx, stmt: s });
        Ok(true)
    }
}
