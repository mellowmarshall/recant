//! Control flow: one procedure's blocks laid out as PISA-T code, with a
//! branch/come-from pair for every R-MIR label (crate README, Control
//! flow).
//!
//! The blocks are laid out from the `begin` block in R-MIR order, except that
//! canonical lowered `if` diamonds defer one arm out-of-line to the end of
//! the procedure (`then` when `!prefers_negate`, `else` when `prefers_negate`,
//! #692) so the other arm falls through at both the fork and the join, and a
//! loop that runs once or exits on a nonzero equality (in a memory module,
//! also a zero equality) defers its return part so its exit falls through
//! (`order::defer_return`, #743, #770, #784). A label
//! whose landing block comes right after its jumping block falls through: it
//! has no instruction. Every other label is a branch at the jump (`BNZ` or
//! `BRA`, asm label `P_sL`) and a come-from at the landing (`CBNZ` or `CBRA`,
//! asm label `P_tL`), which share the offset.
//!
//! - **A conditional jump** `c -> L1 L2` computes `X` into the condition
//!   register (or tests a resident variable's register directly when `X`
//!   matches a `direct_var` form, omitting the compute/clear code, #692;
//!   in memory modules too, #784) and branches with `BNZ` on it. `X` is
//!   `c` when `L2` falls through or neither does (then a `BRA` to `L2`
//!   follows), and
//!   `!c` when `L1` falls through. Each of the two landings is a `CBRA` (none
//!   when the label falls through), then the inverse of `X`'s code, which
//!   clears the register: on the `BNZ` path it holds `X`, on the other path
//!   `X` is 0. Run backward, the landing recomputes `X` and the `BNZ` is the
//!   come-from that checks it: a nonzero `X` must come with BR set, a zero
//!   one with BR = 0, else `TCome`. That is the inverse program's entry
//!   assertion.
//! - **A conditional entry** `L1 L2 <- c` is a `CBNZ` on the condition
//!   register (or directly on a resident variable's register, #692, #784),
//!   which both jumps to it computed: `X` is nonzero exactly
//!   when control comes by the jumping label (`X` is `c` when that label is
//!   `L1`, `!c` when it is `L2`). The other label falls through; when
//!   neither does, `L2` lands on a `CBRA` just before the `CBNZ`, which
//!   nothing falls into. After the `CBNZ`, the inverse of `X`'s code
//!   clears the register. A false assertion is a `CBNZ` that sees a nonzero
//!   register with BR = 0 or a zero register with BR set: it stops with
//!   `TCome`. Run backward, the `CBNZ` branches on the recomputed `X`, the
//!   inverse program's conditional jump.
//!
//! R-MIR forbids a conditional jump straight to a conditional entry, so
//! each label has at most one of the two. A label whose `BNZ` or `CBNZ`
//! offset does not fit its field is emitted in a far form instead
//! ([`crate::far`]).

use crate::cancel::Cancel;
use crate::emitted::{Ask, Emitted};
use crate::far::Far;
use crate::long::{self, Long};
use crate::op::{self, Op};
use crate::regs::{Layout, link};
use crate::rules::{Inst, flows::FlowInst};
use crate::select::{Mode, Sel};
use crate::spill::{V, assign, assign_stretch};
use crate::{At, BlockCode, Error, FlowStep, Step, Target};
use out::Out;
use recant_mir::ir::{Block, Instr, Label, Proc, Value};
use std::borrow::Cow;
use std::collections::HashMap;
mod link;
pub mod mem;
pub mod order;
mod out;
mod stmt;
pub mod thread;

/// The code of one procedure.
pub struct ProcCode<'a> {
    prefix: String,
    target: Target,
    p: &'a Proc,
    graph: Cow<'a, Graph>,
    layout: Layout,
    /// The temporary slots used so far.
    temp_slots: u32,
    sites: usize,
    out: Out,
    links: Vec<(String, String)>,
    /// The labels emitted in the far form ([`crate::far`]) and the long
    /// call sites ([`crate::long`]), each read recorded.
    ask: Ask<'a>,
    calls_out: Vec<long::Site>,
    shorts: Vec<(String, String)>,
    /// The value in each variable register, in the block being emitted.
    slots: Vec<Value>,
    /// The R-MIR index of the block being emitted.
    block: usize,
    /// Each block's entry-zero set ([`crate::zeros`]; `main` only).
    zeros: &'a [Vec<usize>],
    /// The accesses `(block, statement)` that leave out their mask or
    /// guard ([`crate::ranges`]; a called code's are asserted ones).
    unmasked: &'a [(usize, usize)],
    /// The variables still 0 in the block being emitted.
    live_zero: Vec<usize>,
    /// The variables 0 at the pending stretch's start.
    stretch_zero: Vec<usize>,
    /// The block-local undo tracker ([`crate::cancel`]).
    cancel: Cancel,
    /// The cancels of `main` so far: `(block, statement)`.
    cancels: Vec<(usize, usize)>,
}

/// A pending stretch statement: its index, operations, the variables it
/// writes and the variable it makes 0 again ([`crate::cancel`]), if any.
type Pending = (usize, Vec<Op<V>>, Vec<usize>, Vec<usize>);

/// How a procedure's blocks are joined: their emission order, the block
/// at each end of every label, and the calls before each block. It is a
/// function of the blocks' heads' and tails' kinds and labels, of each
/// fork condition's layout predicates (`prefers_negate`; for a loop,
/// `single_trip`, `is_nonzero_eq` and, in a memory module, `is_zero_eq`:
/// [`order::emission_order`]) and of each block's number of calls only,
/// so a recount (`crate::size`) whose blocks keep these shares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graph {
    /// The R-MIR index of each block, in emission order.
    order: Vec<usize>,
    /// The emission position of each block, by R-MIR index.
    pos: Vec<usize>,
    /// The calls before each block, in emission order (one more entry:
    /// all the calls).
    sites_before: Vec<usize>,
    /// The emission position of the block each label jumps from.
    src: HashMap<Label, usize>,
    /// The emission position of the block each label lands on.
    dst: HashMap<Label, usize>,
}

impl Graph {
    /// The graph of `p` in a module with stops (`stops`: memory or park
    /// flags, [`crate::regs::Layout::stops`]) or without.
    pub fn of(p: &Proc, stops: bool) -> Graph {
        let order = order::emission_order(p, stops);
        let mut pos = vec![0; order.len()];
        let (mut src, mut dst) = (HashMap::new(), HashMap::new());
        let mut sites_before = vec![0];
        for (k, b) in order.iter().map(|b| &p.blocks[*b]).enumerate() {
            pos[order[k]] = k;
            src.extend(b.tail.labels().iter().map(|l| (*l, k)));
            dst.extend(b.head.labels().iter().map(|l| (*l, k)));
            let calls = b.body.iter().filter(|i| matches!(i, Instr::Call { .. }));
            sites_before.push(sites_before[k] + calls.count());
        }
        Graph {
            order,
            pos,
            sites_before,
            src,
            dst,
        }
    }

    /// The R-MIR index of each block, in emission order.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// The emission position of the block with R-MIR index `b`.
    pub fn pos(&self, b: usize) -> usize {
        self.pos[b]
    }

    /// The emission positions of the blocks at the other ends of the
    /// labels `ls` of a tail (`tail`) or of a head.
    pub fn ends(&self, ls: &[Label], tail: bool) -> impl Iterator<Item = usize> {
        let to = if tail { &self.dst } else { &self.src };
        ls.iter().filter_map(|l| to.get(l).copied())
    }
}

impl<'a> ProcCode<'a> {
    /// Emit `p` as the procedure `target` (its asm labels start with
    /// `target`'s prefix), with the labels in `far` in the far form and the
    /// calls in `long` long: its blocks' code ([`ProcCode::block`]) in
    /// emission order.
    pub fn emit(
        p: &'a Proc,
        target: Target,
        layout: Layout,
        far: (&'a Far, &'a Long),
    ) -> Result<Emitted, Error> {
        ProcCode::emit_under(p, target, layout, far, (&[], &[]))
    }

    /// [`ProcCode::emit`] with each block's entry-zero set `zeros`
    /// ([`crate::zeros::must_zero`]; empty: none) and the accesses
    /// `unmasked` that leave out their mask ([`crate::ranges`]).
    pub fn emit_under(
        p: &'a Proc,
        target: Target,
        layout: Layout,
        far: (&'a Far, &'a Long),
        (zeros, unmasked): (&'a [Vec<usize>], &'a [(usize, usize)]),
    ) -> Result<Emitted, Error> {
        let mut c = ProcCode::new(p, target, layout, far);
        c.zeros = zeros;
        c.unmasked = unmasked;
        let mut all = Emitted::default();
        for k in 0..c.order().len() {
            all.push(c.block(k)?);
        }
        Ok(all)
    }

    /// The emitter of `p` as [`ProcCode::emit`] emits it.
    pub fn new(
        p: &'a Proc,
        target: Target,
        layout: Layout,
        far: (&'a Far, &'a Long),
    ) -> ProcCode<'a> {
        ProcCode::on(
            p,
            Cow::Owned(Graph::of(p, layout.stops())),
            target,
            layout,
            far,
            true,
        )
    }

    /// The emitter of `p`, whose graph is `graph` ([`Graph::of`]), that
    /// only counts each block's code ([`Emitted::len`]; issue #185): no
    /// text, rule instances or flow template instances.
    pub fn counting(
        p: &'a Proc,
        graph: &'a Graph,
        target: Target,
        layout: Layout,
        far: (&'a Far, &'a Long),
    ) -> ProcCode<'a> {
        ProcCode::on(p, Cow::Borrowed(graph), target, layout, far, false)
    }

    fn on(
        p: &'a Proc,
        graph: Cow<'a, Graph>,
        target: Target,
        layout: Layout,
        (far, long): (&'a Far, &'a Long),
        write: bool,
    ) -> ProcCode<'a> {
        ProcCode {
            prefix: target.prefix(),
            target,
            p,
            graph,
            layout,
            temp_slots: 0,
            sites: 0,
            out: Out::new(write),
            links: Vec::new(),
            ask: Ask::new(far, long),
            calls_out: Vec::new(),
            shorts: Vec::new(),
            slots: Vec::new(),
            block: 0,
            zeros: &[],
            unmasked: &[],
            live_zero: Vec::new(),
            stretch_zero: Vec::new(),
            cancel: Cancel::default(),
            cancels: Vec::new(),
        }
    }

    /// The R-MIR index of each block, in emission order.
    pub fn order(&self) -> &[usize] {
        self.graph.order()
    }

    /// The block at emission position `k`.
    fn at(&self, k: usize) -> &'a Block {
        &self.p.blocks[self.graph.order[k]]
    }

    /// Whether the procedure calls.
    fn calls(&self) -> bool {
        self.graph.sites_before.last().is_some_and(|n| *n > 0)
    }

    /// The code of the block at emission position `k` alone: what
    /// [`ProcCode::emit`] emits for it. No state crosses a block: the
    /// head sets the registers' values, each statement's code is assigned
    /// on its own ([`crate::spill::assign`]), and the call sites before it
    /// are counted from the blocks before it.
    pub fn block(&mut self, k: usize) -> Result<Emitted, Error> {
        let b = self.at(k);
        self.block = self.graph.order[k];
        // a threaded block has no code: its pair is its neighbours' (#791)
        if self.thread(k).is_some() {
            return Ok(self.threaded_block());
        }
        self.sites = self.graph.sites_before[k];
        self.live_zero = self.zeros.get(self.block).cloned().unwrap_or_default();
        self.head(&b.head)?;
        // where the block's own code starts (cut points, crate README)
        let body = self.target.body(self.block);
        self.out.label(|| body);
        if !self.layout.is_spilled() {
            for (j, i) in b.body.iter().enumerate() {
                self.instr(j, i)?;
            }
        } else {
            let mut pending: Vec<Pending> = Vec::new();
            self.cancel = Cancel::new(!self.zeros.is_empty());
            let l = self.layout;
            let frame = |d: usize| matches!(l.home(d), crate::regs::Home::Word(_));
            for (j, i) in b.body.iter().enumerate() {
                if pending.is_empty() {
                    self.stretch_zero.clone_from(&self.live_zero);
                }
                let back = self.cancel.step(i, &self.slots, &mut self.live_zero, frame);
                if back.is_some() {
                    self.cancels.push((self.block, j));
                }
                self.instr_spilled(j, i, &mut pending, back)?;
            }
            self.flush_stretch(&mut pending)?;
        }
        self.tail(&b.tail)?;
        let (len, labels, w) = self.out.take();
        Ok(Emitted {
            text: w.text,
            len,
            labels,
            links: std::mem::take(&mut self.links),
            calls: std::mem::take(&mut self.calls_out),
            slots: std::mem::take(&mut self.temp_slots),
            shorts: std::mem::take(&mut self.shorts),
            steps: w.steps,
            flows: w.flows,
            reads: self.ask.take(),
            cancels: std::mem::take(&mut self.cancels),
            blocks: vec![BlockCode {
                target: self.target,
                block: self.block,
                start: 0,
                len,
            }],
        })
    }

    /// The code of a threaded block ([`thread`]): no word, no label.
    fn threaded_block(&mut self) -> Emitted {
        Emitted {
            reads: self.ask.take(),
            blocks: vec![BlockCode {
                target: self.target,
                block: self.block,
                start: 0,
                len: 0,
            }],
            ..Emitted::default()
        }
    }

    /// Piece `i` of the flow template instance `f`; the instance is
    /// recorded with its piece 0.
    fn flow(&mut self, f: FlowInst, i: usize) -> Result<(), Error> {
        let piece = f.piece(i).unwrap_or_default();
        let step = (i == 0).then_some(FlowStep {
            target: self.target,
            inst: f,
        });
        self.out.piece(&piece, step)
    }

    /// The code `sel` selects, on PISA-T registers: compares
    /// [`Mode::Uncompute`] (bounded to `cap` temporaries) against linear
    /// [`Mode::Keep`] (#648) and picks `Mode::Keep` whenever its peak
    /// temporaries fit without adding spill pressure and it emits strictly
    /// fewer operations; falls back to `Mode::Keep` in a spilled layout when
    /// `Mode::Uncompute` exceeds `cap`.
    pub(super) fn select_vops(
        &self,
        reg: &dyn Fn(Value) -> V,
        sel: impl Fn(&mut Sel),
    ) -> Result<Vec<Op<V>>, Error> {
        let cap = self.layout.temp_regs();
        let keep = {
            let mut s = Sel::new(reg, Mode::Keep);
            sel(&mut s);
            s.finish().expect("Mode::Keep never exceeds a cap")
        };
        let keep_temps = keep
            .iter()
            .flat_map(|o| o.regs())
            .filter_map(|v| match v {
                V::Temp(j) => Some(j + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        // In a spilled layout, leave headroom in the pool for loaded spilled
        // variables so preferring Mode::Keep never induces temp-slot spilling.
        let keep_cap = if self.layout.is_spilled() {
            cap.saturating_sub(2)
        } else {
            cap
        };
        // Bound Mode::Uncompute so deep trees (e.g., 16-bit bitreverse) cannot
        // explode exponentially when register-rich layouts raise `cap`.
        let max_uncompute_ops = keep.len().saturating_mul(4).max(64);
        let uncompute = {
            let mut s = Sel::new(reg, Mode::Uncompute { cap }).with_max_ops(max_uncompute_ops);
            sel(&mut s);
            s.finish()
        };
        match uncompute {
            Ok(u) => {
                if keep_temps <= keep_cap && keep.len() < u.len() {
                    Ok(keep)
                } else {
                    Ok(u)
                }
            }
            Err(_) if self.layout.is_spilled() => Ok(keep),
            Err(_) if keep_temps <= cap => Ok(keep),
            Err(need) => Err(Error::TooManyTemporaries {
                vars: self.layout.vars(),
                need,
            }),
        }
    }

    fn select(
        &mut self,
        reg: &dyn Fn(Value) -> V,
        sel: impl Fn(&mut Sel),
    ) -> Result<Vec<Op>, Error> {
        let code = self.select_vops(reg, sel)?;
        self.assign(&code)
    }

    /// `code` on PISA-T registers ([`crate::spill::assign`]).
    fn assign(&mut self, code: &[Op<V>]) -> Result<Vec<Op>, Error> {
        let a = assign(code, self.layout)?;
        self.temp_slots = self.temp_slots.max(a.slots);
        Ok(a.ops)
    }

    /// The code of a step at `at` of the block being emitted: its asm
    /// label ([`Target::step`]), then the operations, recorded as rule
    /// instances.
    fn step(&mut self, at: At, ops: &[Op]) -> Result<(), Error> {
        let insts: Vec<_> = ops.iter().map(|o| o.inst()).collect();
        let lines = op::lines(&insts);
        let (_, len) = out::measure(&lines)?;
        self.put(at, (&lines, len), &insts);
        Ok(())
    }

    /// A step of the operations whose asm lines are `lines` (of `len`
    /// instructions, their extent) and rule instances `insts`
    /// ([`ProcCode::step`]).
    fn put(&mut self, at: At, (lines, len): (&str, u32), insts: &[Inst]) {
        let (target, block) = (self.target, self.block);
        self.out.step(
            || target.step(block, at),
            (lines, len),
            || Step {
                target,
                block,
                at,
                insts: insts.to_vec(),
            },
        );
    }

    /// The register of a live value.
    fn reg(&self, v: Value) -> usize {
        self.slots.iter().position(|w| *w == v).unwrap_or(0)
    }

    /// The values must be in their variable registers, in store order.
    fn in_order(&self, vs: &[Value]) -> Result<(), Error> {
        match self.slots == vs {
            true => Ok(()),
            false => Err(Error::OutOfOrder {
                proc: self.prefix.clone(),
            }),
        }
    }

    fn instr(&mut self, j: usize, i: &Instr) -> Result<(), Error> {
        match i {
            Instr::Update { op, dst, src, e } => self.update(j, *op, (*dst, *src), e)?,
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let code = self.assign(&[Op::Swap(V::Var(a), V::Var(b))])?;
                self.step(At::Stmt(j), &code)?;
                self.slots[a] = dst.0;
                self.slots[b] = dst.1;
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
                self.slots.clone_from(results);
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
                self.slots[d] = *dst;
                pending.push((j, ops, vec![d], back.into_iter().collect()));
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let ops = vec![Op::Swap(V::Var(a), V::Var(b))];
                self.slots[a] = dst.0;
                self.slots[b] = dst.1;
                pending.push((j, ops, vec![a, b], Vec::new()));
            }
            Instr::Mem { op, dst, src, addr } if mem::proven(addr, self.layout.msize()) => {
                let d = self.reg(*src);
                let addr = crate::ranges::address(self.unmasked, (self.block, j), addr);
                let ops = self.mem_vops(*op, d, &addr)?;
                self.slots[d] = *dst;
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
