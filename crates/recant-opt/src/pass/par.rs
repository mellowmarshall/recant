//! Deterministic parallel linear-region discovery and zero-waste prefix
//! candidate costing for [`crate::pass`].

use super::{Candidate, Place};
use crate::cost::Costed;
use crate::pipeline_flags::FlagGuard;
use crate::region::{self, Region};
use crate::target_score::Strategy;
use crate::updates_memo::resolve_workers;
use recant_mir::ir::{Expr, Instr, Module, UpdateOp, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

const PAR_REGION_BLOCK_THRESHOLD: usize = 128;
const PAR_COST_BLOCK_THRESHOLD: usize = 128;
const PAR_COST_CAND_THRESHOLD: usize = 8;
pub(super) const MAX_COST_BATCH: usize = 64;

pub(super) type ScoredCand = (usize, Costed, bool);

/// Discover all eligible linear regions across every procedure in `m`,
/// returning them in exact `Place::all(m)` order.
pub(super) fn find_all_regions(
    m: &Module,
    zero: &[u32],
    strategy: Strategy,
) -> Vec<(Place, Vec<Region>)> {
    let places = Place::all(m);
    let total_blocks: usize = places.iter().map(|p| p.of(m).blocks.len()).sum();
    let workers = match strategy.workers {
        Some(n) => resolve_workers(places.len(), 2, Some(n)),
        None if total_blocks >= PAR_REGION_BLOCK_THRESHOLD => {
            resolve_workers(places.len(), 2, None)
        }
        None => 1,
    };
    let find_one = |place: Place| {
        let z = if place == Place::Main { zero } else { &[] };
        region::find_under_eligible(place.of(m), m.vars.len(), z, |b| strategy.skips(b))
    };
    if workers <= 1 {
        return places.into_iter().map(|p| (p, find_one(p))).collect();
    }
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_unstable_by_key(|&i| std::cmp::Reverse(places[i].of(m).blocks.len()));
    let next = AtomicUsize::new(0);
    let run_worker = || {
        let mut local = Vec::new();
        loop {
            let pos = next.fetch_add(1, Ordering::Relaxed);
            let Some(&idx) = order.get(pos) else {
                break;
            };
            local.push((idx, find_one(places[idx])));
        }
        local
    };
    let chunks: Vec<Vec<(usize, Vec<Region>)>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            handles.push(s.spawn(recant_meter::carry(run_worker)));
        }
        let first = run_worker();
        let mut collected = Vec::with_capacity(workers);
        collected.push(first);
        for h in handles {
            collected.push(h.join().expect("region discovery worker panicked"));
        }
        collected
    });
    let mut slots: Vec<Option<Vec<Region>>> = vec![None; places.len()];
    for chunk in chunks {
        for (idx, regions) in chunk {
            slots[idx] = Some(regions);
        }
    }
    places
        .into_iter()
        .zip(slots)
        .map(|(p, r)| (p, r.expect("every place discovered")))
        .collect()
}

fn word_ops(code: &[Instr]) -> usize {
    code.iter()
        .filter(|i| matches!(i, Instr::Update { .. } | Instr::Swap { .. }))
        .count()
}

fn expr_alpha_eq(a: &Expr, b: &Expr, map: &HashMap<Value, Value>) -> bool {
    match (a, b) {
        (Expr::Lit(x), Expr::Lit(y)) => x == y,
        (Expr::Val(x), Expr::Val(y)) => map.get(x) == Some(y),
        (Expr::Bin(op1, a1, a2), Expr::Bin(op2, b1, b2)) => {
            op1 == op2 && expr_alpha_eq(a1, b1, map) && expr_alpha_eq(a2, b2, map)
        }
        (Expr::Not(a1), Expr::Not(b1)) => expr_alpha_eq(a1, b1, map),
        (Expr::Shift(op1, a1, k1), Expr::Shift(op2, b1, k2)) => {
            op1 == op2 && k1 == k2 && expr_alpha_eq(a1, b1, map)
        }
        (Expr::Wide(l1, a1), Expr::Wide(l2, b1)) => {
            l1 == l2
                && a1
                    .iter()
                    .zip(b1.iter())
                    .all(|(x, y)| expr_alpha_eq(x, y, map))
        }
        _ => false,
    }
}

fn is_alpha_equiv(
    inputs: &[Value],
    outputs: &[Value],
    old: &[Instr],
    code: &[Instr],
    ends: &[Value],
) -> bool {
    if old.len() != code.len() || outputs.len() != ends.len() {
        return false;
    }
    let mut map: HashMap<Value, Value> = HashMap::with_capacity(inputs.len() + old.len() * 2);
    for &v in inputs {
        if map.insert(v, v).is_some() {
            return false;
        }
    }
    for (o, n) in old.iter().zip(code.iter()) {
        match (o, n) {
            (
                Instr::Update {
                    op: op1,
                    dst: d1,
                    src: s1,
                    e: e1,
                },
                Instr::Update {
                    op: op2,
                    dst: d2,
                    src: s2,
                    e: e2,
                },
            ) => {
                let exact = op1 == op2 && expr_alpha_eq(e1, e2, &map);
                let rot_flip = matches!(
                    (op1, op2, e1, e2),
                    (UpdateOp::Rotr, UpdateOp::Rotl, Expr::Lit(k1), Expr::Lit(k2))
                        if *k1 > 0 && *k1 < 32 && *k2 == 32 - *k1
                );
                if map.get(s1) != Some(s2) || !(exact || rot_flip) {
                    return false;
                }
                map.insert(*d1, *d2);
            }
            (
                Instr::Swap {
                    dst: (da1, db1),
                    src: (sa1, sb1),
                },
                Instr::Swap {
                    dst: (da2, db2),
                    src: (sa2, sb2),
                },
            ) => {
                if map.get(sa1) == Some(sa2) && map.get(sb1) == Some(sb2) {
                    map.insert(*da1, *da2);
                    map.insert(*db1, *db2);
                } else if map.get(sa1) == Some(sb2) && map.get(sb1) == Some(sa2) {
                    map.insert(*da1, *db2);
                    map.insert(*db1, *da2);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
    }
    outputs
        .iter()
        .zip(ends.iter())
        .all(|(o, e)| map.get(o) == Some(e))
}

/// True when every candidate for `r` is statically known not to improve on
/// `old` (strictly more R-MIR word operations or alpha-equivalent code),
/// allowing zero-waste prefix batching against the current immutable base.
pub(super) fn region_cannot_improve(old: &[Instr], r: &Region, cands: &[Candidate]) -> bool {
    let old_ops = word_ops(old);
    cands.iter().all(|c| {
        word_ops(&c.code) > old_ops || is_alpha_equiv(&r.inputs, &r.outputs, old, &c.code, &c.ends)
    })
}

pub(super) struct PreparedRegion {
    pub(super) region: Region,
    pub(super) cands: Vec<Candidate>,
    pub(super) aligned: bool,
}

fn score_one(
    base: &Costed,
    guard: Option<&FlagGuard>,
    place: Place,
    cand_idx: usize,
    cand: &Candidate,
    strategy: Strategy,
) -> Option<ScoredCand> {
    let (k, chk) = base.changed_checked(&cand.module, place)?;
    let guard_ok = if strategy.weights.is_some() || k.cost.improves(&base.cost) {
        guard.is_none_or(|g| g.allows(&chk, place))
    } else {
        true
    };
    Some((cand_idx, k, guard_ok))
}

/// Evaluate `Costed::changed_checked` (and `FlagGuard::allows` when cost
/// improves) for every candidate in `batch` against the shared immutable
/// `base`, returning each region's scored candidates in ascending candidate
/// index order.
pub(super) fn score_batch(
    batch: &[PreparedRegion],
    base: &Costed,
    guard: Option<&FlagGuard>,
    place: Place,
    total_module_blocks: usize,
    strategy: Strategy,
) -> Vec<Vec<ScoredCand>> {
    let tasks: Vec<(usize, usize)> = batch
        .iter()
        .enumerate()
        .flat_map(|(bi, item)| (0..item.cands.len()).map(move |ci| (bi, ci)))
        .collect();
    if tasks.is_empty() {
        return vec![Vec::new(); batch.len()];
    }
    let worth_parallel = (tasks.len() >= 2 && total_module_blocks >= PAR_COST_BLOCK_THRESHOLD)
        || tasks.len() >= PAR_COST_CAND_THRESHOLD;
    let workers = match strategy.workers {
        Some(n) => resolve_workers(tasks.len(), 2, Some(n)),
        None if worth_parallel => resolve_workers(tasks.len(), 2, None),
        None => 1,
    };
    if workers <= 1 {
        return batch
            .iter()
            .map(|item| {
                item.cands
                    .iter()
                    .enumerate()
                    .filter_map(|(ci, c)| score_one(base, guard, place, ci, c, strategy))
                    .collect()
            })
            .collect();
    }
    let next = AtomicUsize::new(0);
    let run_worker = || {
        let mut local = Vec::new();
        loop {
            let idx = next.fetch_add(1, Ordering::Relaxed);
            let Some(&(bi, ci)) = tasks.get(idx) else {
                break;
            };
            if let Some(scored) = score_one(base, guard, place, ci, &batch[bi].cands[ci], strategy)
            {
                local.push((bi, scored));
            }
        }
        local
    };
    let chunks: Vec<Vec<(usize, ScoredCand)>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(workers.saturating_sub(1));
        for _ in 1..workers {
            handles.push(s.spawn(recant_meter::carry(run_worker)));
        }
        let first = run_worker();
        let mut collected = Vec::with_capacity(workers);
        collected.push(first);
        for h in handles {
            collected.push(h.join().expect("region costing worker panicked"));
        }
        collected
    });
    let mut out: Vec<Vec<ScoredCand>> = batch
        .iter()
        .map(|item| Vec::with_capacity(item.cands.len()))
        .collect();
    for chunk in chunks {
        for (bi, scored) in chunk {
            out[bi].push(scored);
        }
    }
    for row in &mut out {
        row.sort_unstable_by_key(|(ci, _, _)| *ci);
    }
    out
}
