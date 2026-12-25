use super::{ProcCode, mem};
use crate::cancel::Cancel;
use crate::long;
use crate::op::Op;
use crate::regs::{Home, link};
use crate::spill::{V, assign_stretch};
use crate::{At, Error, Target};
use recant_mir::ir::{Expr, Instr};

/// A pending stretch statement: its index, operations, the variables it
/// writes and the variable it makes 0 again ([`crate::cancel`]), if any.
type Pending = (usize, Vec<Op<V>>, Vec<usize>, Vec<usize>);

impl ProcCode<'_> {
    pub(super) fn body(&mut self, body: &[Instr]) -> Result<(), Error> {
        if !self.layout.is_spilled() {
            for (j, i) in body.iter().enumerate() {
                self.instr(j, i)?;
            }
        } else {
            let mut pending: Vec<Pending> = Vec::new();
            self.cancel = Cancel::new(!self.zeros.is_empty());
            let l = self.layout;
            let frame = |d: usize| matches!(l.home(d), Home::Word(_));
            for (j, i) in body.iter().enumerate() {
                if pending.is_empty() {
                    self.stretch_zero.clone_from(&self.live_zero);
                }
                let zero = &mut self.live_zero;
                let back = self.cancel.step_indexed(i, &self.slots, zero, frame);
                if back.is_some() {
                    self.cancels.push((self.block, j));
                }
                self.instr_spilled(j, i, &mut pending, back)?;
            }
            self.flush_stretch(&mut pending)?;
        }
        Ok(())
    }

    fn instr(&mut self, j: usize, i: &Instr) -> Result<(), Error> {
        match i {
            Instr::Update { op, dst, src, e } => self.update(j, *op, (*dst, *src), e)?,
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let code = self.assign(&[Op::Swap(V::Var(a), V::Var(b))])?;
                self.step(At::Stmt(j), &code)?;
                self.slots.set(a, dst.0);
                self.slots.set(b, dst.1);
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                self.in_order(args)?;
                let lk = link();
                let callee = Target::Proc(*proc, *dir);
                let site = self.target.site(self.sites);
                self.sites += 1;
                let k = self.ask.long(&site);
                if k.is_none() {
                    self.links.push((callee.entry(), site.clone()));
                    self.links.push((callee.exit(), site.clone()));
                }
                let labels = [callee.entry(), callee.exit(), site];
                self.flow(long::inst(lk, &labels, k), 0)?;
                self.calls_out.push(labels);
                self.slots.reset(results);
            }
            Instr::Mem { op, dst, src, addr } => self.mem(j, *op, (*dst, *src), addr)?,
            Instr::Flag { op, dst, src } => self.flag(j, *op, (*dst, *src))?,
        }
        Ok(())
    }

    /// Emit a pending straight-line stretch through [`assign_stretch`].
    fn flush_stretch(&mut self, pending: &mut Vec<Pending>) -> Result<(), Error> {
        if pending.is_empty() {
            return Ok(());
        }
        let (mut indices, mut stmts) = (Vec::new(), Vec::new());
        let (mut writes, mut rezero) = (Vec::new(), Vec::new());
        for (j, ops, w, z) in pending.drain(..) {
            indices.push(j);
            stmts.push(ops);
            writes.push(w);
            rezero.push(z);
        }
        let zero = std::mem::take(&mut self.stretch_zero);
        let assigned = assign_stretch(&stmts, self.layout, &zero, (&writes, &rezero));
        self.temp_slots = self.temp_slots.max(assigned.slots);
        for (j, ops) in indices.into_iter().zip(assigned.ops) {
            self.step(At::Stmt(j), &ops)?;
        }
        Ok(())
    }

    /// Does the access at statement `j` with the address `addr` leave out
    /// its guard: proven below `msize`, or listed ([`mem`]'s module doc)?
    fn unguarded(&self, j: usize, addr: &Expr) -> bool {
        mem::proven(addr, self.layout.msize())
            || self.unmasked.binary_search(&(self.block, j)).is_ok()
    }

    /// Emit one body instruction in a spilled layout, accumulating straight-line
    /// statements into `pending` and flushing at `Call`, `Flag`, and guarded
    /// `Mem` boundaries; `back` is the variable a cancel makes 0 again.
    fn instr_spilled(
        &mut self,
        j: usize,
        i: &Instr,
        pending: &mut Vec<Pending>,
        back: Option<usize>,
    ) -> Result<(), Error> {
        match i {
            Instr::Update { op, dst, src, e } => {
                let d = self.reg(*src);
                let ops = (*self.update_vops(*op, d, e)?).clone();
                self.slots.set(d, *dst);
                pending.push((j, ops, vec![d], back.into_iter().collect()));
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let ops = vec![Op::Swap(V::Var(a), V::Var(b))];
                self.slots.set(a, dst.0);
                self.slots.set(b, dst.1);
                pending.push((j, ops, vec![a, b], Vec::new()));
            }
            Instr::Mem { op, dst, src, addr } if self.unguarded(j, addr) => {
                let d = self.reg(*src);
                let addr = crate::ranges::address(self.unmasked, (self.block, j), addr);
                let ops = self.mem_vops(*op, d, &addr)?;
                self.slots.set(d, *dst);
                pending.push((j, ops, vec![d], Vec::new()));
            }
            Instr::Call { .. } | Instr::Flag { .. } | Instr::Mem { .. } => {
                self.flush_stretch(pending)?;
                self.instr(j, i)?;
            }
        }
        Ok(())
    }
}
