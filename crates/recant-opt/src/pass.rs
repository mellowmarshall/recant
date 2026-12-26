//! The pass: every linear region of every procedure, its candidate
//! rewrites (by slots, PMH when it is word-aligned, and the step form when
//! an entry contract leaves a clean slot), and the one kept
//! when the module's cost drops (`crate::cost::Cost::improves`).

mod memo;
mod par;

use crate::cost::{self, Cost};
use crate::emit;
use crate::pipeline_flags::{self, FlagGuard};
use crate::region::{self, Region};
use crate::serial;
use crate::synth::{self, Step};
use crate::target_score::{Rank, Strategy, pisa_rank};
use memo::{AgreesMemo, SynthMemo};
use par::{MAX_COST_BATCH, PreparedRegion};
use recant_mir::ir::{Instr, Module, Proc, Value, Values};
use std::collections::HashMap;
use std::sync::Arc;

/// A procedure of a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Procedure `i` of the table.
    Proc(usize),
    /// `main`.
    Main,
}

impl Place {
    /// Every procedure of `m`: the table, then `main`.
    pub fn all(m: &Module) -> Vec<Place> {
        (0..m.procs.len())
            .map(Place::Proc)
            .chain([Place::Main])
            .collect()
    }

    /// The procedure's index in the table (`None` is `main`).
    pub fn index(self) -> Option<usize> {
        match self {
            Place::Proc(i) => Some(i),
            Place::Main => None,
        }
    }

    /// The procedure in `m`.
    pub fn of(self, m: &Module) -> &Proc {
        match self {
            Place::Proc(i) => &m.procs[i],
            Place::Main => &m.main,
        }
    }

    /// The procedure in `m`, to change.
    pub fn of_mut(self, m: &mut Module) -> &mut Proc {
        match self {
            Place::Proc(i) => &mut m.procs[i],
            Place::Main => &mut m.main,
        }
    }
}

/// How a candidate was synthesized (`crate::synth`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Each changed slot written once, in the best order.
    Slots,
    /// Patel–Markov–Hayes on the word matrix.
    Pmh,
    /// The step form under an entry contract: rotations and masked steps
    /// of one slot through a clean slot (`crate::serial`).
    Serial,
}

/// A candidate rewrite of one region: the module with it.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// How it was made.
    pub method: Method,
    /// The module with the region rewritten (shared with its cost,
    /// `crate::cost::Costed::changed`).
    pub module: Arc<Module>,
    /// The region's new instructions.
    pub code: Vec<Instr>,
    /// The value each slot ends with in them.
    pub ends: Vec<Value>,
}

/// What the pass did with one region.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewrite {
    /// The procedure's name.
    pub proc: String,
    /// The region.
    pub region: Region,
    /// Is its map word-aligned?
    pub aligned: bool,
    /// The module's cost before.
    pub before: Cost,
    /// The cheapest candidate's method and the module's cost with it.
    pub best: Option<(Method, Cost)>,
    /// Was it kept?
    pub accepted: bool,
}

/// The largest value of `p`, defined or read.
pub(crate) fn max_value(p: &Proc) -> u32 {
    fn ends(values: &Values) -> impl Iterator<Item = Value> + '_ {
        values
            .spans()
            .map(|(first, len)| Value(first.0 + (len - 1) as u32))
    }
    let mut top = 0;
    let mut see = |v: Value| top = top.max(v.0);
    for b in &p.blocks {
        ends(b.head.values()).for_each(&mut see);
        for i in &b.body {
            match i {
                Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                    see(*dst)
                }
                Instr::Swap { dst, .. } => {
                    see(dst.0);
                    see(dst.1);
                }
                Instr::Call { results, .. } => ends(results).for_each(&mut see),
            }
        }
    }
    top
}

pub(super) fn rewrite_from_max(
    m: &Module,
    place: Place,
    r: &Region,
    method: Method,
    steps: &[Step],
    max_val: u32,
) -> Option<Candidate> {
    let mut out = m.clone();
    let p = place.of_mut(&mut out);
    let mut next = max_val;
    let mut overflow = false;
    let mut fresh = || match next.checked_add(1) {
        Some(v) => {
            next = v;
            Value(v)
        }
        None => {
            overflow = true;
            Value(u32::MAX)
        }
    };
    let (code, ends) = emit::instrs(steps, &r.inputs, &mut fresh);
    if overflow {
        return None;
    }
    let map: HashMap<Value, Value> = r
        .outputs
        .iter()
        .zip(&ends)
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (*a, *b))
        .collect();
    let b = Arc::make_mut(&mut p.blocks[r.block]);
    let at = r.start + code.len();
    b.body.splice(r.start..r.end, code.iter().cloned());
    emit::rename_rest(b, at, &map);
    Some(Candidate {
        method,
        module: Arc::new(out),
        code,
        ends,
    })
}

/// The candidate of `method` that replaces region `r` of `place` in `m`
/// by `steps`: their instructions define fresh values, and the rest of
/// the block reads each slot's last value.
/// Not guarded against park flags: it makes what it is asked for, and
/// only the optimizers (`optimize`, `optimize_with`, `optimize_checked`)
/// refuse a module that parks.
pub fn rewrite(
    m: &Module,
    place: Place,
    r: &Region,
    method: Method,
    steps: &[Step],
) -> Option<Candidate> {
    rewrite_from_max(m, place, r, method, steps, max_value(place.of(m)))
}

/// The candidates for region `r` of `place` in `m`.
/// Not guarded against park flags: it makes what it is asked for, and
/// only the optimizers (`optimize`, `optimize_with`, `optimize_checked`)
/// refuse a module that parks.
pub fn candidates(m: &Module, place: Place, r: &Region) -> Vec<Candidate> {
    let n = r.slots.len();
    let est: synth::Estimate = &cost::estimate;
    let mut out = Vec::new();
    if let Some(steps) = synth::by_slots(&r.map, n, est)
        && let Some(c) = rewrite(m, place, r, Method::Slots, &steps)
    {
        out.push(c);
    }
    if let Some(steps) = (n <= 64).then(|| synth::pmh(&r.map, n)).flatten()
        && let Some(c) = rewrite(m, place, r, Method::Pmh, &steps)
    {
        out.push(c);
    }
    for steps in serial::steps(&r.map, &r.zero, est) {
        if let Some(c) = rewrite(m, place, r, Method::Serial, &steps) {
            out.push(c);
        }
    }
    out
}

/// Every region of `place` in `m`.
/// Not guarded against park flags: it makes what it is asked for, and
/// only the optimizers (`optimize`, `optimize_with`, `optimize_checked`)
/// refuse a module that parks.
pub fn regions(m: &Module, place: Place) -> Vec<Region> {
    regions_under(m, place, &[])
}

/// [`regions`] under `main`'s entry contract `zero`
/// (`crate::region::find_under`). The table's procedures have none: the
/// contract is about the start store, and a procedure starts with the
/// words its callers pass, not with that store.
pub fn regions_under(m: &Module, place: Place, zero: &[u32]) -> Vec<Region> {
    let z = if place == Place::Main { zero } else { &[] };
    region::find_under(place.of(m), m.vars.len(), z)
}

/// Optimize `m`: for every region, of the well-formed candidates that
/// agree with the region on sampled words (`crate::sample`), the cheapest
/// one that lowers the module's cost, if any, is kept. Gives the module and what was done
/// with each region. A module that is not well formed is given back as
/// it is.
pub fn optimize(m: &Module) -> (Module, Vec<Rewrite>) {
    optimize_with(m, &mut |_, _| {})
}

/// [`optimize`] with an explicit worker-thread cap (`1` runs strictly
/// serially; higher values parallelize region discovery, synthesis, and
/// prefix candidate costing while preserving identical output).
pub fn optimize_with_workers(m: &Module, workers: usize) -> (Module, Vec<Rewrite>) {
    run(
        m,
        &[],
        None,
        &mut |_, _| {},
        &mut |_, _| true,
        Strategy::legacy(Some(workers.max(1))),
    )
}

/// [`optimize`], keeping a candidate only when `accept` also takes it
/// (given the module it rewrites); the next cheapest that improves is
/// tried when it does not. `recant ... --opt` passes the `rewrite`
/// certificate here when the pinned Z3 is there.
pub fn optimize_checked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
) -> (Module, Vec<Rewrite>) {
    run(m, &[], None, &mut |_, _| {}, accept, Strategy::default())
}

/// [`optimize`] under `main`'s entry contract: bit `r` of variable `s` is
/// 0 when `main` starts wherever `zero[s]` has bit `r`
/// (`crate::region::find_under`). The rewrites are right on the starts
/// that meet the contract only: the `rewrite` certificate (every entry)
/// cannot prove them, and the caller must prove the program under the
/// same contract. Not used by `recant ... --opt`.
pub fn optimize_under(m: &Module, zero: &[u32]) -> (Module, Vec<Rewrite>) {
    optimize_under_checked(m, zero, &mut |_, _| true)
}

/// [`optimize_under`], keeping a candidate only when `accept` also takes
/// it, as [`optimize_checked`] (`zero` empty: that function).
pub fn optimize_under_checked(
    m: &Module,
    zero: &[u32],
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
) -> (Module, Vec<Rewrite>) {
    run(m, zero, None, &mut |_, _| {}, accept, Strategy::default())
}

/// [`optimize_under_checked`] for `crate::pipeline` (#26): a module with
/// a park flag is rewritten too, while the park-flag check finds no fault
/// in it (`crate::pipeline::parks_safe`), and each candidate kept has the
/// same park flags at every barrier (`crate::pipeline::flags_kept`).
pub(crate) fn optimize_parked(
    m: &Module,
    zero: &[u32],
    guard: Option<&FlagGuard>,
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
    strategy: Strategy,
) -> (Module, Vec<Rewrite>) {
    run(m, zero, guard, &mut |_, _| {}, accept, strategy)
}

/// [`optimize`], showing `seen` every candidate with the module it
/// rewrites (the certificates check each one, kept or not).
pub fn optimize_with(
    m: &Module,
    seen: &mut dyn FnMut(&Module, &Candidate),
) -> (Module, Vec<Rewrite>) {
    run(m, &[], None, seen, &mut |_, _| true, Strategy::default())
}

/// The acceptance rule on one region's candidates, each with its
/// module's cost (`cost`): those that improve on `before` first, each
/// kind cheapest by PISA-T instructions, then R-MIR operations (a stable
/// sort: ties keep the candidates' order). They are sampled in that
/// order (`agrees`, #340), and the first that agrees and improves and
/// `accept` takes is kept: the cheapest of those, with no sampling of a
/// costlier one; `accept` is asked only for those that agree and
/// improve, in that order. When none is, the first that agrees is given
/// (for the log) and the region stays; none after it improves when it
/// does not.
/// The candidate, and whether it is kept.
pub fn pick<T>(
    scored: Vec<T>,
    cost: impl Fn(&T) -> Cost,
    before: &Cost,
    agrees: &mut dyn FnMut(&T) -> bool,
    accept: &mut dyn FnMut(&T) -> bool,
) -> (Option<T>, bool) {
    pick_by(scored, |t| pisa_rank(*before, cost(t)), agrees, accept)
}

fn pick_by<T>(
    mut scored: Vec<T>,
    rank: impl Fn(&T) -> Rank,
    agrees: &mut dyn FnMut(&T) -> bool,
    accept: &mut dyn FnMut(&T) -> bool,
) -> (Option<T>, bool) {
    scored.sort_by_key(&rank);
    let mut best = None;
    for t in scored {
        if !agrees(&t) {
            continue;
        }
        let improves = !rank(&t).rejected;
        if improves && accept(&t) {
            return (Some(t), true);
        }
        best = best.or(Some(t));
        if !improves {
            break;
        }
    }
    (best, false)
}

/// The pass, with the hooks of [`optimize_with`] and [`optimize_checked`].
fn run(
    m: &Module,
    zero: &[u32],
    guard: Option<&FlagGuard>,
    seen: &mut dyn FnMut(&Module, &Candidate),
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
    strategy: Strategy,
) -> (Module, Vec<Rewrite>) {
    if pipeline_flags::tracks_charge(m) && guard.is_none() {
        return (m.clone(), Vec::new());
    }
    let mut log = Vec::new();
    let Some(mut base) = cost::costed_for(m, strategy.weights.is_none()) else {
        return (m.clone(), log);
    };
    let total_module_blocks: usize = Place::all(m).iter().map(|p| p.of(m).blocks.len()).sum();
    let regions_by_place = par::find_all_regions(m, zero, strategy);
    let mut synth_memo = SynthMemo::new(strategy);
    synth_memo.precompute_regions(&regions_by_place);
    let mut agrees_memo = AgreesMemo::default();
    let mut cur = Arc::new(m.clone());
    for (place, mut regions) in regions_by_place {
        regions.reverse();
        let mut place_max = max_value(place.of(&cur));
        let mut pos = 0usize;
        while pos < regions.len() {
            let mut batch: Vec<PreparedRegion> = Vec::new();
            let mut scan = pos;
            while scan < regions.len() && batch.len() < MAX_COST_BATCH {
                let r = &regions[scan];
                let (cands, aligned) = synth_memo.candidates_with_max(&cur, place, r, place_max);
                let old = &place.of(&cur).blocks[r.block].body[r.start..r.end];
                let cannot_improve = if let Some(w) = strategy.weights {
                    let price = w.code(old);
                    cands.iter().all(|c| w.code(&c.code) >= price)
                } else {
                    par::region_cannot_improve(old, r, &cands)
                };
                batch.push(PreparedRegion {
                    region: r.clone(),
                    cands,
                    aligned,
                });
                scan += 1;
                if !cannot_improve {
                    break;
                }
            }
            let scored_batch =
                par::score_batch(&batch, &base, guard, place, total_module_blocks, strategy);
            for (mut item, scored) in batch.into_iter().zip(scored_batch) {
                let before = base.cost;
                let r = item.region;
                item.cands.iter().for_each(|c| seen(&cur, c));
                let old = &place.of(&cur).blocks[r.block].body[r.start..r.end];
                let (i, o) = (&r.inputs, &r.outputs);
                let (picked, accepted) = {
                    let (best, accepted) = pick_by(
                        scored,
                        |(idx, k, _)| strategy.rank(before, k.cost, old, &item.cands[*idx].code),
                        &mut |(idx, _, _)| {
                            let c = &item.cands[*idx];
                            agrees_memo.agrees_under(i, o, old, &c.code, &c.ends, &r.zero)
                        },
                        &mut |(idx, _, guard_ok)| *guard_ok && accept(&cur, &item.cands[*idx]),
                    );
                    (best.map(|(idx, k, _)| (idx, k)), accepted)
                };
                log.push(Rewrite {
                    proc: place.of(&cur).name.clone(),
                    aligned: item.aligned,
                    region: r,
                    before,
                    best: picked
                        .as_ref()
                        .map(|(idx, k)| (item.cands[*idx].method, k.cost)),
                    accepted,
                });
                pos += 1;
                if let (true, Some((idx, k))) = (accepted, picked) {
                    cur = item.cands.swap_remove(idx).module;
                    base = k;
                    place_max = max_value(place.of(&cur));
                    break;
                }
            }
        }
    }
    drop(base);
    (Arc::unwrap_or_clone(cur), log)
}
