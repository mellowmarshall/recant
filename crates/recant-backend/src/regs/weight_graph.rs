//! Loop weights and inter-procedural call-site weight propagation for
//! spilled register allocation ([`super::weight`]).

use crate::zeros::{step_slots, written};
use crate::{Target, callees};
use recant_mir::ids::IdMap;
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, Fork, Instr, Label, Link, Module, Proc, Region, UpdateOp,
};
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
    Some((f.values.position(v)?, n))
}

/// The counter and trips of a loop with the entry assertion `entry` and
/// the exit condition `exit` (#2048): `from v == a` to `until v == b` with
/// the same `v` (the `.rc` lowering of `for` with literal bounds) runs
/// `|a - b| + 1` trips, the same in both directions, when [`steps_by_one`].
fn trips(entry: Option<&Fork>, exit: &Fork) -> Option<(usize, u64)> {
    match (entry.and_then(counted), counted(exit)) {
        (Some((v, a)), Some((u, b))) if v == u && a != b => Some((v, u64::from(a.abs_diff(b)) + 1)),
        _ => None,
    }
}

/// Whether the only write to position `x` in a loop's blocks (`(block,
/// own)`, both its parts, `own` when no inner loop holds the block) is one
/// `x += 1` or `x -= 1` in its own blocks; a call writes what its callee
/// writes (`writes`, `recant_mir::cost::writes`).
fn steps_by_one(
    p: &Proc,
    blocks: impl Iterator<Item = (usize, bool)>,
    x: usize,
    writes: &[Vec<bool>],
) -> bool {
    let mut steps = 0;
    for (b, own) in blocks {
        let mut slots = p.blocks[b].head.values().to_vec();
        for i in &p.blocks[b].body {
            match written(i, &slots) {
                None if matches!(i, Instr::Call { proc, .. } if !writes[*proc][x]) => {}
                Some(w) if !w.contains(&x) => {}
                Some(_)
                    if own
                        && matches!(
                            i,
                            Instr::Update {
                                op: UpdateOp::Add | UpdateOp::Sub,
                                e: Expr::Lit(1),
                                ..
                            }
                        ) =>
                {
                    steps += 1
                }
                _ => return false,
            }
            step_slots(i, &mut slots);
        }
    }
    steps == 1
}

/// Whether `cond` is a nonzero literal: as a loop's exit condition it
/// always leaves the loop, and as its top's entry assertion it makes every
/// return to the top assert falsely. Either way the body runs once.
pub(crate) fn single_trip(cond: &Expr) -> bool {
    matches!(cond, Expr::Lit(v) if *v != 0)
}

/// The loops of a procedure ([`Scan::of`]): the loops around each block
/// (each named by its back label, innermost last), the fixed weights of
/// the loops that run once, and the counter and trips of each counted loop
/// ([`trips`]).
pub(super) struct Scan {
    loops: Vec<Vec<Label>>,
    weight: HashMap<Label, u64>,
    counters: HashMap<Label, (usize, u64)>,
}

impl Scan {
    /// The loops of `p`, walked from its `begin` block.
    pub(super) fn of(p: &Proc) -> Scan {
        let n = p.blocks.len();
        if n == 0 {
            let (loops, weight, counters) = Default::default();
            return Scan {
                loops,
                weight,
                counters,
            };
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
        let mut counters: HashMap<Label, (usize, u64)> = HashMap::new();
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
                            match trips(top, f) {
                                _ if once => _ = weight.insert(back, 1),
                                Some(c) => _ = counters.insert(back, c),
                                None => {}
                            }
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
        let loops = loops.into_iter().map(Option::unwrap_or_default).collect();
        Scan {
            loops,
            weight,
            counters,
        }
    }

    /// The blocks inside the loop `back`, each with whether no inner loop
    /// holds it.
    fn inside(&self, back: Label) -> impl Iterator<Item = (usize, bool)> + '_ {
        let around = self.loops.iter().enumerate();
        around
            .filter(move |(_, l)| l.contains(&back))
            .map(move |(b, l)| (b, l.last() == Some(&back)))
    }
}

/// The loop weight of every block in `p`: the product of the [`trips`] of
/// the loops around it ([`LOOP_BASE`] when not counted), less the loops
/// whose exit is [`single_trip`].
pub(super) fn block_loops(p: &Proc, writes: &[Vec<bool>]) -> Vec<u64> {
    block_loops_from(p, &Scan::of(p), writes)
}

pub(super) fn block_loops_from(p: &Proc, scan: &Scan, writes: &[Vec<bool>]) -> Vec<u64> {
    let mut counted_weights: HashMap<Label, u64> = HashMap::new();
    for (&back, &(x, t)) in &scan.counters {
        if steps_by_one(p, scan.inside(back), x, writes) {
            counted_weights.insert(back, t);
        }
    }
    scan.loops
        .iter()
        .map(|around| {
            around.iter().fold(1u64, |w, l| {
                let f = counted_weights
                    .get(l)
                    .or_else(|| scan.weight.get(l))
                    .copied()
                    .unwrap_or(LOOP_BASE);
                w.saturating_mul(f).min(MAX_WEIGHT)
            })
        })
        .collect()
}

/// The `(callee, counter)` pairs of the calls inside the counted loops of
/// `p`: [`block_loops`] reads these bits of the write sets (an inverse has
/// its procedure's pairs).
pub(super) fn loop_deps(p: &Proc) -> Vec<(usize, usize)> {
    loop_deps_from(p, &Scan::of(p))
}

pub(super) fn loop_deps_from(p: &Proc, scan: &Scan) -> Vec<(usize, usize)> {
    let mut deps = Vec::new();
    for (&back, &(x, _)) in &scan.counters {
        for (b, _) in scan.inside(back) {
            for i in &p.blocks[b].body {
                if let Instr::Call { proc, .. } = i {
                    deps.push((*proc, x));
                }
            }
        }
    }
    deps.sort_unstable();
    deps.dedup();
    deps
}

/// The write sets of `m`'s procedures (`recant_mir::cost::writes`) when
/// a loop weight reads them ([`loop_deps`]); [`block_loops`] reads none
/// otherwise.
pub(super) fn module_writes(m: &Module) -> Option<Vec<Vec<bool>>> {
    let any = m
        .procs
        .iter()
        .chain([&m.main])
        .any(|p| !loop_deps(p).is_empty());
    any.then(|| recant_mir::cost::writes(m))
}

/// The procedures `p` calls, sorted.
pub(super) fn callees_of(p: &Proc) -> Vec<usize> {
    let mut out: Vec<usize> = (p.blocks.iter().flat_map(|b| &b.body))
        .filter_map(|i| match i {
            Instr::Call { proc, .. } => Some(*proc),
            _ => None,
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Reachable targets from `Target::Main`, each with its code and the loop
/// weight of each block ([`block_loops`], with `writes` the procedures'
/// write sets).
pub(super) fn reachable<'a>(
    m: &'a Module,
    writes: &[Vec<bool>],
) -> Vec<(Target, Cow<'a, Proc>, Vec<u64>)> {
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
        let loop_weights = block_loops(&code, writes);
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
pub(super) fn target_models_raw(m: &Module, writes: &[Vec<bool>]) -> Vec<RawTargetModel> {
    let procs = reachable(m, writes);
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
