//! The pass: every linear region of every procedure, its candidate
//! rewrites (by slots, PMH when it is word-aligned, and the step form when
//! an entry contract leaves a clean slot), and the one kept
//! when the module's cost drops (`crate::cost::Cost::improves`).

mod memo;

use crate::cost::{self, Cost, Costed};
use crate::emit;
use crate::pipeline;
use crate::region::{self, Region};
use crate::sample;
use crate::serial;
use crate::synth::{self, Step};
use memo::SynthMemo;
use recant_mir::ir::{Instr, Module, Proc, Value};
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
#[derive(Clone, Debug)]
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
fn max_value(p: &Proc) -> u32 {
    let mut top = 0;
    let mut see = |v: Value| top = top.max(v.0);
    for b in &p.blocks {
        b.head.values().iter().for_each(&mut see);
        for i in &b.body {
            match i {
                Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                    see(*dst)
                }
                Instr::Swap { dst, .. } => {
                    see(dst.0);
                    see(dst.1);
                }
                Instr::Call { results, .. } => results.iter().for_each(&mut see),
            }
        }
    }
    top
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
    let mut out = m.clone();
    let p = place.of_mut(&mut out);
    let mut next = max_value(p);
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
    // the one block it changes is copied; the others stay shared with `m`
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

/// [`optimize`], keeping a candidate only when `accept` also takes it
/// (given the module it rewrites); the next cheapest that improves is
/// tried when it does not. `recant ... --opt` passes the `rewrite`
/// certificate here when the pinned Z3 is there.
pub fn optimize_checked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
) -> (Module, Vec<Rewrite>) {
    run(m, &[], None, &mut |_, _| {}, accept)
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
    run(m, zero, None, &mut |_, _| {}, accept)
}

/// [`optimize_under_checked`] for `crate::pipeline` (#26): a module with
/// a park flag is rewritten too, while the park-flag check finds no fault
/// in it (`crate::pipeline::parks_safe`), and each candidate kept has the
/// same park flags at every barrier (`crate::pipeline::flags_kept`).
pub(crate) fn optimize_parked(
    m: &Module,
    zero: &[u32],
    guard: Option<&pipeline::FlagGuard>,
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
) -> (Module, Vec<Rewrite>) {
    run(m, zero, guard, &mut |_, _| {}, accept)
}

/// [`optimize`], showing `seen` every candidate with the module it
/// rewrites (the certificates check each one, kept or not).
pub fn optimize_with(
    m: &Module,
    seen: &mut dyn FnMut(&Module, &Candidate),
) -> (Module, Vec<Rewrite>) {
    run(m, &[], None, seen, &mut |_, _| true)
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
    mut scored: Vec<T>,
    cost: impl Fn(&T) -> Cost,
    before: &Cost,
    agrees: &mut dyn FnMut(&T) -> bool,
    accept: &mut dyn FnMut(&T) -> bool,
) -> (Option<T>, bool) {
    let key = |k: &Cost| (!k.improves(before), k.pisa.unwrap_or(usize::MAX), k.rmir);
    scored.sort_by_key(|t| key(&cost(t)));
    let mut best = None;
    for t in scored {
        if !agrees(&t) {
            continue;
        }
        let improves = cost(&t).improves(before);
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
    guard: Option<&pipeline::FlagGuard>,
    seen: &mut dyn FnMut(&Module, &Candidate),
    accept: &mut dyn FnMut(&Module, &Candidate) -> bool,
) -> (Module, Vec<Rewrite>) {
    // the pass models no park flags: a module that parks is given back as
    // it is (#319), but by the pipeline's entry, which rewrites it while
    // the park-flag check finds no fault (`crate::pipeline`, #26)
    if pipeline::tracks_charge(m) && guard.is_none() {
        return (m.clone(), Vec::new());
    }
    let mut log = Vec::new();
    let Some(mut base) = cost::costed(m) else {
        return (m.clone(), log);
    };
    // the module the candidates rewrite, shared with `base`'s check
    let mut cur = Arc::new(m.clone());
    let mut synth_memo = SynthMemo::default();
    for place in Place::all(m) {
        let z = if place == Place::Main { zero } else { &[] };
        let regions =
            region::find_under_eligible(place.of(&cur), cur.vars.len(), z, pipeline::block_skips);
        for r in regions.into_iter().rev() {
            let before = base.cost;
            let (mut all, aligned) = synth_memo.candidates(&cur, place, &r);
            all.iter().for_each(|c| seen(&cur, c));
            let old = &place.of(&cur).blocks[r.block].body[r.start..r.end];
            let (i, o) = (&r.inputs, &r.outputs);
            let (picked, accepted) = {
                let scored: Vec<(usize, Costed, recant_mir::wf::Checked<'_>)> = all
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, c)| {
                        base.changed_checked(&c.module, place)
                            .map(|(k, chk)| (idx, k, chk))
                    })
                    .collect();
                let (best, accepted) = pick(
                    scored,
                    |(_, k, _)| k.cost,
                    &before,
                    &mut |(idx, _, _)| {
                        let c = &all[*idx];
                        sample::agrees_under(i, o, old, &c.code, &c.ends, &r.zero)
                    },
                    &mut |(idx, _, chk)| {
                        guard.is_none_or(|g| g.allows(chk, place)) && accept(&cur, &all[*idx])
                    },
                );
                (best.map(|(idx, k, _)| (idx, k)), accepted)
            };
            log.push(Rewrite {
                proc: place.of(&cur).name.clone(),
                aligned,
                region: r,
                before,
                best: picked.as_ref().map(|(idx, k)| (all[*idx].method, k.cost)),
                accepted,
            });
            if let (true, Some((idx, k))) = (accepted, picked) {
                cur = all.swap_remove(idx).module;
                base = k;
            }
        }
    }
    drop(base);
    (Arc::unwrap_or_clone(cur), log)
}
