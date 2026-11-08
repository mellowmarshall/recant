//! The code of the memory and park-flag statements ([`ProcCode::block`]):
//! `x <=> m[e]`, `x ^= m[e]`, `park`, `parkz`, `wake`, `wakez` and `burn`
//! (crate README, The data memory, Park and burn).
//!
//! **When the guard is left out.** A memory access is guarded unless its
//! address is a literal below `msize`: then every run reads the same word,
//! which is in the program's memory, and the guard could never stop. Any
//! other address is guarded, however it is computed.

use super::ProcCode;
use crate::regs::Home;
use crate::spill::V;
use crate::{At, Error};
use recant_mir::ir::{Expr, FlagOp, MemOp, Value};

/// Is the address `e` proven below `msize` (module doc)?
pub fn proven(e: &Expr, msize: u32) -> bool {
    matches!(e, Expr::Lit(k) if *k < msize)
}

impl ProcCode<'_> {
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
        let guard = (!proven(addr, msize)).then_some(msize as u16);
        let slots = self.slots.clone();
        let reg = move |v: Value| V::Var(slots.iter().position(|w| *w == v).unwrap_or(0));
        let parks = self.layout.parks();
        let code = self.select(&reg, |s| {
            if parks {
                s.names(Some(V::Var(d)), addr);
            }
            s.mem(op, V::Var(d), addr, guard)
        })?;
        self.step(At::Stmt(j), &code)?;
        self.slots[d] = dst;
        Ok(())
    }

    /// The code of `dst := op src` at statement `j` of the block being
    /// emitted. A park or wake of a variable in the frame, and an
    /// `Unburn`, are refused ([`Error::Unsupported`]).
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
            // no PISA-T instruction stops a forward run with THorizon
            FlagOp::Unburn => return Err(refuse("unburn")),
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
