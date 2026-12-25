//! Block-local exit zeros (#786): an update of `main` that undoes the
//! last update of its variable, which was 0 before that one, leaves the
//! variable 0 again ([`Cancel::step`]). Its spilled store then skips the
//! `EXCH` ([`crate::spill`]): its pool register and its frame word are
//! both 0.
//!
//! The tracker is reset at each block of `main` and active only under an
//! entry-zero contract ([`crate::zeros`]). Per variable position it keeps
//! a LIFO stack of the updates since the block start (or since its last
//! swap, access or flag): the word before (`None`: 0), the operator, and
//! the operand in canonical form ([`Cancel::canon`]: a value at a position
//! that is 0 is `0`, a value restored under a new name is the oldest name
//! of its word). An update whose operator undoes the top's and whose
//! canonical operand is the top's pops it: the variable has its word
//! before again. When that word was 0, the variable is 0 again, and the
//! statement is a cancel. Any other update pushes. A swap, an access or a
//! flag drops its positions' stacks; a call drops everything.
//!
//! Only a variable that lives in the frame takes a cancel: a resident
//! one has no spill move to skip. The structural check does not trust
//! the tracker: each cancel's 0 is an obligation of the simulation
//! certificates (recant-smt `sim_zero`).

use crate::zeros::{SlotIndex, Written};
use recant_mir::invert;
use recant_mir::ir::{Expr, Instr, UpdateOp, Value};
use std::collections::{BTreeMap, HashMap};

/// One pushed update: the word before (`None`: 0), its operator and its
/// canonical operand.
type Undo = (Option<Value>, UpdateOp, Expr);

/// The block-local undo tracker (module doc).
#[derive(Default)]
pub struct Cancel {
    active: bool,
    stacks: BTreeMap<usize, Vec<Undo>>,
    rep: HashMap<Value, Value>,
}

impl Cancel {
    /// A tracker for one block: `active` under a contract in `main`.
    pub fn new(active: bool) -> Cancel {
        Cancel {
            active,
            ..Cancel::default()
        }
    }

    /// The oldest name of `v`'s word.
    fn rep(&self, v: Value) -> Value {
        self.rep.get(&v).copied().unwrap_or(v)
    }

    /// `e` in canonical form (module doc), with `slots` the value at each
    /// position and `zero` the positions that are 0.
    pub fn canon(&self, e: &Expr, slots: &[Value], zero: &[usize]) -> Expr {
        self.canon_by(e, &|v| slots.iter().position(|w| *w == v), zero)
    }

    /// Step `i`, with `slots` the value at each position before it, on
    /// the positions still 0 (`zero`, kept sorted). `frame(d)` says
    /// whether position `d` lives in the frame. Returns the position a
    /// cancel makes 0 again, if `i` is one.
    pub fn step(
        &mut self,
        i: &Instr,
        slots: &[Value],
        zero: &mut Vec<usize>,
        frame: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let Some(w) = crate::zeros::written(i, slots) else {
            // a call
            zero.clear();
            self.stacks.clear();
            self.rep.clear();
            return None;
        };
        let (Instr::Update { op, dst, src, e }, true, [d]) = (i, self.active, w.as_slice()) else {
            zero.retain(|x| !w.contains(x));
            w.iter().for_each(|d| _ = self.stacks.remove(d));
            return None;
        };
        let ce = self.canon(e, slots, zero);
        self.step_update(*d, *op, (*dst, *src), ce, zero, frame)
    }

    fn canon_by<F: Fn(Value) -> Option<usize>>(&self, e: &Expr, pos: &F, zero: &[usize]) -> Expr {
        let at = |e: &Expr| Box::new(self.canon_by(e, pos, zero));
        match e {
            Expr::Lit(k) => Expr::Lit(*k),
            Expr::Val(v) => match pos(*v) {
                Some(p) if zero.contains(&p) => Expr::Lit(0),
                _ => Expr::Val(self.rep(*v)),
            },
            Expr::Bin(op, a, b) => Expr::Bin(*op, at(a), at(b)),
            Expr::Not(a) => Expr::Not(at(a)),
            Expr::Shift(op, a, k) => Expr::Shift(*op, at(a), *k),
            Expr::Wide(lane, args) => Expr::Wide(*lane, Box::new(args.each_ref().map(|a| *at(a)))),
        }
    }

    fn step_update(
        &mut self,
        d: usize,
        op: UpdateOp,
        (dst, src): (Value, Value),
        ce: Expr,
        zero: &mut Vec<usize>,
        frame: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let stack = self.stacks.entry(d).or_default();
        let undoes = stack
            .last()
            .is_some_and(|(_, op0, e0)| op == invert::op(*op0) && ce == *e0);
        if !undoes {
            let before = (!zero.contains(&d)).then(|| self.rep(src));
            self.stacks.entry(d).or_default().push((before, op, ce));
            zero.retain(|x| *x != d);
            return None;
        }
        match stack.pop().and_then(|(b, ..)| b) {
            Some(b) => {
                self.rep.insert(dst, b);
                None
            }
            None if frame(d) => {
                if let Err(p) = zero.binary_search(&d) {
                    zero.insert(p, d);
                }
                Some(d)
            }
            None => None,
        }
    }

    pub(crate) fn step_indexed(
        &mut self,
        i: &Instr,
        slots: &SlotIndex,
        zero: &mut Vec<usize>,
        frame: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let w = slots.written(i);
        if w == Written::All {
            zero.clear();
            self.stacks.clear();
            self.rep.clear();
            return None;
        }
        let (Instr::Update { op, dst, src, e }, true, Written::One(d)) = (i, self.active, w) else {
            zero.retain(|&x| !w.contains(x));
            w.for_each(|d| _ = self.stacks.remove(&d));
            return None;
        };
        let ce = self.canon_by(e, &|v| slots.position(v), zero);
        self.step_update(d, *op, (*dst, *src), ce, zero, frame)
    }
}
