//! The clean-ancilla regions of a block (issue #26, slices 1 and 2): where a
//! store variable goes from a word known to be 0, through updates only or a
//! pure `call`/`uncall` pair, back to that same word, so that a `burn` (which
//! gives 0) can stand in for the uncomputation.
//!
//! **Known 0.** A value of `main`'s entry block head whose variable the
//! entry contract makes 0 on every bit (`zero[s] == u32::MAX`, the
//! lifter's contract for its ancillas), the result of a `burn` (R-BURN
//! gives 0) or of a `parkz`/`wakez` (NullZero needs the word 0), a known-0
//! word preserved across `park`/`wake` or transferred by `swap`, the end of
//! an update region below (its word is its base's), a variable left
//! unmodified by a pure in-place call, and any clean ancilla restored by a
//! matched `call`/`uncall` pair.
//!
//! **Update regions (slice 1).** From a known-0 value `v0` of variable `s`,
//! the chain of updates `c1 … cm` of `s` (each consumes the last one's
//! result) is matched as a stack: an update that is the exact inverse of the
//! top (the inverse operator, `recant_mir::invert::op`, and an equal operand,
//! the same values, so the same words) pops it, any other pushes. When the
//! stack is empty again the region ends: `vm` holds `v0`'s word, 0.
//!
//! **Call pairs (slice 2).** When a pure, flag-free, memory-free procedure
//! `p` (`crate::call_ancilla::summarize`) is invoked as `call p`, every slot
//! in `p`'s net-modified set is known 0 before `call p`, no intervening
//! instruction writes any slot `p` reads or writes, and a matching `uncall p`
//! follows (or symmetrically `uncall p; ...; call p`), `uncall p` can be
//! replaced by one `burn` per net-modified slot (`crate::pebble`).

use crate::call_ancilla;
pub use crate::call_ancilla::{CallAncilla, ProcSummary, summarize};
use recant_mir::invert;
use recant_mir::ir::{Block, Dir, Expr, FlagOp, Instr, Link, UpdateOp, Value};
use std::collections::HashMap;

/// One clean-ancilla update region of a block.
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

/// An open update chain: its base, the updates so far and their stack.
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

/// An active computing call awaiting its matching inverse call in the block.
struct PendingCall {
    proc: usize,
    dir: Dir,
    pos: usize,
    modified: Vec<usize>,
}

/// The variable of each value a block defines or its head gives, as
/// `crate::region` assigns them (an update's result takes its source's
/// variable, a swap's `dst.0` takes `src.0`'s, a call's results are in
/// store order).
pub(crate) fn slots(b: &Block) -> HashMap<Value, usize> {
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

/// The clean-ancilla update regions of `b`, a block of a well-formed procedure
/// (`entry`: the procedure's entry block of `main`, whose head values meet
/// the contract `zero`), in the order they end.
pub fn regions(b: &Block, entry: bool, zero: &[u32]) -> Vec<Ancilla> {
    regions_in(b, entry, zero, &[]).0
}

/// Clean-ancilla region closed by one [`ZeroTrack::step`].
pub(crate) enum ZeroEvent {
    None,
    Update(Ancilla),
    Call(CallAncilla),
}

/// Canonical per-block forward known-zero tracker shared by [`regions_in`] and
/// `crate::park_opt::spans`.
pub(crate) struct ZeroTrack<'b> {
    known_zero: Vec<bool>,
    parked: Vec<bool>,
    open: HashMap<usize, Open<'b>>,
    pending: Vec<PendingCall>,
}

impl<'b> ZeroTrack<'b> {
    /// Initialize known-zero state at `b`'s head under entry contract `zero`.
    pub(crate) fn new(b: &Block, entry: bool, zero: &[u32]) -> ZeroTrack<'b> {
        let n_vars = b.head.values().len();
        let mut open = HashMap::new();
        let mut known_zero = vec![false; n_vars];
        if entry && matches!(b.head, Link::Ends(_)) {
            for (s, v) in b.head.values().iter().enumerate() {
                if zero.get(s) == Some(&u32::MAX) {
                    open.insert(s, Open::at(*v));
                    known_zero[s] = true;
                }
            }
        }
        ZeroTrack {
            known_zero,
            parked: vec![false; n_vars],
            open,
            pending: Vec::new(),
        }
    }

    /// Whether store variable `slot` is statically proved `0` at this point.
    pub(crate) fn is_zero(&self, slot: usize) -> bool {
        self.known_zero[slot]
    }

    /// Advance the tracker across instruction `i` at body index `pos`.
    pub(crate) fn step(
        &mut self,
        pos: usize,
        i: &'b Instr,
        slot: &HashMap<Value, usize>,
        sums: &[ProcSummary],
    ) -> ZeroEvent {
        let n_vars = self.known_zero.len();
        match i {
            Instr::Update { op, dst, src, e } => {
                let s = slot[src];
                self.pending.retain(|p| !sums[p.proc].touch[s]);
                let mut closed = None;
                if let Some(o) = self.open.get_mut(&s) {
                    if o.stack.last() == Some(&(invert::op(*op), e)) {
                        o.stack.pop();
                    } else {
                        o.stack.push((*op, e));
                    }
                    o.chain.push(pos);
                    o.vals.push(*dst);
                    if o.stack.is_empty() {
                        let done = std::mem::replace(o, Open::at(*dst));
                        closed = Some(Ancilla {
                            slot: s,
                            readers: vec![Vec::new(); done.chain.len()],
                            chain: done.chain,
                            vals: done.vals,
                        });
                    }
                }
                self.known_zero[s] = closed.is_some();
                closed.map_or(ZeroEvent::None, ZeroEvent::Update)
            }
            Instr::Flag { op, dst, src } => {
                let s = slot[src];
                self.pending.retain(|p| !sums[p.proc].touch[s]);
                self.open.remove(&s);
                match op {
                    FlagOp::Burn => {
                        self.parked[s] = false;
                        self.known_zero[s] = true;
                        self.open.insert(s, Open::at(*dst));
                    }
                    FlagOp::Park { z } => {
                        self.parked[s] = true;
                        self.known_zero[s] |= *z;
                    }
                    FlagOp::Wake { z } => {
                        self.parked[s] = false;
                        self.known_zero[s] |= *z;
                        if self.known_zero[s] {
                            self.open.insert(s, Open::at(*dst));
                        }
                    }
                    FlagOp::Unburn
                    | FlagOp::InExch
                    | FlagOp::InEnd
                    | FlagOp::OutCommit
                    | FlagOp::UnInExch
                    | FlagOp::UnInEnd
                    | FlagOp::UnOutCommit => {
                        self.parked[s] = false;
                        self.known_zero[s] = false;
                    }
                }
                ZeroEvent::None
            }
            Instr::Mem { src, .. } => {
                let s = slot[src];
                self.pending.retain(|p| !sums[p.proc].touch[s]);
                self.open.remove(&s);
                self.known_zero[s] = false;
                ZeroEvent::None
            }
            Instr::Swap { dst, src } => {
                let (a, c) = (slot[&src.0], slot[&src.1]);
                self.pending
                    .retain(|p| !sums[p.proc].touch[a] && !sums[p.proc].touch[c]);
                self.open.remove(&a);
                self.open.remove(&c);
                if a != c {
                    self.known_zero.swap(a, c);
                    if self.known_zero[a] && !self.parked[a] {
                        self.open.insert(a, Open::at(dst.0));
                    }
                    if self.known_zero[c] && !self.parked[c] {
                        self.open.insert(c, Open::at(dst.1));
                    }
                } else {
                    self.known_zero[a] = false;
                }
                ZeroEvent::None
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let pure = call_ancilla::in_place(args, slot, n_vars)
                    && results.len() == n_vars
                    && sums.get(*proc).is_some_and(|ps| ps.pure_inplace);
                let matched = pure
                    .then(|| {
                        self.pending
                            .iter()
                            .rposition(|p| p.proc == *proc && p.dir == dir.flip())
                    })
                    .flatten();
                let mut ev = ZeroEvent::None;
                if let Some(idx) = matched {
                    let m = self.pending.remove(idx);
                    let w = &sums[*proc].writes;
                    self.pending
                        .retain(|p| !(0..n_vars).any(|s| w[s] && sums[p.proc].touch[s]));
                    for &s in &m.modified {
                        self.known_zero[s] = true;
                    }
                    ev = ZeroEvent::Call(CallAncilla {
                        proc: *proc,
                        call: m.pos,
                        uncall: pos,
                        slots: m.modified,
                    });
                } else if pure {
                    let ps = &sums[*proc];
                    self.pending
                        .retain(|p| !(0..n_vars).any(|s| ps.writes[s] && sums[p.proc].touch[s]));
                    let modified: Vec<usize> = (0..n_vars).filter(|&s| ps.modified[s]).collect();
                    if !modified.is_empty()
                        && modified
                            .iter()
                            .all(|&s| self.known_zero[s] && !self.parked[s])
                    {
                        self.pending.push(PendingCall {
                            proc: *proc,
                            dir: *dir,
                            pos,
                            modified: modified.clone(),
                        });
                    }
                    for s in modified {
                        self.known_zero[s] = false;
                    }
                } else {
                    self.pending.clear();
                    self.known_zero.fill(false);
                }
                self.open.clear();
                if results.len() == n_vars {
                    for (s, &v) in results.iter().enumerate() {
                        if self.known_zero[s] && !self.parked[s] {
                            self.open.insert(s, Open::at(v));
                        }
                    }
                }
                ev
            }
        }
    }
}

/// Both the update regions and the `call`/`uncall` clean-ancilla pairs of `b`,
/// using the module's procedure summaries `sums` (`crate::call_ancilla::summarize`).
pub fn regions_in(
    b: &Block,
    entry: bool,
    zero: &[u32],
    sums: &[ProcSummary],
) -> (Vec<Ancilla>, Vec<CallAncilla>) {
    let slot = slots(b);
    let mut track = ZeroTrack::new(b, entry, zero);
    let mut updates = Vec::new();
    let mut calls = Vec::new();
    for (pos, i) in b.body.iter().enumerate() {
        match track.step(pos, i, &slot, sums) {
            ZeroEvent::None => {}
            ZeroEvent::Update(a) => updates.push(a),
            ZeroEvent::Call(c) => calls.push(c),
        }
    }
    for a in &mut updates {
        fill_readers(b, a);
    }
    (updates, calls)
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
