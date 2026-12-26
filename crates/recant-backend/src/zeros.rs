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

use recant_mir::ids::IdMap;
use recant_mir::ir::{Instr, Label, Link, Proc, Value, Values};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Written {
    None,
    One(usize),
    Two(usize, usize),
    All,
}

impl Written {
    #[inline]
    pub(crate) fn contains(self, x: usize) -> bool {
        match self {
            Written::None | Written::All => false,
            Written::One(a) => a == x,
            Written::Two(a, b) => a == x || b == x,
        }
    }

    #[inline]
    pub(crate) fn may_write(self, x: usize) -> bool {
        matches!(self, Written::All) || self.contains(x)
    }

    #[inline]
    pub(crate) fn for_each(self, mut f: impl FnMut(usize)) {
        match self {
            Written::None | Written::All => {}
            Written::One(a) => f(a),
            Written::Two(a, b) => {
                f(a);
                f(b);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct SlotIndex {
    slots: Vec<Value>,
    runs: Vec<(u32, usize, usize)>,
    overlay: IdMap<Value, usize>,
    use_runs: bool,
    has_dups: bool,
}

impl SlotIndex {
    pub(crate) fn reset(&mut self, vs: &Values) {
        self.slots.clear();
        self.slots.extend(vs);
        self.overlay.clear();
        self.runs.clear();
        self.has_dups = false;
        let mut start = 0;
        let mut ok = true;
        for (first, len) in vs.spans() {
            if len == 0 {
                continue;
            }
            let lo = u64::from(first.0);
            let hi = lo + len as u64;
            if self.runs.len() >= 8 || hi > u64::from(u32::MAX) + 1 {
                ok = false;
                break;
            }
            if self.runs.iter().any(|&(f, l, _)| {
                let a = u64::from(f);
                let b = a + l as u64;
                lo < b && a < hi
            }) {
                ok = false;
                break;
            }
            self.runs.push((first.0, len, start));
            start += len;
        }
        self.use_runs = ok;
        if !ok {
            self.runs.clear();
            self.overlay.reserve(self.slots.len());
            for (i, &v) in self.slots.iter().enumerate() {
                if self.overlay.insert(v, i).is_some() {
                    self.has_dups = true;
                    self.overlay.clear();
                    break;
                }
            }
        }
    }

    #[inline]
    pub(crate) fn set(&mut self, idx: usize, dst: Value) {
        if self.has_dups {
            self.slots[idx] = dst;
            return;
        }
        let old = self.slots[idx];
        if old == dst {
            return;
        }
        if self.position(dst).is_some() {
            self.has_dups = true;
            self.slots[idx] = dst;
            return;
        }
        self.slots[idx] = dst;
        if self.overlay.get(&old) == Some(&idx) {
            self.overlay.remove(&old);
        }
        self.overlay.insert(dst, idx);
    }

    #[inline]
    pub(crate) fn at(&self, idx: usize) -> Value {
        self.slots[idx]
    }

    #[inline]
    pub(crate) fn has_dups(&self) -> bool {
        self.has_dups
    }

    #[inline]
    pub(crate) fn as_slice(&self) -> &[Value] {
        &self.slots
    }

    #[inline]
    pub(crate) fn position(&self, v: Value) -> Option<usize> {
        if self.has_dups {
            return self.slots.iter().position(|w| *w == v);
        }
        if let Some(&idx) = self.overlay.get(&v)
            && self.slots.get(idx) == Some(&v)
        {
            return Some(idx);
        }
        if self.use_runs {
            return self.runs.iter().find_map(|&(first, len, start)| {
                if v.0 < first {
                    return None;
                }
                let off = (v.0 - first) as usize;
                if off < len {
                    let idx = start + off;
                    (self.slots.get(idx) == Some(&v)).then_some(idx)
                } else {
                    None
                }
            });
        }
        None
    }

    #[inline]
    pub(crate) fn reg(&self, v: Value) -> usize {
        self.position(v).unwrap_or(0)
    }

    pub(crate) fn written(&self, i: &Instr) -> Written {
        match i {
            Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => {
                match self.position(*src) {
                    Some(a) => Written::One(a),
                    None => Written::None,
                }
            }
            Instr::Swap { src, .. } => match (self.position(src.0), self.position(src.1)) {
                (Some(a), Some(b)) => Written::Two(a, b),
                (Some(a), None) | (None, Some(a)) => Written::One(a),
                (None, None) => Written::None,
            },
            Instr::Call { .. } => Written::All,
        }
    }

    pub(crate) fn step(&mut self, i: &Instr) {
        let _ = self.step_written(i);
    }

    pub(crate) fn step_written(&mut self, i: &Instr) -> Written {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => match self.position(*src) {
                Some(k) => {
                    self.set(k, *dst);
                    Written::One(k)
                }
                None => Written::None,
            },
            Instr::Swap { dst, src } => match (self.position(src.0), self.position(src.1)) {
                (Some(a), Some(b)) => {
                    self.set(a, dst.0);
                    self.set(b, dst.1);
                    Written::Two(a, b)
                }
                (Some(a), None) | (None, Some(a)) => Written::One(a),
                (None, None) => Written::None,
            },
            Instr::Call { results, .. } => {
                self.reset(results);
                Written::All
            }
        }
    }
}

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

#[derive(Clone)]
enum BlockKill {
    Pending,
    All,
    Slots(Vec<usize>),
}

#[doc = "The variables guaranteed 0 on exit from block `k` given entry-zero variables `zero_in`."]
pub fn post_block(p: &Proc, k: usize, zero_in: &[usize]) -> Vec<usize> {
    if zero_in.is_empty() {
        return Vec::new();
    }
    let mut slots = SlotIndex::default();
    let kill = block_kill(p, k, &mut slots);
    if zero_in.windows(2).all(|w| w[0] < w[1]) {
        post_with_kill(zero_in, &kill)
    } else {
        let mut sorted = zero_in.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        post_with_kill(&sorted, &kill)
    }
}

fn block_kill(p: &Proc, k: usize, slots: &mut SlotIndex) -> BlockKill {
    let b = &p.blocks[k];
    if b.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
        return BlockKill::All;
    }
    slots.reset(b.head.values());
    let mut out = Vec::new();
    for i in &b.body {
        slots.step_written(i).for_each(|x| out.push(x));
    }
    out.sort_unstable();
    out.dedup();
    BlockKill::Slots(out)
}

fn post_with_kill(zero_in: &[usize], kill: &BlockKill) -> Vec<usize> {
    let kill = match kill {
        BlockKill::Pending | BlockKill::All => return Vec::new(),
        BlockKill::Slots(kill) => kill,
    };
    let mut out = Vec::with_capacity(zero_in.len());
    let mut ki = 0usize;
    for &z in zero_in {
        while ki < kill.len() && kill[ki] < z {
            ki += 1;
        }
        if ki < kill.len() && kill[ki] == z {
            continue;
        }
        out.push(z);
    }
    out
}

fn intersect_sorted(a: &[usize], b: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(a.len().min(b.len()));
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    out
}

fn post_cached(
    p: &Proc,
    k: usize,
    zero_in: &[usize],
    kills: &mut [BlockKill],
    slots: &mut SlotIndex,
) -> Vec<usize> {
    if zero_in.is_empty() {
        return Vec::new();
    }
    if matches!(kills[k], BlockKill::Pending) {
        kills[k] = block_kill(p, k, slots);
    }
    post_with_kill(zero_in, &kills[k])
}

#[doc = "The `begin` block of `p`."]
pub fn begin(p: &Proc) -> Option<usize> {
    p.blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
}

#[doc = "Every control-flow edge of `p`, `(pred, succ)` by block index."]
pub fn edges(p: &Proc) -> Vec<(usize, usize)> {
    let mut dst: IdMap<Label, usize> = IdMap::default();
    for (k, b) in p.blocks.iter().enumerate() {
        for &l in b.head.labels() {
            dst.insert(l, k);
        }
    }
    let mut out = Vec::with_capacity(p.blocks.len());
    for (k, b) in p.blocks.iter().enumerate() {
        for l in b.tail.labels() {
            if let Some(&s) = dst.get(l) {
                out.push((k, s));
            }
        }
    }
    out
}

#[doc = "Each block's must-zero set at its start: one sorted `Vec` per block of `p`, empty when `zero` is."]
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
    let mut zin: Vec<Option<Vec<usize>>> = vec![None; n];
    let mut zout: Vec<Option<Vec<usize>>> = vec![None; n];
    let mut kills = vec![BlockKill::Pending; n];
    let mut slots = SlotIndex::default();
    let mut z0 = zero.to_vec();
    z0.sort_unstable();
    z0.dedup();
    zout[b0] = Some(post_cached(p, b0, &z0, &mut kills, &mut slots));
    zin[b0] = Some(z0);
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
        let mut acc: Option<Vec<usize>> = None;
        for &pr in &preds[k] {
            let Some(post) = &zout[pr] else { continue };
            acc = Some(match acc {
                None => post.clone(),
                Some(a) => intersect_sorted(&a, post),
            });
        }
        if let Some(ref zs) = acc
            && acc != zin[k]
        {
            zout[k] = Some(post_cached(p, k, zs, &mut kills, &mut slots));
            zin[k] = acc;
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

#[cfg(test)]
#[path = "zeros_tests.rs"]
mod tests;
