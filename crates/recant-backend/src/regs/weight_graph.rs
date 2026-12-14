//! Loop weights and inter-procedural call-site weight propagation for
//! spilled register allocation ([`super::weight`]).

use crate::{Target, callees};
use recant_mir::ids::IdMap;
use recant_mir::ir::{BinOp, Block, Dir, Expr, Fork, Instr, Label, Link, Module, Proc, Region};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

/// The weight of a loop whose trips are not counted ([`trips`]).
const LOOP_BASE: u64 = 16;
/// Maximum per-procedure / per-block weight multiplier.
pub(super) const MAX_WEIGHT: u64 = 1u64 << 48;

pub(super) fn effective_weight(pw: u64, loops: u64) -> u64 {
    if pw == 0 {
        0
    } else {
        pw.saturating_mul(loops).min(MAX_WEIGHT)
    }
}

/// The variable (its position in the fork's values) and the literal `n`
/// of a counter test `v == n` (or `n == v`).
fn counted(f: &Fork) -> Option<(usize, u32)> {
    let Expr::Bin(BinOp::Eq, a, b) = &f.cond else {
        return None;
    };
    let (v, n) = match (a.as_ref(), b.as_ref()) {
        (Expr::Val(v), Expr::Lit(n)) | (Expr::Lit(n), Expr::Val(v)) => (*v, *n),
        _ => return None,
    };
    Some((f.values.iter().position(|&x| x == v)?, n))
}

/// The weight of a loop with the entry assertion `entry` and the exit
/// condition `exit` (#2048): a counted loop, `from v == a` to `until v ==
/// b` with the same `v` (the `.rc` lowering of `for` with literal bounds),
/// runs `|a - b| + 1` trips, the same in both directions; another loop
/// weighs [`LOOP_BASE`].
fn trips(entry: Option<&Fork>, exit: &Fork) -> u64 {
    match (entry.and_then(counted), counted(exit)) {
        (Some((v, a)), Some((u, b))) if v == u && a != b => u64::from(a.abs_diff(b)) + 1,
        _ => LOOP_BASE,
    }
}

/// Whether `cond` is a nonzero literal: as a loop's exit condition it
/// always leaves the loop, and as its top's entry assertion it makes every
/// return to the top assert falsely. Either way the body runs once.
pub(crate) fn single_trip(cond: &Expr) -> bool {
    matches!(cond, Expr::Lit(v) if *v != 0)
}

/// The loop weight of every block in `p`, walked from its `begin` block:
/// the product of the [`trips`] of the loops around it (each named by its
/// back label), less the loops whose exit is [`single_trip`].
pub(super) fn block_loops(p: &Proc) -> Vec<u64> {
    let n = p.blocks.len();
    if n == 0 {
        return Vec::new();
    }
    let mut heads: IdMap<Label, usize> = IdMap::default();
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
    let entry = |back: Label| {
        heads.get(&back).and_then(|&t| match &p.blocks[t].head {
            Link::Fork(g) if g.labels[1] == back => Some(g),
            _ => None,
        })
    };
    let mut loops: Vec<Option<Vec<Label>>> = vec![None; n];
    let mut weight: HashMap<Label, u64> = HashMap::new();
    let mut work: Vec<(usize, Option<Label>, Vec<Label>)> = vec![(begin, None, Vec::new())];
    while let Some((b, via, mut inner)) = work.pop() {
        if loops[b].is_some() {
            continue;
        }
        let blk = &p.blocks[b];
        if let (Link::Fork(f), Some(l)) = (&blk.head, via)
            && f.region == Region::Loop
            && l == f.labels[0]
        {
            inner.push(f.labels[1]);
        }
        let mut push = |l: Label, around: Vec<Label>| {
            if let Some(&next) = heads.get(&l) {
                work.push((next, Some(l), around));
            }
        };
        match &blk.tail {
            Link::Ends(_) => {}
            Link::Jump(l, _) => push(*l, inner.clone()),
            Link::Fork(f) => match f.region {
                Region::If => {
                    push(f.labels[0], inner.clone());
                    push(f.labels[1], inner.clone());
                }
                Region::Loop => {
                    if let Some(&back) = inner.last() {
                        let top = entry(back);
                        let once =
                            single_trip(&f.cond) || top.is_some_and(|g| single_trip(&g.cond));
                        weight.insert(back, if once { 1 } else { trips(top, f) });
                    }
                    let mut outer = inner.clone();
                    outer.pop();
                    push(f.labels[0], outer);
                    push(f.labels[1], inner.clone());
                }
            },
        }
        loops[b] = Some(inner);
    }
    loops
        .into_iter()
        .map(|around| {
            let around = around.unwrap_or_default();
            around.iter().fold(1u64, |w, l| {
                let f = weight.get(l).copied().unwrap_or(LOOP_BASE);
                w.saturating_mul(f).min(MAX_WEIGHT)
            })
        })
        .collect()
}

/// Reachable targets from `Target::Main`, each with its code and the loop
/// weight of each block ([`block_loops`]).
pub(super) fn reachable<'a>(m: &'a Module) -> Vec<(Target, Cow<'a, Proc>, Vec<u64>)> {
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
        let loop_weights = block_loops(&code);
        out.push((t, code, loop_weights));
    }
    out
}

fn target_sort_key(t: Target) -> (u8, usize, u8) {
    match t {
        Target::Main => (0, 0, 0),
        Target::Proc(i, Dir::Forward) => (1, i, 0),
        Target::Proc(i, Dir::Backward) => (1, i, 1),
    }
}

pub(super) fn call_edges(code: &Proc, loop_weights: &[u64]) -> Vec<(Target, u64)> {
    let mut by_callee: HashMap<Target, u64> = HashMap::new();
    for (b, blk) in code.blocks.iter().enumerate() {
        let bw = loop_weights[b];
        for instr in &blk.body {
            if let Instr::Call { dir, proc, .. } = instr {
                let entry = by_callee.entry(Target::Proc(*proc, *dir)).or_insert(0);
                *entry = entry.saturating_add(bw).min(MAX_WEIGHT);
            }
        }
    }
    let mut edges: Vec<(Target, u64)> = by_callee.into_iter().collect();
    edges.sort_unstable_by_key(|&(t, _)| target_sort_key(t));
    edges
}

pub(super) fn proc_weights_from_edges(
    targets: &[Target],
    raw_edges: &[Vec<(Target, u64)>],
) -> Vec<u64> {
    let n = targets.len();
    if n == 0 {
        return Vec::new();
    }
    let index: HashMap<Target, usize> = targets.iter().enumerate().map(|(i, &t)| (t, i)).collect();
    let edges: Vec<Vec<(usize, u64)>> = raw_edges
        .iter()
        .map(|es| {
            es.iter()
                .filter_map(|&(t, w)| index.get(&t).map(|&v| (v, w)))
                .collect()
        })
        .collect();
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
            *c = if *nx > *c {
                nx.saturating_mul(LOOP_BASE).min(MAX_WEIGHT)
            } else {
                *nx
            };
        }
    }
    cur
}

/// Propagate inter-procedural call-site weights from `Target::Main` (index 0).
pub(super) fn proc_weights(procs: &[(Target, Cow<'_, Proc>, Vec<u64>)]) -> Vec<u64> {
    let targets: Vec<Target> = procs.iter().map(|(t, _, _)| *t).collect();
    let edges: Vec<Vec<(Target, u64)>> = procs
        .iter()
        .map(|(_, code, loop_weights)| call_edges(code, loop_weights))
        .collect();
    proc_weights_from_edges(&targets, &edges)
}

/// A reachable target: its blocks, the loop weight of each block, its
/// weighted call edges and its call weight.
pub(super) type RawTargetModel = (Target, Vec<Arc<Block>>, Vec<u64>, Vec<(Target, u64)>, u64);

/// Reachable targets of `m` with their blocks, block loop weights, outgoing weighted
/// call edges, and inter-procedural call weight.
pub(super) fn target_models_raw(m: &Module) -> Vec<RawTargetModel> {
    let procs = reachable(m);
    let targets: Vec<Target> = procs.iter().map(|(t, _, _)| *t).collect();
    let edges: Vec<Vec<(Target, u64)>> = procs
        .iter()
        .map(|(_, code, loop_weights)| call_edges(code, loop_weights))
        .collect();
    let pweights = proc_weights_from_edges(&targets, &edges);
    procs
        .into_iter()
        .zip(edges)
        .zip(pweights)
        .map(|(((t, code, loop_weights), e), pw)| (t, code.blocks.clone(), loop_weights, e, pw))
        .collect()
}
