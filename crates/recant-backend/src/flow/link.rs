//! A block's head and tail ([`super::ProcCode::block`]): the
//! branch/come-from pair of each of its labels that does not fall
//! through, the condition code of a two-way link and its far forms
//! ([`super`]'s module docs, [`crate::far`]).

use super::ProcCode;
use crate::far::{self, Hop};
use crate::op::{Op, inverse};
use crate::regs::{Home, LINK_WORDS, link, stack};
use crate::rules::flows::FlowInst;
use crate::spill::V;
use crate::{At, Error, Target};
use recant_emu::isa::Reg;
use recant_mir::ir::{BinOp, Block, Expr, Fork, Label, Link, Value};

/// Whether `cond` (negated when `negate`) is equivalent in nonzero-ness to a
/// single SSA value `v`, so a branch/come-from can test `v`'s resident register
/// directly without computing into `Layout::cond` (#692).
///
/// The five syntactic forms are pairwise disjoint between `negate = false` and
/// `negate = true`:
/// - `negate = false`: `v`, `!!v`, `!(v == 0)`, `!(0 == v)`
/// - `negate = true`:  `!v`, `v == 0`, `0 == v`
fn direct_var(cond: &Expr, negate: bool) -> Option<Value> {
    let eq_zero = |a: &Expr, b: &Expr| match (a, b) {
        (Expr::Val(v), Expr::Lit(0)) | (Expr::Lit(0), Expr::Val(v)) => Some(*v),
        _ => None,
    };
    match (negate, cond) {
        (false, Expr::Val(v)) => Some(*v),
        (false, Expr::Not(inner)) => match inner.as_ref() {
            Expr::Not(v) => match v.as_ref() {
                Expr::Val(v) => Some(*v),
                _ => None,
            },
            Expr::Bin(BinOp::Eq, a, b) => eq_zero(a, b),
            _ => None,
        },
        (true, Expr::Not(inner)) => match inner.as_ref() {
            Expr::Val(v) => Some(*v),
            _ => None,
        },
        (true, Expr::Bin(BinOp::Eq, a, b)) => eq_zero(a, b),
        _ => None,
    }
}

/// How a two-way link uses its labels: the label that branches (or jumps
/// to the `CBNZ`), whether `X` is the negated condition, and the label that
/// needs a separate `BRA`/`CBRA` (neither label falls through).
pub(super) struct Plan {
    pub(super) jump: Label,
    pub(super) negate: bool,
    other: Option<Label>,
}

impl<'a> ProcCode<'a> {
    /// Resident register that holds `f`'s branch condition directly (under
    /// `negate`), if any (#692; in memory modules too, #784).
    pub(super) fn direct_cond(&self, f: &Fork, negate: bool) -> Option<Reg> {
        let v = direct_var(&f.cond, negate)?;
        let idx = f.values.position(v)?;
        match self.layout.home(idx) {
            Home::Reg(r) if self.layout.is_cond_reg(r) => Some(r),
            _ => None,
        }
    }

    /// The instance that carries label `l` (which does not fall through),
    /// with the piece at its jump and the piece at its landing; a threaded
    /// block's labels share its `cond-pair` (`super::thread`).
    fn pair(&mut self, l: Label) -> (FlowInst, usize, usize) {
        if let Some(f) = self.threaded(l, true).or_else(|| self.threaded(l, false)) {
            return (f, 0, 1);
        }
        let (s, t) = (self.asm('s', l), self.asm('t', l));
        let (to, from): (&'a Block, _) = (self.at(self.graph.dst[&l]), self.graph.src.get(&l));
        let (link, entry) = match &to.head {
            Link::Fork(g) => (g, true),
            _ => match &from.map(|k| self.at(*k)).expect("a source").tail {
                Link::Fork(f) => (f, false),
                _ => return (FlowInst::of("jump", vec![], vec![s, t], 0), 0, 1),
            },
        };
        let plan = self.plan(link.labels);
        let cond = self
            .direct_cond(link, plan.negate)
            .unwrap_or_else(|| self.layout.cond());
        let near = |name| FlowInst::of(name, vec![cond], vec![s.clone(), t.clone()], 0);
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

    pub(super) fn asm(&self, kind: char, l: Label) -> String {
        let mut out = String::with_capacity(self.prefix.len() + 8);
        out.push_str(&self.prefix);
        out.push('_');
        out.push(kind);
        crate::rules::asm::push_u32(&mut out, l.0);
        out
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
        match (self.graph.src.get(&l), self.graph.dst.get(&l)) {
            (Some(s), Some(d)) => *d == s + 1,
            _ => false,
        }
    }

    /// The plan of a conditional jump or entry with these labels.
    pub(super) fn plan(&self, labels: [Label; 2]) -> Plan {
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
    /// says; `a ^ b` for an `X` of `!(a == b)`, nonzero exactly when `X`
    /// holds, #769) into the condition register, reading `f`'s values from their
    /// variables' homes; empty when [`ProcCode::direct_cond`] branches
    /// directly on a resident variable register (#692).
    fn cond_code(&mut self, f: &Fork, plan: &Plan) -> Result<Vec<Op>, Error> {
        if self.direct_cond(f, plan.negate).is_some() {
            return Ok(Vec::new());
        }
        let x = match (plan.negate, &f.cond) {
            // `!k` of a literal is the literal `k == 0` (no code when 0, #743)
            (true, Expr::Lit(k)) => Expr::Lit(u32::from(*k == 0)),
            (true, c) => Expr::Not(Box::new(c.clone())),
            (false, c) => c.clone(),
        };
        let vals = &f.values;
        let reg = move |v: Value| V::Var(vals.position(v).unwrap_or(0));
        let layout = self.layout;
        let vops = self.select_vops(&reg, |s| {
            s.names(layout, None, &x);
            // `!(a == b)` (no zero side) branches on `a ^ b`, its parts in
            // turn, never one `Xor` node (no `CSWAP` on a condition, #769)
            match crate::select::match_branch_ne(&x) {
                Some((a, b)) => {
                    s.xor_into(V::Cond, a);
                    s.xor_into(V::Cond, b);
                }
                None => s.xor_into(V::Cond, &x),
            }
        })?;
        self.assign(&vops)
    }

    pub(super) fn head(&mut self, head: &Link) -> Result<(), Error> {
        self.slots.reset(head.values());
        let (lk, sp) = (link(), stack());
        match head {
            Link::Ends(_) if self.target == Target::Main => {
                // the stack starts past the frame (regs), only needed when main calls
                if self.layout.stack_start() > 0 && self.calls() {
                    let f = self.layout.stack_start();
                    self.flow(FlowInst::of("main-start", vec![sp], vec![], f), 0)?;
                }
            }
            Link::Ends(_) => {
                let entry = vec![self.target.entry()];
                let f = match self.calls() {
                    true => FlowInst::of("entry-save", vec![lk, sp], entry, LINK_WORDS),
                    false => FlowInst::of("entry", vec![lk], entry, 0),
                };
                self.flow(f, 0)?;
            }
            Link::Jump(l, _) => {
                if !self.falls(*l) {
                    let (f, _, at) = self.pair(*l);
                    self.flow(f, at)?;
                }
                if let Link::Fork(f) = &self.at(self.graph.src[l]).tail {
                    let plan = self.plan(f.labels);
                    let code = self.cond_code(f, &plan)?;
                    if code.is_empty() {
                        self.step_with_len(At::Head, &[], 0);
                    } else {
                        self.step(At::Head, &inverse(&code))?;
                    }
                }
            }
            Link::Fork(g) => {
                let plan = self.plan(g.labels);
                let (t, s) = (self.asm('t', plan.jump), self.asm('s', plan.jump));
                let code = self.cond_code(g, &plan)?;
                if !self.ask.far(&s) {
                    if let Some(o) = plan.other {
                        let (f, _, at) = self.pair(o);
                        self.flow(f, at)?;
                    }
                    // a threaded entry's pair is its jump's (`super::thread`)
                    if self.threaded(plan.jump, false).is_none() {
                        self.shorts.push((s, t));
                    }
                }
                let (f, _, at) = self.pair(plan.jump);
                self.flow(f, at)?;
                if code.is_empty() {
                    self.step_with_len(At::Head, &[], 0);
                } else {
                    self.step(At::Head, &inverse(&code))?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn tail(&mut self, tail: &Link) -> Result<(), Error> {
        self.in_order(tail.values())?;
        let (lk, sp) = (link(), stack());
        match tail {
            Link::Ends(_) if self.target == Target::Main => {
                let exit = vec![Target::Main.exit()];
                let f = match (self.calls(), self.layout.stack_start()) {
                    (true, f) if f > 0 => FlowInst::of("main-end", vec![sp], exit, f),
                    _ => FlowInst::of("main-halt", vec![], exit, 0),
                };
                self.flow(f, 0)?;
            }
            Link::Ends(_) => {
                let (entry, exit) = (self.target.entry(), self.target.exit());
                self.links.push((exit.clone(), entry.clone()));
                let labels = vec![exit, entry];
                let f = match self.calls() {
                    true => FlowInst::of("exit-save", vec![lk, sp], labels, LINK_WORDS),
                    false => FlowInst::of("exit", vec![lk], labels, 0),
                };
                self.flow(f, 0)?;
            }
            Link::Jump(l, _) => {
                if let Link::Fork(g) = &self.at(self.graph.dst[l]).head {
                    let plan = self.plan(g.labels);
                    let code = self.cond_code(g, &plan)?;
                    self.step(At::Tail, &code)?;
                }
                if !self.falls(*l) {
                    let (f, at, _) = self.pair(*l);
                    self.flow(f, at)?;
                }
            }
            Link::Fork(f) => {
                let plan = self.plan(f.labels);
                let code = self.cond_code(f, &plan)?;
                self.step(At::Tail, &code)?;
                let (s, mut t) = (self.asm('s', plan.jump), self.asm('t', plan.jump));
                let (f, at, _) = self.pair(plan.jump);
                if f.flow == "cond-pair" {
                    t = f.labels[1].clone();
                }
                self.flow(f, at)?;
                if !self.ask.far(&s) {
                    self.shorts.push((s, t));
                    if let Some(o) = plan.other {
                        let (f, at, _) = self.pair(o);
                        self.flow(f, at)?;
                    }
                }
            }
        }
        Ok(())
    }
}
