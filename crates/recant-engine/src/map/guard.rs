//! Guarded operations (slice 4): an `if` arm runs on every iteration, as
//! code that changes nothing unless its guard is active
//! (spec/engine/README.md, "Automatic mapper").
//!
//! A [`Guard`] is a register `g` and a sense: the arm is active when
//! `g ≠ 0` (`on`), or when `g = 0` (`!on`). No arm writes `g` (the walk
//! proves that no arm writes a register its condition reads, and a
//! condition held in a temporary is that temporary's alone).
//!
//! - **Updates.** Each R-MIR update (`^=`, `+=`, `-=`, `rotl=`, `rotr=`)
//!   is the identity when its operand is 0. So `d op= e` under `g` puts
//!   `e` in a register `t` (a value's own register unless it is `g`, else
//!   a zero temporary), takes a zero temporary `z` and runs
//!   `CSWAP g, t, z`; `d op= (z if on, else t)`; `CSWAP g, t, z`. When the
//!   arm is active the operand register holds `e`, else 0. A literal 0 is
//!   nothing. A rotation by a literal k (`sh = k & 31`, nothing for 0)
//!   takes a zero temporary `w` instead: `CSWAP g, d, w`; `ROTL w, sh` if
//!   `on`, else `ROTL d, sh`; `CSWAP g, d, w` (the register that rotates
//!   holds `d` when the arm is active and 0 when it is not).
//! - **Swaps.** `SWAP a, b` under `g` is `CSWAP g, a, b` if `on`, else
//!   `SWAP a, b`; `CSWAP g, a, b` (swap, then swap back when `g ≠ 0`).
//!
//! Every operation goes through [`Sel::push`], so the code stays bounded
//! by [`super::MAX_OPS`] ([`super::MapError::TooLong`]).

use super::select::{Res, Sel};
use crate::op::{Op, Reg};
use recant_mir::ir::{Expr, UpdateOp};

/// When an arm is active: `reg ≠ 0` (`on`) or `reg = 0` (`!on`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Guard {
    /// The register tested.
    pub(super) reg: Reg,
    /// Active on a non-zero `reg`.
    pub(super) on: bool,
}

impl Sel<'_> {
    /// `d op= e` when `g` is active, else nothing.
    pub(super) fn guarded(&mut self, g: Guard, op: UpdateOp, d: Reg, e: &Expr) -> Res {
        let left = op == UpdateOp::Rotl;
        match (op, e) {
            (_, Expr::Lit(0)) => Ok(()),
            (UpdateOp::Rotl | UpdateOp::Rotr, Expr::Lit(k)) => {
                self.guarded_rotate(g, d, (k & 31) as u8, left)
            }
            (_, Expr::Val(v)) if self.val(*v) != g.reg => {
                let t = self.val(*v);
                self.gated(g, op, d, t)
            }
            _ => self.with_temp(e, |s, t| s.gated(g, op, d, t)),
        }
    }

    /// `d op= t` when `g` is active, else `d op= 0`: `t` and a zero
    /// temporary `z` exchanged on `g` around the update.
    fn gated(&mut self, g: Guard, op: UpdateOp, d: Reg, t: Reg) -> Res {
        let z = self.regs.push_temp();
        let swap = Op::Cswap {
            c: g.reg,
            a: t,
            b: z,
        };
        let s = if g.on { z } else { t };
        let r = self
            .push(swap)
            .and_then(|()| self.apply_reg(op, d, s))
            .and_then(|()| self.push(swap));
        self.regs.pop_temp();
        r
    }

    /// Rotate `d` by `sh` when `g` is active.
    fn guarded_rotate(&mut self, g: Guard, d: Reg, sh: u8, left: bool) -> Res {
        if sh == 0 {
            return Ok(());
        }
        let w = self.regs.push_temp();
        let swap = Op::Cswap {
            c: g.reg,
            a: d,
            b: w,
        };
        let turned = if g.on { w } else { d };
        let r = self
            .push(swap)
            .and_then(|()| self.rotate(turned, sh, left))
            .and_then(|()| self.push(swap));
        self.regs.pop_temp();
        r
    }

    /// Exchange `a` and `b` when `g` is active.
    pub(super) fn guarded_swap(&mut self, g: Guard, a: Reg, b: Reg) -> Res {
        let cswap = Op::Cswap { c: g.reg, a, b };
        if g.on {
            self.push(cswap)
        } else {
            self.extend([Op::Swap { a, b }, cswap])
        }
    }
}
