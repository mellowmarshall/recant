//! Control flow: one procedure's blocks laid out as PISA-T code, with a
//! branch/come-from pair for every R-MIR label (crate README, Control
//! flow).
//!
//! The blocks are laid out in their R-MIR order, the `begin` block first. A
//! label whose landing block comes right after its jumping block falls
//! through: it has no instruction. Every other label is a branch at the
//! jump (`BNZ` or `BRA`, asm label `P_sL`) and a come-from at the landing
//! (`CBNZ` or `CBRA`, asm label `P_tL`), which share the offset.
//!
//! - **A conditional jump** `c -> L1 L2` computes `X` into the condition
//!   register and branches with `BNZ` on it. `X` is `c` when `L2` falls
//!   through or neither does (then a `BRA` to `L2` follows), and `!c` when
//!   `L1` falls through. Each of the two landings is a `CBRA` (none when
//!   the label falls through), then the inverse of `X`'s code, which clears
//!   the register: on the `BNZ` path it holds `X`, on the other path `X` is
//!   0. Run backward, the landing recomputes `X` and the `BNZ` is the
//!   come-from that checks it: a nonzero `X` must come with BR set, a zero
//!   one with BR = 0, else `TCome`. That is the inverse program's entry
//!   assertion.
//! - **A conditional entry** `L1 L2 <- c` is a `CBNZ` on the condition
//!   register, which both jumps to it computed: `X` is nonzero exactly when
//!   control comes by the jumping label (`X` is `c` when that label is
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

use crate::emitted::{Ask, Emitted};
use crate::far::{self, Far, Hop};
use crate::long::{self, Long};
use crate::op::{self, Op, inverse};
use crate::regs::{LINK_WORDS, Layout, link, stack};
use crate::rules::{Inst, flows::FlowInst};
use crate::select::{Mode, Sel};
use crate::spill::{V, assign};
use crate::{At, Error, FlowStep, Step, Target};
use recant_mir::ir::{Block, Expr, Fork, Instr, Label, Link, Proc, Value};
use std::collections::HashMap;
use std::fmt::Write;
mod stmt;

/// How a two-way link uses its labels: the label that branches (or jumps
/// to the `CBNZ`), whether `X` is the negated condition, and the label that
/// needs a separate `BRA`/`CBRA` (neither label falls through).
struct Plan {
    jump: Label,
    negate: bool,
    other: Option<Label>,
}

/// The code of one procedure.
pub struct ProcCode<'a> {
    prefix: String,
    target: Target,
    blocks: Vec<&'a Block>,
    /// The R-MIR index of each block, in emission order.
    order: Vec<usize>,
    /// The calls before each block, in emission order.
    sites_before: Vec<usize>,
    src: HashMap<Label, usize>,
    dst: HashMap<Label, usize>,
    layout: Layout,
    /// The temporary slots used so far.
    temp_slots: u32,
    calls: bool,
    sites: usize,
    out: String,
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
    steps: Vec<Step>,
    flows: Vec<FlowStep>,
}

/// The R-MIR index of each block of `p` in emission order: the `begin`
/// block first, then the others in R-MIR order (module doc). The call
/// sites of a target are numbered in this order ([`Target::site`]).
pub fn emission_order(p: &Proc) -> Vec<usize> {
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .unwrap_or(0);
    let mut order = vec![begin];
    order.extend((0..p.blocks.len()).filter(|k| *k != begin));
    order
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
        let mut c = ProcCode::new(p, target, layout, far);
        let mut all = Emitted::default();
        for k in 0..c.order.len() {
            all.push(c.block(k)?);
        }
        Ok(all)
    }

    /// The emitter of `p` as [`ProcCode::emit`] emits it.
    pub fn new(
        p: &'a Proc,
        target: Target,
        layout: Layout,
        (far, long): (&'a Far, &'a Long),
    ) -> ProcCode<'a> {
        let order = emission_order(p);
        let blocks: Vec<&Block> = order.iter().map(|k| &*p.blocks[*k]).collect();
        let (mut src, mut dst) = (HashMap::new(), HashMap::new());
        let mut sites_before = vec![0];
        for (k, b) in blocks.iter().enumerate() {
            src.extend(b.tail.labels().iter().map(|l| (*l, k)));
            dst.extend(b.head.labels().iter().map(|l| (*l, k)));
            let calls = b.body.iter().filter(|i| matches!(i, Instr::Call { .. }));
            sites_before.push(sites_before[k] + calls.count());
        }
        ProcCode {
            prefix: target.prefix(),
            target,
            blocks,
            order,
            calls: sites_before.last().is_some_and(|n| *n > 0),
            sites_before,
            src,
            dst,
            layout,
            temp_slots: 0,
            sites: 0,
            out: String::new(),
            links: Vec::new(),
            ask: Ask::new(far, long),
            calls_out: Vec::new(),
            shorts: Vec::new(),
            slots: Vec::new(),
            block: 0,
            steps: Vec::new(),
            flows: Vec::new(),
        }
    }

    /// The R-MIR index of each block, in emission order.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// The code of the block at emission position `k` alone: what
    /// [`ProcCode::emit`] emits for it. No state crosses a block: the
    /// head sets the registers' values, each statement's code is assigned
    /// on its own ([`crate::spill::assign`]), and the call sites before it
    /// are counted from the blocks before it.
    pub fn block(&mut self, k: usize) -> Result<Emitted, Error> {
        let b = self.blocks[k];
        self.block = self.order[k];
        self.sites = self.sites_before[k];
        self.head(&b.head)?;
        // where the block's own code starts (cut points, crate README)
        _ = writeln!(self.out, "{}:", self.target.body(self.block));
        for (j, i) in b.body.iter().enumerate() {
            self.instr(j, i)?;
        }
        self.tail(&b.tail)?;
        Ok(Emitted {
            text: std::mem::take(&mut self.out),
            links: std::mem::take(&mut self.links),
            calls: std::mem::take(&mut self.calls_out),
            slots: std::mem::take(&mut self.temp_slots),
            shorts: std::mem::take(&mut self.shorts),
            steps: std::mem::take(&mut self.steps),
            flows: std::mem::take(&mut self.flows),
            reads: self.ask.take(),
        })
    }

    /// Piece `i` of the flow template instance `f`; the instance is
    /// recorded with its piece 0.
    fn flow(&mut self, f: FlowInst, i: usize) {
        self.out += &f.piece(i).unwrap_or_default();
        if i == 0 {
            self.flows.push(FlowStep {
                target: self.target,
                inst: f,
            });
        }
    }

    /// The instance that carries label `l` (which does not fall through),
    /// with the piece at its jump and the piece at its landing.
    fn pair(&mut self, l: Label) -> (FlowInst, usize, usize) {
        let cond = self.layout.cond();
        let (s, t) = (self.asm('s', l), self.asm('t', l));
        let near = |name| FlowInst::of(name, vec![cond], vec![s.clone(), t.clone()], 0);
        let (to, from): (&'a Block, _) = (self.blocks[self.dst[&l]], self.src.get(&l));
        let (link, entry) = match &to.head {
            Link::Fork(g) => (g, true),
            _ => match &from.map(|k| self.blocks[*k]).expect("a source").tail {
                Link::Fork(f) => (f, false),
                _ => return (FlowInst::of("jump", vec![], vec![s, t], 0), 0, 1),
            },
        };
        let plan = self.plan(link.labels);
        let js = self.asm('s', plan.jump);
        if self.ask.far(&js) {
            let other = plan.other.map(|o| (self.asm('s', o), self.asm('t', o)));
            let f = far::inst(cond, &self.hop(plan.jump), other, entry);
            return match (l == plan.jump, entry) {
                (true, _) => (f, 0, 1),
                (false, false) => (f, 0, 2),
                (false, true) => (f, 2, 1),
            };
        }
        match (l == plan.jump, entry) {
            (true, false) => (near("cond-jump"), 0, 1),
            (true, true) => (near("cond-entry"), 0, 1),
            (false, _) => (FlowInst::of("jump", vec![], vec![s, t], 0), 0, 1),
        }
    }

    fn asm(&self, kind: char, l: Label) -> String {
        self.target.link(kind, l)
    }

    /// The asm labels of `l` in the far form.
    fn hop(&self, l: Label) -> Hop {
        let a = |kind| self.asm(kind, l);
        Hop {
            s: a('s'),
            t: a('t'),
            n: a('n'),
            h: a('h'),
            k: a('k'),
            f: a('f'),
        }
    }

    fn falls(&self, l: Label) -> bool {
        match (self.src.get(&l), self.dst.get(&l)) {
            (Some(s), Some(d)) => *d == s + 1,
            _ => false,
        }
    }

    /// The plan of a conditional jump or entry with these labels.
    fn plan(&self, labels: [Label; 2]) -> Plan {
        let [l1, l2] = labels;
        match (self.falls(l1), self.falls(l2)) {
            (_, true) => Plan {
                jump: l1,
                negate: false,
                other: None,
            },
            (true, false) => Plan {
                jump: l2,
                negate: true,
                other: None,
            },
            (false, false) => Plan {
                jump: l1,
                negate: false,
                other: Some(l2),
            },
        }
    }

    /// The code that computes `X` (the condition of `f`, negated as `plan`
    /// says) into the condition register, reading `f`'s values from their
    /// variables' homes.
    fn cond_code(&mut self, f: &Fork, plan: &Plan) -> Result<Vec<Op>, Error> {
        let x = match plan.negate {
            true => Expr::Not(Box::new(f.cond.clone())),
            false => f.cond.clone(),
        };
        let vals = f.values.clone();
        let reg = move |v: Value| V::Var(vals.iter().position(|w| *w == v).unwrap_or(0));
        self.select(&reg, |s| s.xor_into(V::Cond, &x))
    }

    /// The code `sel` selects, on PISA-T registers: in
    /// [`Mode::Uncompute`] with as many temporaries as fit without spilling
    /// ([`Layout::temp_regs`]); when that fails, in [`Mode::Keep`]
    /// in a spilled layout (crate::select).
    fn select(
        &mut self,
        reg: &dyn Fn(Value) -> V,
        sel: impl Fn(&mut Sel),
    ) -> Result<Vec<Op>, Error> {
        let cap = self.layout.temp_regs();
        let mut modes = vec![Mode::Uncompute { cap }];
        if self.layout.is_spilled() {
            modes.push(Mode::Keep);
        }
        let mut need = 0;
        for mode in modes {
            let mut s = Sel::new(reg, mode);
            sel(&mut s);
            match s.finish() {
                Ok(code) => return self.assign(&code),
                Err(n) => need = n,
            }
        }
        Err(Error::TooManyTemporaries {
            vars: self.layout.vars(),
            need,
        })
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
    fn step(&mut self, at: At, ops: &[Op]) {
        let insts: Vec<_> = ops.iter().map(|o| o.inst()).collect();
        self.put(at, &op::lines(&insts), insts);
    }

    /// A step of the operations whose asm lines are `lines` and rule
    /// instances `insts` ([`ProcCode::step`]).
    fn put(&mut self, at: At, lines: &str, insts: Vec<Inst>) {
        _ = writeln!(self.out, "{}:", self.target.step(self.block, at));
        self.out += lines;
        self.steps.push(Step {
            target: self.target,
            block: self.block,
            at,
            insts,
        });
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

    fn head(&mut self, head: &Link) -> Result<(), Error> {
        self.slots = head.values().to_vec();
        let (lk, sp) = (link(), stack());
        match head {
            Link::Ends(_) if self.target == Target::Main => {
                // the stack starts past the frame (regs)
                if self.layout.stack_start() > 0 {
                    let f = self.layout.stack_start();
                    self.flow(FlowInst::of("main-start", vec![sp], vec![], f), 0);
                }
            }
            Link::Ends(_) => {
                let entry = vec![self.target.entry()];
                let f = match self.calls {
                    true => FlowInst::of("entry-save", vec![lk, sp], entry, LINK_WORDS),
                    false => FlowInst::of("entry", vec![lk], entry, 0),
                };
                self.flow(f, 0);
            }
            Link::Jump(l, _) => {
                if !self.falls(*l) {
                    let (f, _, at) = self.pair(*l);
                    self.flow(f, at);
                }
                if let Link::Fork(f) = &self.blocks[self.src[l]].tail {
                    let plan = self.plan(f.labels);
                    let code = self.cond_code(f, &plan)?;
                    self.step(At::Head, &inverse(&code));
                }
            }
            Link::Fork(g) => {
                let plan = self.plan(g.labels);
                let (t, s) = (self.asm('t', plan.jump), self.asm('s', plan.jump));
                let code = self.cond_code(g, &plan)?;
                if !self.ask.far(&s) {
                    if let Some(o) = plan.other {
                        let (f, _, at) = self.pair(o);
                        self.flow(f, at);
                    }
                    self.shorts.push((s, t));
                }
                let (f, _, at) = self.pair(plan.jump);
                self.flow(f, at);
                self.step(At::Head, &inverse(&code));
            }
        }
        Ok(())
    }

    fn tail(&mut self, tail: &Link) -> Result<(), Error> {
        self.in_order(tail.values())?;
        let (lk, sp) = (link(), stack());
        match tail {
            Link::Ends(_) if self.target == Target::Main => {
                let exit = vec![Target::Main.exit()];
                let f = match self.layout.stack_start() {
                    0 => FlowInst::of("main-halt", vec![], exit, 0),
                    f => FlowInst::of("main-end", vec![sp], exit, f),
                };
                self.flow(f, 0);
            }
            Link::Ends(_) => {
                let (entry, exit) = (self.target.entry(), self.target.exit());
                self.links.push((exit.clone(), entry.clone()));
                let labels = vec![exit, entry];
                let f = match self.calls {
                    true => FlowInst::of("exit-save", vec![lk, sp], labels, LINK_WORDS),
                    false => FlowInst::of("exit", vec![lk], labels, 0),
                };
                self.flow(f, 0);
            }
            Link::Jump(l, _) => {
                if let Link::Fork(g) = &self.blocks[self.dst[l]].head {
                    let plan = self.plan(g.labels);
                    let code = self.cond_code(g, &plan)?;
                    self.step(At::Tail, &code);
                }
                if !self.falls(*l) {
                    let (f, at, _) = self.pair(*l);
                    self.flow(f, at);
                }
            }
            Link::Fork(f) => {
                let plan = self.plan(f.labels);
                let code = self.cond_code(f, &plan)?;
                self.step(At::Tail, &code);
                let (s, t) = (self.asm('s', plan.jump), self.asm('t', plan.jump));
                let (f, at, _) = self.pair(plan.jump);
                self.flow(f, at);
                if !self.ask.far(&s) {
                    self.shorts.push((s, t));
                    if let Some(o) = plan.other {
                        let (f, at, _) = self.pair(o);
                        self.flow(f, at);
                    }
                }
            }
        }
        Ok(())
    }

    fn instr(&mut self, j: usize, i: &Instr) -> Result<(), Error> {
        match i {
            Instr::Update { op, dst, src, e } => self.update(j, *op, (*dst, *src), e)?,
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let code = self.assign(&[Op::Swap(V::Var(a), V::Var(b))])?;
                self.step(At::Stmt(j), &code);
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
                self.flow(long::inst(lk, &labels, k), 0);
                self.calls_out.push(labels);
                self.slots.clone_from(results);
            }
        }
        Ok(())
    }
}
