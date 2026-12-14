//! The entry-zero contract (#782): which store variables are 0 at the
//! start of each block of `main`, so a spilled first touch of such a
//! variable skips its `EXCH` ([`crate::spill`]).
//!
//! The contract ([`crate::compile_mem_under`]) gives, per variable, the
//! bits that are 0 at `main`'s entry. Only a full-word mask
//! (`u32::MAX`) makes the variable part of [`crate::Compiled::zero`].
//!
//! [`must_zero`] is a forward, monotone dataflow over `main`'s control
//! flow graph, by variable position:
//!
//! - The `begin` block starts with the contract's variables.
//! - In a block, each statement drops what it writes: an update's, an
//!   access's and a flag's variable, both of a swap's; a call drops all.
//! - A block's start is the intersection of its predecessors' ends (a
//!   loop's back edge drops each variable the loop writes).
//!
//! Procedures have no zero sets: their code never skips a move.

use recant_mir::ir::{Instr, Label, Link, Proc, Value};
use std::collections::{BTreeSet, HashMap, VecDeque};

/// The sorted positions `< vars` whose contract mask is a full word.
pub fn normalize(zero: &[u32], vars: usize) -> Vec<usize> {
    zero.iter()
        .take(vars)
        .enumerate()
        .filter(|(_, m)| **m == u32::MAX)
        .map(|(i, _)| i)
        .collect()
}

/// The partial masks of the contract (#793, [`crate::ranges`]): each
/// position `< vars` whose mask is neither 0 nor a full word, sorted.
pub fn bits(zero: &[u32], vars: usize) -> Vec<(usize, u32)> {
    zero.iter()
        .take(vars)
        .enumerate()
        .filter(|(_, m)| **m != 0 && **m != u32::MAX)
        .map(|(i, m)| (i, *m))
        .collect()
}

/// The positions a statement writes, with `slots` the value in each
/// position before it (`None`: a call, which drops every position).
pub fn written(i: &Instr, slots: &[Value]) -> Option<Vec<usize>> {
    let pos = |v: &Value| slots.iter().position(|w| w == v);
    match i {
        Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => {
            Some(pos(src).into_iter().collect())
        }
        Instr::Swap { src, .. } => Some([pos(&src.0), pos(&src.1)].into_iter().flatten().collect()),
        Instr::Call { .. } => None,
    }
}

/// The values each position holds after `i`, from `slots`.
pub fn step_slots(i: &Instr, slots: &mut Vec<Value>) {
    let pos = |s: &[Value], v: &Value| s.iter().position(|w| w == v);
    match i {
        Instr::Update { dst, src, .. }
        | Instr::Mem { dst, src, .. }
        | Instr::Flag { dst, src, .. } => {
            if let Some(k) = pos(slots, src) {
                slots[k] = *dst;
            }
        }
        Instr::Swap { dst, src } => {
            if let (Some(a), Some(b)) = (pos(slots, &src.0), pos(slots, &src.1)) {
                slots[a] = dst.0;
                slots[b] = dst.1;
            }
        }
        Instr::Call { results, .. } => *slots = results.to_vec(),
    }
}

/// The zero set at a block's end, from `zero_in` at its start.
pub fn post_block(p: &Proc, k: usize, zero_in: &[usize]) -> Vec<usize> {
    let b = &p.blocks[k];
    let mut zero: BTreeSet<usize> = zero_in.iter().copied().collect();
    let mut slots = b.head.values().to_vec();
    for i in &b.body {
        match written(i, &slots) {
            Some(w) => w.iter().for_each(|x| _ = zero.remove(x)),
            None => zero.clear(),
        }
        step_slots(i, &mut slots);
    }
    zero.into_iter().collect()
}

/// The `begin` block of `p` (its head is `begin`).
pub fn begin(p: &Proc) -> Option<usize> {
    p.blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
}

/// Every control-flow edge of `p`, `(pred, succ)` by block index.
pub fn edges(p: &Proc) -> Vec<(usize, usize)> {
    let dst: HashMap<Label, usize> = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(k, b)| b.head.labels().iter().map(move |l| (*l, k)))
        .collect();
    let mut out = Vec::new();
    for (k, b) in p.blocks.iter().enumerate() {
        for l in b.tail.labels() {
            if let Some(&s) = dst.get(l) {
                out.push((k, s));
            }
        }
    }
    out
}

/// Each block's must-zero set at its start (module doc): one sorted
/// `Vec` per block of `p`, all empty when `zero` is.
pub fn must_zero(p: &Proc, zero: &[usize]) -> Vec<Vec<usize>> {
    let n = p.blocks.len();
    if zero.is_empty() {
        return Vec::new();
    }
    let Some(b0) = begin(p) else {
        return vec![Vec::new(); n];
    };
    let mut preds = vec![Vec::new(); n];
    let mut succs = vec![Vec::new(); n];
    for (pr, s) in edges(p) {
        preds[s].push(pr);
        succs[pr].push(s);
    }
    // `None`: not reached yet (the top of the lattice)
    let mut zin: Vec<Option<Vec<usize>>> = vec![None; n];
    let mut zout: Vec<Option<BTreeSet<usize>>> = vec![None; n];
    zin[b0] = Some(zero.to_vec());
    zout[b0] = Some(post_block(p, b0, zero).into_iter().collect());
    let mut todo = VecDeque::new();
    let mut queued = vec![false; n];
    for &s in &succs[b0] {
        if s != b0 && !queued[s] {
            queued[s] = true;
            todo.push_back(s);
        }
    }
    while let Some(k) = todo.pop_front() {
        queued[k] = false;
        let mut acc: Option<BTreeSet<usize>> = None;
        for &pr in &preds[k] {
            let Some(post) = &zout[pr] else { continue };
            acc = Some(match acc {
                None => post.clone(),
                Some(a) => a.intersection(post).copied().collect(),
            });
        }
        let new = acc.map(|a| a.into_iter().collect::<Vec<_>>());
        if let Some(ref zs) = new
            && new != zin[k]
        {
            zout[k] = Some(post_block(p, k, zs).into_iter().collect());
            zin[k] = new;
            for &s in &succs[k] {
                if s != b0 && !queued[s] {
                    queued[s] = true;
                    todo.push_back(s);
                }
            }
        }
    }
    zin.into_iter().map(Option::unwrap_or_default).collect()
}
