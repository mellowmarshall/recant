//! The clean-ancilla regions of a block (issue #26, slice 1): where a
//! store variable goes from a word known to be 0, through updates only,
//! back to that same word, so that a `burn` (which gives 0) can stand in
//! for the updates that only undo the computation.
//!
//! **Known 0.** A value of `main`'s entry block head whose variable the
//! entry contract makes 0 on every bit (`zero[s] == u32::MAX`, the
//! lifter's contract for its ancillas), the result of a `burn` (R-BURN
//! gives 0) or of a `wakez` (NullZero needs the word 0), and the end of a
//! region below (its word is its base's).
//!
//! **A region.** From a known-0 value `v0` of variable `s`, the chain of
//! updates `c1 … cm` of `s` (each consumes the last one's result) is
//! matched as a stack: an update that is the exact inverse of the top
//! (the inverse operator, `recant_mir::invert::op`, and an equal operand,
//! the same values, so the same words) pops it, any other pushes. When the
//! stack is empty again the region ends: `vm` holds `v0`'s word, 0. An
//! operand never reads its own variable (core R-CHK), and every value it
//! reads is defined before it, so equal operands are equal words. Any
//! other instruction on `s` (a swap, a call, a memory access, a flag) ends
//! the chain with no region. The values between, `v1 … v(m-1)`, are each
//! read by other instructions (the *uses*); the updates after the last of
//! those reads only bring `s` back to 0, and that tail is what a burn can
//! replace (`crate::pebble`).

use recant_mir::invert;
use recant_mir::ir::{Block, Expr, FlagOp, Instr, Link, UpdateOp, Value};
use std::collections::HashMap;

/// One clean-ancilla region of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ancilla {
    /// The store variable.
    pub slot: usize,
    /// The body positions of the updates `c1 … cm`, in order.
    pub chain: Vec<usize>,
    /// The values `v0 … vm`: `vals[i]` is `ci`'s result (`vals[0]` the
    /// base).
    pub vals: Vec<Value>,
    /// For each `i` in `1..m`, the body positions of the instructions
    /// other than the chain that read `vals[i]` (`readers[0]` is empty).
    pub readers: Vec<Vec<usize>>,
}

impl Ancilla {
    /// The updates of the chain.
    pub fn len(&self) -> usize {
        self.chain.len()
    }

    /// Never true: a region has at least two updates.
    pub fn is_empty(&self) -> bool {
        self.chain.is_empty()
    }

    /// The index `j` of the last value `vj` (`1 ≤ j < m`) that an
    /// instruction still in the block reads (`gone` says which positions
    /// are no longer), or 0 when none is read: the tail is `c(j+1) … cm`.
    pub fn last_read(&self, gone: &[bool]) -> usize {
        (1..self.len())
            .rev()
            .find(|&i| self.readers[i].iter().any(|&p| !gone[p]))
            .unwrap_or(0)
    }
}

/// An open chain: its base, the updates so far and their stack.
struct Open<'b> {
    chain: Vec<usize>,
    vals: Vec<Value>,
    stack: Vec<(UpdateOp, &'b Expr)>,
}

impl<'b> Open<'b> {
    fn at(base: Value) -> Open<'b> {
        Open {
            chain: Vec::new(),
            vals: vec![base],
            stack: Vec::new(),
        }
    }
}

/// The variable of each value a block defines or its head gives, as
/// `crate::region` assigns them (an update's result takes its source's
/// variable, a swap's `dst.0` takes `src.0`'s, a call's results are in
/// store order).
fn slots(b: &Block) -> HashMap<Value, usize> {
    let mut slot: HashMap<Value, usize> = b
        .head
        .values()
        .iter()
        .enumerate()
        .map(|(s, v)| (*v, s))
        .collect();
    for i in &b.body {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                let s = slot[src];
                slot.insert(*dst, s);
            }
            Instr::Swap { dst, src } => {
                let (a, c) = (slot[&src.0], slot[&src.1]);
                slot.insert(dst.0, a);
                slot.insert(dst.1, c);
            }
            Instr::Call { results, .. } => {
                slot.extend(results.iter().enumerate().map(|(s, v)| (*v, s)));
            }
        }
    }
    slot
}

/// The clean-ancilla regions of `b`, a block of a well-formed procedure
/// (`entry`: the procedure's entry block of `main`, whose head values meet
/// the contract `zero`), in the order they end.
pub fn regions(b: &Block, entry: bool, zero: &[u32]) -> Vec<Ancilla> {
    let slot = slots(b);
    let mut open: HashMap<usize, Open<'_>> = HashMap::new();
    if entry && matches!(b.head, Link::Ends(_)) {
        for (s, v) in b.head.values().iter().enumerate() {
            if zero.get(s) == Some(&u32::MAX) {
                open.insert(s, Open::at(*v));
            }
        }
    }
    let mut out = Vec::new();
    for (pos, i) in b.body.iter().enumerate() {
        match i {
            Instr::Update { op, dst, src, e } => {
                let s = slot[src];
                let Some(o) = open.get_mut(&s) else { continue };
                if o.stack.last() == Some(&(invert::op(*op), e)) {
                    o.stack.pop();
                } else {
                    o.stack.push((*op, e));
                }
                o.chain.push(pos);
                o.vals.push(*dst);
                if o.stack.is_empty() {
                    let done = std::mem::replace(o, Open::at(*dst));
                    out.push(Ancilla {
                        slot: s,
                        readers: vec![Vec::new(); done.chain.len()],
                        chain: done.chain,
                        vals: done.vals,
                    });
                }
            }
            Instr::Flag { op, dst, src } => {
                let s = slot[src];
                open.remove(&s);
                if matches!(op, FlagOp::Burn | FlagOp::Wake { z: true }) {
                    open.insert(s, Open::at(*dst));
                }
            }
            Instr::Mem { src, .. } => {
                open.remove(&slot[src]);
            }
            Instr::Swap { src, .. } => {
                open.remove(&slot[&src.0]);
                open.remove(&slot[&src.1]);
            }
            Instr::Call { .. } => open.clear(),
        }
    }
    for a in &mut out {
        fill_readers(b, a);
    }
    out
}

/// The readers of each value between `a`'s base and its end.
fn fill_readers(b: &Block, a: &mut Ancilla) {
    let index: HashMap<Value, usize> = (1..a.len()).map(|i| (a.vals[i], i)).collect();
    for (pos, ins) in b.body.iter().enumerate() {
        let read = match ins {
            Instr::Update { e, .. } => e,
            Instr::Mem { addr, .. } => addr,
            _ => continue,
        };
        read.each_value(&mut |v| {
            if let Some(&i) = index.get(&v)
                && a.readers[i].last() != Some(&pos)
            {
                a.readers[i].push(pos);
            }
        });
    }
}
