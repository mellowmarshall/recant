//! The code of the memory and park-flag statements ([`ProcCode::block`]):
//! `x <=> m[e]`, `x ^= m[e]`, `park`, `parkz`, `wake`, `wakez` and `burn`
//! (crate README, The data memory, Park and burn).
//!
//! **When the guard is left out.** A memory access is guarded unless
//! [`expr_range`] bounds every word its address `e` can evaluate to strictly
//! below `msize`: then no run reaches `msize` or above, and the guard could
//! never stop. Any other address is guarded.
//!
//! **When the mask is left out** (#793). An access of `main` in
//! [`crate::Compiled::unmasked`] at `i & (2^k - 1)` takes the address
//! `i`, unguarded: the range contract keeps `i < 2^k <= msize` there
//! ([`crate::ranges`]), which the simulation certificates prove.
//!
//! **When an assertion keeps the index in bounds** (#921, #1063). Any
//! other access of `main` in [`crate::Compiled::unmasked`], and every
//! access of a called code in [`crate::Compiled::called`], is an asserted
//! one at `m[i]` or `m[b + i]`: its code's own assertions keep `i < n`
//! there, both ways, with `b + n <= msize` ([`crate::ranges::asserted`]),
//! which the simulation certificates prove. It keeps its address and
//! leaves out its guard.

use super::ProcCode;
use crate::op::Op;
use crate::regs::Home;
use crate::select::{Mode, Sel};
use crate::spill::{V, assign};
use crate::{At, Error};
use recant_mir::ir::{BinOp, Expr, FlagOp, MemOp, ShiftOp, Value};

/// Smallest `2^k - 1` mask at least `m` (`0` for `0`).
fn bit_mask(m: u32) -> u32 {
    match m {
        0 => 0,
        _ => u32::MAX >> m.leading_zeros(),
    }
}

/// Conservative unsigned `(min, max)` interval of `e` on every store.
pub fn expr_range(e: &Expr) -> (u32, u32) {
    let (lo, hi, _) = expr_bounds(e);
    (lo, hi)
}

fn expr_bounds(e: &Expr) -> (u32, u32, u32) {
    let (lo, hi, s_bits) = match e {
        Expr::Lit(k) => (*k, *k, *k),
        Expr::Val(_) | Expr::Wide(..) => (0, u32::MAX, u32::MAX),
        Expr::Not(_) | Expr::Bin(BinOp::Eq | BinOp::Lt, ..) => (0, 1, 1),
        Expr::Shift(_, _, 32..) => (0, 0, 0),
        Expr::Shift(ShiftOp::Right, a, k) => {
            let (lo, hi, ba) = expr_bounds(a);
            (lo >> k, hi >> k, ba >> *k)
        }
        Expr::Shift(ShiftOp::Left, a, k) => {
            let (lo, hi, ba) = expr_bounds(a);
            let max = u64::from(hi) << k;
            let (rlo, rhi) = if max <= u64::from(u32::MAX) {
                (lo << k, max as u32)
            } else {
                (0, u32::MAX)
            };
            (rlo, rhi, ba << *k)
        }
        Expr::Bin(BinOp::And, a, b) => {
            let ((_, ma, ba), (_, mb, bb)) = (expr_bounds(a), expr_bounds(b));
            (0, (bit_mask(ma) & bit_mask(mb)).min(ma).min(mb), ba & bb)
        }
        Expr::Bin(BinOp::Or | BinOp::Xor, a, b) => {
            let ((_, ma, ba), (_, mb, bb)) = (expr_bounds(a), expr_bounds(b));
            (0, bit_mask(ma) | bit_mask(mb), ba | bb)
        }
        Expr::Bin(BinOp::Add, a, b) => {
            let ((la, ha, _), (lb, hb, _)) = (expr_bounds(a), expr_bounds(b));
            let hi = u64::from(ha) + u64::from(hb);
            if hi <= u64::from(u32::MAX) {
                (la + lb, hi as u32, u32::MAX)
            } else {
                (0, u32::MAX, u32::MAX)
            }
        }
        Expr::Bin(BinOp::Sub, a, b) => {
            let ((la, ha, _), (lb, hb, _)) = (expr_bounds(a), expr_bounds(b));
            if la >= hb {
                (la - hb, ha - lb, u32::MAX)
            } else {
                (0, u32::MAX, u32::MAX)
            }
        }
        Expr::Bin(BinOp::Mul, a, b) => {
            let ((la, ha, ba), (lb, hb, bb)) = (expr_bounds(a), expr_bounds(b));
            let hi = u64::from(ha) * u64::from(hb);
            let (rlo, rhi) = if hi <= u64::from(u32::MAX) {
                ((u64::from(la) * u64::from(lb)) as u32, hi as u32)
            } else {
                (0, u32::MAX)
            };
            let sb = if ba <= 1 {
                bb
            } else if bb <= 1 {
                ba
            } else {
                u32::MAX
            };
            (rlo, rhi, sb)
        }
        Expr::Bin(..) => (0, u32::MAX, u32::MAX),
    };
    let bits = s_bits & bit_mask(hi);
    let hi = hi.min(bits);
    let bits = bits & bit_mask(hi);
    (lo.min(hi), hi, bits)
}

/// Is the address `e` proven below `msize` (module doc)?
pub fn proven(e: &Expr, msize: u32) -> bool {
    expr_range(e).1 < msize
}

impl ProcCode<'_> {
    /// Pre-spill operations of a proven-in-bounds `dst := src <=> m[addr]`
    /// (or `^=`) for a spilled straight-line stretch (#632).
    pub(super) fn mem_vops(&self, op: MemOp, d: usize, addr: &Expr) -> Result<Vec<Op<V>>, Error> {
        let slots = self.slots.clone();
        let reg = move |v: Value| V::Var(slots.iter().position(|w| *w == v).unwrap_or(0));
        let layout = self.layout;
        let build = |s: &mut Sel| {
            s.names(layout, Some(V::Var(d)), addr);
            s.mem(op, V::Var(d), addr, None);
        };
        let mut keep = Sel::new(&reg, Mode::Keep);
        build(&mut keep);
        let kept = keep.finish().ok().and_then(|c| {
            let a = assign(&c, layout).ok()?;
            (a.slots == 0).then_some((c, a.ops.len()))
        });
        let uncomp = self.select_vops(&reg, build);
        match (kept, uncomp) {
            (Some((kc, klen)), Ok(uc))
                if assign(&uc, layout)
                    .ok()
                    .is_some_and(|ua| klen <= ua.ops.len()) =>
            {
                Ok(kc)
            }
            (_, res) => res,
        }
    }

    /// The code of `dst := src <=> m[addr]` (or `^=`) at statement `j` of
    /// the block being emitted.
    pub(super) fn mem(
        &mut self,
        j: usize,
        op: MemOp,
        (dst, src): (Value, Value),
        addr: &Expr,
    ) -> Result<(), Error> {
        let d = self.reg(src);
        let msize = self.layout.msize();
        let listed = self.unmasked.binary_search(&(self.block, j)).is_ok();
        let guard = (!listed && !proven(addr, msize)).then_some(msize as u16);
        // under the range contract, the access leaves out its mask
        let addr = &crate::ranges::address(self.unmasked, (self.block, j), addr);
        let slots = self.slots.clone();
        let reg = move |v: Value| V::Var(slots.iter().position(|w| *w == v).unwrap_or(0));
        let layout = self.layout;
        let build = |s: &mut Sel| {
            s.names(layout, Some(V::Var(d)), addr);
            s.mem(op, V::Var(d), addr, guard);
        };
        let mut keep = Sel::new(&reg, Mode::Keep);
        build(&mut keep);
        let kept = keep
            .finish()
            .ok()
            .and_then(|c| assign(&c, layout).ok())
            .filter(|a| a.slots == 0);
        let code = match (kept, self.select(&reg, build)) {
            (Some(k), Ok(u)) if k.ops.len() <= u.len() => k.ops,
            (_, res) => res?,
        };
        self.step(At::Stmt(j), &code)?;
        self.slots[d] = dst;
        Ok(())
    }

    /// The code of `dst := op src` at statement `j` of the block being
    /// emitted. A park or wake of a variable in the frame, an `in_end`
    /// and an `Unburn`, are refused ([`Error::Unsupported`]).
    pub(super) fn flag(
        &mut self,
        j: usize,
        op: FlagOp,
        (dst, src): (Value, Value),
    ) -> Result<(), Error> {
        let d = self.reg(src);
        let refuse = |what| Error::Unsupported {
            proc: self.prefix.clone(),
            what,
        };
        match op {
            // no PISA-T instruction stops a forward run with THorizon or
            // reads the input state
            FlagOp::Unburn
            | FlagOp::InEnd
            | FlagOp::UnInExch
            | FlagOp::UnInEnd
            | FlagOp::UnOutCommit => {
                return Err(refuse(recant_mir::print::flag_op(op)));
            }
            // a park flag belongs to a register: a parked word cannot go
            // back to its frame word
            FlagOp::Park { .. } | FlagOp::Wake { .. }
                if matches!(self.layout.home(d), Home::Word(_)) =>
            {
                return Err(refuse("park or wake of a variable in the frame"));
            }
            _ => {}
        }
        let reg = |v: Value| V::Var(v.0 as usize);
        let code = self.select(&reg, |s| s.flag(op, V::Var(d)))?;
        self.step(At::Stmt(j), &code)?;
        self.slots[d] = dst;
        Ok(())
    }
}
