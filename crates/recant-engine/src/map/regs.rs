//! The register plan of one PE (S3, S8, S9): store variable `i` lives in
//! `r(i + 1)` for the whole program, each distinct non-zero literal in one
//! constant register after the variables (parked at the peak, never
//! written), and the temporaries in a stack downward from `r31`. Literal
//! 0 is `r0`.
//!
//! The plan hands out registers while the program is selected and checks
//! the totals at the end ([`Regs::check`]): until then a register past
//! the file stands in as `r0`, and a plan that does not fit is refused
//! before any of its code is configured.

use super::error::MapError;
use crate::op::{NREGS, Reg};

/// Writable registers of a PE (all but `r0`).
const WRITABLE: usize = NREGS - 1;

/// Register `n`, or `r0` past the file (refused later by [`Regs::check`]).
fn reg(n: usize) -> Reg {
    u8::try_from(n).ok().and_then(Reg::new).unwrap_or(Reg::ZERO)
}

/// The register plan: variables, constants, temporaries.
#[derive(Clone, Debug)]
pub(super) struct Regs {
    vars: usize,
    consts: Vec<u32>,
    depth: usize,
    peak: usize,
}

impl Regs {
    /// A plan for `vars` store variables, with no constant or temporary.
    pub(super) fn new(vars: usize) -> Regs {
        Regs {
            vars,
            consts: Vec::new(),
            depth: 0,
            peak: 0,
        }
    }

    /// The register of store variable `i`.
    pub(super) fn var(&self, i: usize) -> Reg {
        reg(i + 1)
    }

    /// The register that holds literal `k`: `r0` for 0, else its constant.
    pub(super) fn konst(&mut self, k: u32) -> Reg {
        if k == 0 {
            return Reg::ZERO;
        }
        let i = match self.consts.iter().position(|&c| c == k) {
            Some(i) => i,
            None => {
                self.consts.push(k);
                self.consts.len() - 1
            }
        };
        reg(self.vars + 1 + i)
    }

    /// A fresh temporary (it holds 0): the next register down from `r31`.
    pub(super) fn push_temp(&mut self) -> Reg {
        self.depth += 1;
        self.peak = self.peak.max(self.depth);
        NREGS.checked_sub(self.depth).map_or(Reg::ZERO, reg)
    }

    /// Release the newest temporary (its code has cleared it).
    pub(super) fn pop_temp(&mut self) {
        self.depth -= 1;
    }

    /// The constants with their registers, in the order first used.
    pub(super) fn consts(&self) -> impl Iterator<Item = (Reg, u32)> + '_ {
        let base = self.vars + 1;
        self.consts
            .iter()
            .enumerate()
            .map(move |(i, &k)| (reg(base + i), k))
    }

    /// The temporary depth now.
    pub(super) fn depth(&self) -> usize {
        self.depth
    }

    /// The peak temporary depth.
    pub(super) fn peak(&self) -> usize {
        self.peak
    }

    /// Refuse a plan that needs more than the writable registers.
    pub(super) fn check(&self) -> Result<(), MapError> {
        if self.vars + self.consts.len() + self.peak > WRITABLE {
            return Err(MapError::Registers {
                vars: self.vars,
                consts: self.consts.len(),
                temps: self.peak,
            });
        }
        Ok(())
    }
}
