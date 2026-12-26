use super::{ProcCode, mem};
use crate::cancel::Cancel;
use crate::long;
use crate::op::Op;
use crate::regs::{Home, link};
use crate::spill::{SmallWrites, StretchOps, StretchStmt, V, assign_stretch};
use crate::{At, Error, Target};
use recant_mir::ir::{Expr, Instr};

impl ProcCode<'_> {
    pub(super) fn body(&mut self, body: &[Instr]) -> Result<(), Error> {
        if !self.layout.is_spilled() {
            for (j, i) in body.iter().enumerate() {
                self.instr(j, i)?;
            }
        } else {
            let mut pending: Vec<StretchStmt> = Vec::new();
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
                let site = self.site_label(self.sites);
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

    fn flush_stretch(&mut self, pending: &mut Vec<StretchStmt>) -> Result<(), Error> {
        if pending.is_empty() {
            return Ok(());
        }
        let zero = std::mem::take(&mut self.stretch_zero);
        let assigned = assign_stretch(pending, self.layout, &zero);
        self.temp_slots = self.temp_slots.max(assigned.slots);
        let mut start = 0usize;
        for (st, end) in pending.iter().zip(assigned.ends) {
            self.step(At::Stmt(st.index), &assigned.ops[start..end])?;
            start = end;
        }
        pending.clear();
        Ok(())
    }

    fn unguarded(&self, j: usize, addr: &Expr) -> bool {
        mem::proven(addr, self.layout.msize())
            || self.unmasked.binary_search(&(self.block, j)).is_ok()
    }

    fn instr_spilled(
        &mut self,
        j: usize,
        i: &Instr,
        pending: &mut Vec<StretchStmt>,
        back: Option<usize>,
    ) -> Result<(), Error> {
        match i {
            Instr::Update { op, dst, src, e } => {
                let d = self.reg(*src);
                let ops = StretchOps::Shared(self.update_vops(*op, d, e)?);
                self.slots.set(d, *dst);
                pending.push(StretchStmt {
                    index: j,
                    ops,
                    writes: SmallWrites::one(d),
                    rezero: back,
                });
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let ops = StretchOps::Owned(vec![Op::Swap(V::Var(a), V::Var(b))]);
                self.slots.set(a, dst.0);
                self.slots.set(b, dst.1);
                pending.push(StretchStmt {
                    index: j,
                    ops,
                    writes: SmallWrites::two(a, b),
                    rezero: None,
                });
            }
            Instr::Mem { op, dst, src, addr } if self.unguarded(j, addr) => {
                let d = self.reg(*src);
                let addr = crate::ranges::address(self.unmasked, (self.block, j), addr);
                let ops = StretchOps::Owned(self.mem_vops(*op, d, &addr)?);
                self.slots.set(d, *dst);
                pending.push(StretchStmt {
                    index: j,
                    ops,
                    writes: SmallWrites::one(d),
                    rezero: None,
                });
            }
            Instr::Call { .. } | Instr::Flag { .. } | Instr::Mem { .. } => {
                self.flush_stretch(pending)?;
                self.instr(j, i)?;
            }
        }
        Ok(())
    }
}
