use crate::zeros::SlotIndex;
use recant_mir::ir::{Block, Expr, FlagOp, Instr, Module, Proc, UpdateOp, Value, Values};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delta {
    Off(u32),
    Any,
}

fn spans_disjoint(vs: &Values) -> bool {
    let mut runs = [(0u64, 0u64); 8];
    let mut len = 0usize;
    for (first, n) in vs.spans() {
        if n == 0 {
            continue;
        }
        if len >= 8 {
            return false;
        }
        let lo = u64::from(first.0);
        let hi = lo + n as u64;
        if hi > u64::from(u32::MAX) + 1 {
            return false;
        }
        if runs[..len].iter().any(|&(a, b)| lo < b && a < hi) {
            return false;
        }
        runs[len] = (lo, hi);
        len += 1;
    }
    true
}

fn mark_any(d: &mut [Delta], dirty: &mut Vec<usize>, k: usize) {
    if k < d.len() {
        if d[k] == Delta::Off(0) {
            dirty.push(k);
        }
        d[k] = Delta::Any;
    }
}

fn mark_add(d: &mut [Delta], dirty: &mut Vec<usize>, k: usize, c: u32) {
    if k < d.len()
        && let Delta::Off(o) = &mut d[k]
    {
        let was_zero = *o == 0;
        *o = o.wrapping_add(c);
        if was_zero && *o != 0 {
            dirty.push(k);
        }
    }
}

fn block_fallback(
    blk: &Block,
    n: usize,
    row: &mut [bool],
    callees: &mut Vec<usize>,
    num_procs: usize,
) {
    let mut at: HashMap<Value, usize> = blk
        .head
        .values()
        .iter()
        .enumerate()
        .map(|(i, v)| (v, i))
        .collect();
    let mut d = vec![Delta::Off(0); n];
    let set_any = |d: &mut [Delta], k: Option<usize>| {
        if let Some(k) = k.filter(|&k| k < d.len()) {
            d[k] = Delta::Any;
        }
    };
    for instr in &blk.body {
        match instr {
            Instr::Update { op, dst, src, e } => {
                let k = at.remove(src);
                if let Some(k) = k {
                    at.insert(*dst, k);
                }
                let add = match (op, e) {
                    (UpdateOp::Add, Expr::Lit(c)) => Some(*c),
                    (UpdateOp::Sub, Expr::Lit(c)) => Some(c.wrapping_neg()),
                    (UpdateOp::Xor | UpdateOp::Rotl | UpdateOp::Rotr, Expr::Lit(0)) => Some(0),
                    _ => None,
                };
                match (k.and_then(|k| d.get_mut(k)), add) {
                    (Some(Delta::Off(o)), Some(c)) => *o = o.wrapping_add(c),
                    _ => set_any(&mut d, k),
                }
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (at.remove(&src.0), at.remove(&src.1));
                if let (Some(a), Some(b)) = (a, b) {
                    at.insert(dst.0, a);
                    at.insert(dst.1, b);
                }
                set_any(&mut d, a);
                set_any(&mut d, b);
            }
            Instr::Call {
                proc,
                args,
                results,
                ..
            } => {
                for (i, v) in args.iter().enumerate() {
                    if at.get(&v) != Some(&i) {
                        set_any(&mut d, Some(i));
                    }
                }
                if *proc >= num_procs {
                    d.fill(Delta::Any);
                } else if !callees.contains(proc) {
                    callees.push(*proc);
                }
                at.clear();
                at.extend(results.iter().enumerate().map(|(i, v)| (v, i)));
            }
            Instr::Mem { dst, src, .. } | Instr::Flag { dst, src, .. } => {
                let k = at.remove(src);
                if let Some(k) = k {
                    at.insert(*dst, k);
                }
                if !matches!(
                    instr,
                    Instr::Flag {
                        op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                        ..
                    }
                ) {
                    set_any(&mut d, k);
                }
            }
        }
    }
    for (i, v) in blk.tail.values().iter().enumerate() {
        if at.get(&v) != Some(&i) {
            set_any(&mut d, Some(i));
        }
    }
    for (k, x) in d.into_iter().enumerate() {
        if x != Delta::Off(0) {
            row[k] = true;
        }
    }
}

struct BlockScratch {
    slots: SlotIndex,
    delta: Vec<Delta>,
    dirty: Vec<usize>,
}

impl BlockScratch {
    fn new(n: usize) -> Self {
        Self {
            slots: SlotIndex::default(),
            delta: vec![Delta::Off(0); n],
            dirty: Vec::with_capacity(16),
        }
    }
}

fn scan_block(
    blk: &Block,
    n: usize,
    row: &mut [bool],
    callees: &mut Vec<usize>,
    num_procs: usize,
    sc: &mut BlockScratch,
) {
    let head_vals = blk.head.values();
    if blk.body.is_empty() {
        if spans_disjoint(head_vals) {
            if head_vals == blk.tail.values() {
                return;
            }
            for (i, (h, t)) in head_vals.iter().zip(blk.tail.values().iter()).enumerate() {
                if h != t && i < n {
                    row[i] = true;
                }
            }
            let hlen = head_vals.len();
            let tend = blk.tail.values().len().min(n);
            if hlen < tend {
                row[hlen..tend].fill(true);
            }
            return;
        }
        block_fallback(blk, n, row, callees, num_procs);
        return;
    }
    let slots = &mut sc.slots;
    let d = &mut sc.delta;
    let dirty = &mut sc.dirty;
    slots.reset(head_vals);
    if slots.has_dups() {
        block_fallback(blk, n, row, callees, num_procs);
        return;
    }
    dirty.clear();
    let mut fallback = false;
    for instr in &blk.body {
        match instr {
            Instr::Update { op, dst, src, e } => {
                let Some(k) = slots.position(*src) else {
                    fallback = true;
                    break;
                };
                slots.set(k, *dst);
                if slots.has_dups() {
                    fallback = true;
                    break;
                }
                let add = match (op, e) {
                    (UpdateOp::Add, Expr::Lit(c)) => Some(*c),
                    (UpdateOp::Sub, Expr::Lit(c)) => Some(c.wrapping_neg()),
                    (UpdateOp::Xor | UpdateOp::Rotl | UpdateOp::Rotr, Expr::Lit(0)) => Some(0),
                    _ => None,
                };
                match add {
                    Some(c) => mark_add(d, dirty, k, c),
                    None => mark_any(d, dirty, k),
                }
            }
            Instr::Swap { dst, src } => {
                let (Some(a), Some(b)) = (slots.position(src.0), slots.position(src.1)) else {
                    fallback = true;
                    break;
                };
                if a == b {
                    fallback = true;
                    break;
                }
                slots.set(a, dst.0);
                slots.set(b, dst.1);
                if slots.has_dups() {
                    fallback = true;
                    break;
                }
                mark_any(d, dirty, a);
                mark_any(d, dirty, b);
            }
            Instr::Call {
                proc,
                args,
                results,
                ..
            } => {
                let cur = slots.as_slice();
                for (i, v) in args.iter().enumerate() {
                    if cur.get(i) != Some(&v) {
                        mark_any(d, dirty, i);
                    }
                }
                if *proc >= num_procs {
                    row.fill(true);
                } else if !callees.contains(proc) {
                    callees.push(*proc);
                }
                slots.reset(results);
                if slots.has_dups() {
                    fallback = true;
                    break;
                }
            }
            Instr::Mem { dst, src, .. } | Instr::Flag { dst, src, .. } => {
                let Some(k) = slots.position(*src) else {
                    fallback = true;
                    break;
                };
                slots.set(k, *dst);
                if slots.has_dups() {
                    fallback = true;
                    break;
                }
                if !matches!(
                    instr,
                    Instr::Flag {
                        op: FlagOp::Park { .. } | FlagOp::Wake { .. },
                        ..
                    }
                ) {
                    mark_any(d, dirty, k);
                }
            }
        }
    }
    if fallback {
        for &k in dirty.iter() {
            d[k] = Delta::Off(0);
        }
        dirty.clear();
        block_fallback(blk, n, row, callees, num_procs);
        return;
    }
    let cur = slots.as_slice();
    for (i, v) in blk.tail.values().iter().enumerate() {
        if cur.get(i) != Some(&v) && i < n {
            row[i] = true;
        }
    }
    for &k in dirty.iter() {
        if d[k] != Delta::Off(0) {
            row[k] = true;
        }
        d[k] = Delta::Off(0);
    }
    dirty.clear();
}

pub(super) fn module_writes_fast(m: &Module) -> Vec<Vec<bool>> {
    let n = m.vars.len();
    let np = m.procs.len();
    let mut out = vec![vec![false; n]; np];
    let mut edges: Vec<Vec<usize>> = vec![Vec::new(); np];
    let mut sc = BlockScratch::new(n);
    for (i, p) in m.procs.iter().enumerate() {
        for blk in &p.blocks {
            scan_block(blk, n, &mut out[i], &mut edges[i], np, &mut sc);
        }
    }
    loop {
        let mut changed = false;
        for i in 0..np {
            for &c in &edges[i] {
                if c == i {
                    continue;
                }
                for k in 0..n {
                    if out[c][k] && !out[i][k] {
                        out[i][k] = true;
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return out;
        }
    }
}

pub(super) fn proc_writes_fast(p: &Proc, n: usize, writes: &[Vec<bool>]) -> Vec<bool> {
    let mut row = vec![false; n];
    let mut callees = Vec::new();
    let mut sc = BlockScratch::new(n);
    for blk in &p.blocks {
        scan_block(blk, n, &mut row, &mut callees, writes.len(), &mut sc);
    }
    for c in callees {
        for (dst, &src) in row.iter_mut().zip(&writes[c]) {
            *dst |= src;
        }
    }
    row
}
