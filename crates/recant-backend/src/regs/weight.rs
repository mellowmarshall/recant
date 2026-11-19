//! Loop-depth-weighted variable access scoring for spilled register
//! allocation (#624).
//!
//! When a module has more than [`super::MAX_RESIDENT`] variables and must
//! spill, we rank variables by their estimated dynamic access frequency so
//! loop-hot variables stay in resident registers (`r1..=r21`) and cold
//! setup/teardown or unused variables live in the spill frame.
//!
//! - Each block's loop nesting depth `d` is computed from `begin` using the
//!   structured region rules (`recant_mir::regions`): entering a `Region::Loop`
//!   head via its entry label (`labels[0]`) increments `d`, and exiting a
//!   `Region::Loop` tail via its exit label (`labels[0]`) decrements `d`.
//! - A block at loop depth `d` contributes weight
//!   `LOOP_BASE^min(d, MAX_DEPTH)` (saturating arithmetic, clamped to
//!   `MAX_WEIGHT`).
//! - Reachable call targets (`Target::Main` and reachable `call`/`uncall`
//!   callees) propagate call-site weights inter-procedurally from `main`;
//!   cycles (recursion) receive an extra `LOOP_BASE` multiplier.
//! - Each statement charges `w` once per distinct variable it touches
//!   (matching `crate::spill::assign`, which moves a spilled variable into and
//!   out of the pool once per statement); each `Link::Fork` condition charges
//!   `2 * w` (computed at the branch and uncomputed at the landing).
//! - Variables targeted by `park`/`wake` (`FlagOp::Park` | `FlagOp::Wake`)
//!   are prioritized ahead of non-parked variables, because PISA-T park flags
//!   only exist on registers.
//! - Ties break deterministically by variable index ascending.

use crate::{Target, callees};
use recant_mir::ir::{Expr, FlagOp, Instr, Label, Link, Module, Proc, Region, Value};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashMap;

/// Exponential weight per loop nesting level.
const LOOP_BASE: u64 = 16;
/// Maximum loop depth exponent (`16^12 = 2^48`, leaving headroom in `u64`).
const MAX_DEPTH: u32 = 12;
/// Maximum per-procedure / per-block weight multiplier.
const MAX_WEIGHT: u64 = 1u64 << 48;

fn depth_weight(depth: u32) -> u64 {
    LOOP_BASE.saturating_pow(depth.min(MAX_DEPTH))
}

/// Loop nesting depth of every block in `p`, walked from its `begin` block.
fn block_depths(p: &Proc) -> Vec<u32> {
    let n = p.blocks.len();
    if n == 0 {
        return Vec::new();
    }
    let mut heads: HashMap<Label, usize> = HashMap::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        for &l in blk.head.labels() {
            heads.insert(l, b);
        }
    }
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .unwrap_or(0);
    let mut depths: Vec<Option<u32>> = vec![None; n];
    let mut work: Vec<(usize, Option<Label>, u32)> = vec![(begin, None, 0)];
    while let Some((b, via, arrival)) = work.pop() {
        let blk = &p.blocks[b];
        let inner = match (&blk.head, via) {
            (Link::Fork(f), Some(l)) if f.region == Region::Loop && l == f.labels[0] => {
                arrival.saturating_add(1)
            }
            _ => arrival,
        };
        if depths[b].is_some() {
            continue;
        }
        depths[b] = Some(inner);
        let mut push = |l: Label, d: u32| {
            if let Some(&next) = heads.get(&l) {
                work.push((next, Some(l), d));
            }
        };
        match &blk.tail {
            Link::Ends(_) => {}
            Link::Jump(l, _) => push(*l, inner),
            Link::Fork(f) => match f.region {
                Region::If => {
                    push(f.labels[0], inner);
                    push(f.labels[1], inner);
                }
                Region::Loop => {
                    push(f.labels[0], inner.saturating_sub(1));
                    push(f.labels[1], inner);
                }
            },
        }
    }
    depths.into_iter().map(|d| d.unwrap_or(0)).collect()
}

/// Reachable targets from `Target::Main`, each with its code and block loop
/// depths.
fn reachable<'a>(m: &'a Module) -> Vec<(Target, Cow<'a, Proc>, Vec<u32>)> {
    let mut found = vec![Target::Main];
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        let Some(code) = t.code(m) else {
            continue;
        };
        for c in callees(&code) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
        let depths = block_depths(&code);
        out.push((t, code, depths));
    }
    out
}

/// Propagate inter-procedural call-site weights from `Target::Main` (index 0).
fn proc_weights(procs: &[(Target, Cow<'_, Proc>, Vec<u32>)]) -> Vec<u64> {
    let n = procs.len();
    if n == 0 {
        return Vec::new();
    }
    let index: HashMap<Target, usize> = procs
        .iter()
        .enumerate()
        .map(|(i, (t, _, _))| (*t, i))
        .collect();
    // weighted call edges: (caller_idx, callee_idx, edge_weight)
    let mut edges: Vec<Vec<(usize, u64)>> = vec![Vec::new(); n];
    for (u, (_, code, depths)) in procs.iter().enumerate() {
        let mut by_callee: HashMap<usize, u64> = HashMap::new();
        for (b, blk) in code.blocks.iter().enumerate() {
            let bw = depth_weight(depths[b]);
            for instr in &blk.body {
                if let Instr::Call { dir, proc, .. } = instr
                    && let Some(&v) = index.get(&Target::Proc(*proc, *dir))
                {
                    let entry = by_callee.entry(v).or_insert(0);
                    *entry = entry.saturating_add(bw).min(MAX_WEIGHT);
                }
            }
        }
        edges[u] = by_callee.into_iter().collect();
    }
    let step = |cur: &[u64]| -> Vec<u64> {
        let mut next = vec![0u64; n];
        next[0] = 1;
        for (u, &wu) in cur.iter().enumerate() {
            if wu == 0 {
                continue;
            }
            for &(v, ew) in &edges[u] {
                let add = wu.saturating_mul(ew).min(MAX_WEIGHT);
                next[v] = next[v].saturating_add(add).min(MAX_WEIGHT);
            }
        }
        next
    };
    let mut cur = vec![0u64; n];
    cur[0] = 1;
    let mut converged = false;
    for _ in 0..n {
        let next = step(&cur);
        if next == cur {
            converged = true;
            break;
        }
        cur = next;
    }
    if !converged {
        let next = step(&cur);
        for (c, nx) in cur.iter_mut().zip(&next) {
            if *nx > *c {
                *c = nx.saturating_mul(LOOP_BASE).min(MAX_WEIGHT);
            } else {
                *c = *nx;
            }
        }
    }
    cur
}

fn push_unique(touched: &mut Vec<usize>, idx: usize) {
    if !touched.contains(&idx) {
        touched.push(idx);
    }
}

fn charge_expr(e: &Expr, val_to_var: &HashMap<Value, usize>, touched: &mut Vec<usize>) {
    e.each_value(&mut |v| {
        if let Some(&idx) = val_to_var.get(&v) {
            push_unique(touched, idx);
        }
    });
}

fn map_values(vals: &[Value]) -> HashMap<Value, usize> {
    vals.iter().enumerate().map(|(i, &v)| (v, i)).collect()
}

/// Loop-depth-weighted access score and `park`/`wake` residency flag for every
/// store variable `0..m.vars.len()`.
pub(super) fn score_module(m: &Module) -> (Vec<u64>, Vec<bool>) {
    let nvars = m.vars.len();
    let mut scores = vec![0u64; nvars];
    let mut parked = vec![false; nvars];
    let procs = reachable(m);
    let pweights = proc_weights(&procs);
    let mut touched = Vec::with_capacity(16);

    for ((_, code, depths), pw) in procs.iter().zip(pweights) {
        if pw == 0 {
            continue;
        }
        for (b, blk) in code.blocks.iter().enumerate() {
            let has_work = !blk.body.is_empty()
                || matches!(blk.head, Link::Fork(_))
                || matches!(blk.tail, Link::Fork(_));
            if !has_work {
                continue;
            }
            let w = pw.saturating_mul(depth_weight(depths[b])).min(MAX_WEIGHT);
            let mut val_to_var = map_values(blk.head.values());

            if let Link::Fork(f) = &blk.head {
                let cond_w = w.saturating_mul(2);
                touched.clear();
                charge_expr(&f.cond, &val_to_var, &mut touched);
                for &i in &touched {
                    scores[i] = scores[i].saturating_add(cond_w);
                }
            }

            for (j, instr) in blk.body.iter().enumerate() {
                touched.clear();
                match instr {
                    Instr::Update { dst, src, e, .. } => {
                        if let Some(&d) = val_to_var.get(src) {
                            push_unique(&mut touched, d);
                            charge_expr(e, &val_to_var, &mut touched);
                            val_to_var.insert(*dst, d);
                        }
                    }
                    Instr::Swap { dst, src } => {
                        let a = val_to_var.get(&src.0).copied();
                        let b = val_to_var.get(&src.1).copied();
                        if let Some(a) = a {
                            push_unique(&mut touched, a);
                            val_to_var.insert(dst.0, a);
                        }
                        if let Some(b) = b {
                            push_unique(&mut touched, b);
                            val_to_var.insert(dst.1, b);
                        }
                    }
                    Instr::Mem { dst, src, addr, .. } => {
                        if let Some(&d) = val_to_var.get(src) {
                            push_unique(&mut touched, d);
                            charge_expr(addr, &val_to_var, &mut touched);
                            val_to_var.insert(*dst, d);
                        }
                    }
                    Instr::Flag { op, dst, src } => {
                        if let Some(&d) = val_to_var.get(src) {
                            push_unique(&mut touched, d);
                            if matches!(op, FlagOp::Park { .. } | FlagOp::Wake { .. }) {
                                parked[d] = true;
                            }
                            val_to_var.insert(*dst, d);
                        }
                    }
                    Instr::Call { results, .. } => {
                        let more = j + 1 < blk.body.len();
                        if more {
                            val_to_var = map_values(results);
                        }
                    }
                }
                for &i in &touched {
                    scores[i] = scores[i].saturating_add(w);
                }
            }

            if let Link::Fork(f) = &blk.tail {
                let tail_map = map_values(&f.values);
                let cond_w = w.saturating_mul(2);
                touched.clear();
                charge_expr(&f.cond, &tail_map, &mut touched);
                for &i in &touched {
                    scores[i] = scores[i].saturating_add(cond_w);
                }
            }
        }
    }

    (scores, parked)
}

/// Loop-depth-weighted access score for every variable `0..m.vars.len()`.
pub fn weights(m: &Module) -> Vec<u64> {
    score_module(m).0
}

/// Choose up to `cap` resident variable indices for `m`, returned sorted
/// ascending. When `m.vars.len() <= cap`, returns the exact identity `0..n`.
pub(super) fn choose_resident(m: &Module, cap: usize) -> Vec<usize> {
    let n = m.vars.len();
    if n <= cap {
        return (0..n).collect();
    }
    let (scores, parked) = score_module(m);
    let mut ranked: Vec<usize> = (0..n).collect();
    ranked.sort_by_key(|&i| (Reverse(parked[i]), Reverse(scores[i]), i));
    ranked.truncate(cap);
    ranked.sort_unstable();
    ranked
}
