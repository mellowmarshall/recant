//! Break-even idle-register parking (`park`/`wake` and `parkz`/`wakez`) for
//! Pass 2 hybrid pebbling (issue #26, slice 3).
//!
//! Within each reachable block of `main`, this pass identifies maximal
//! contiguous idle spans `[start, end)` of each store variable `s`: intervals
//! where `s` is live (not already parked) at `start` and never read, written,
//! swapped, flagged, or touched by any instruction or callee inside
//! `[start, end)`. Pure in-place callees (`crate::call_ancilla::summarize` and
//! `recant_mir::park::summaries`) whose static footprint does not touch `s`
//! leave `s` parked across `call`/`uncall`, with their inferred worst-case
//! steps (`recant_mir::cost::infer`) credited to the idle span length.
//!
//! **NullZero vs. peak parking.** When `s` is statically proved `0` at `start`
//! under `main`'s entry contract `zero` (from `zero[s] == u32::MAX` at `begin`,
//! a `burn` or `parkz`/`wakez`, a known-0 word preserved across `park`/`wake`
//! or transferred by `swap`, a closed clean-ancilla update chain, or a matched
//! `call`/`uncall` pair via `crate::ancilla::ZeroTrack`), `parkz s` / `wakez s`
//! is eligible (never introducing a spurious `SNull` stop on any
//! contract-satisfying forward input). Otherwise peak `park s` / `wake s` is
//! used.
//!
//! **Forward equivalence.** Equivalence certificates
//! (`recant_smt::pebble::forward_equiv`) prove **forward** execution from every
//! start store satisfying `zero`. Just like `burn` (which stops with `SHorizon`
//! on backward runs), an emitted `wakez` can stop with `SNull` on a backward
//! run started from an arbitrary end state outside the forward image of `zero`.
//!
//! **Break-even rule & static per-block accounting.** A span of static
//! work-step length `L` is parked ONLY when strictly above break-even:
//! `L * idle_step > park*_cost + wake*_cost`. Static loop-body span lengths
//! and `park`/`wake` transitions inside loops are each counted once per
//! reachable block (not weighted by trip counts). Both input and output are strictly guarded by `wf::check` and
//! `park::trace_main` (the exact same check as `park::check`), so ill-formed
//! or park-faulting modules are returned unchanged (preserving `SParked` stops
//! identically), and total idle/park cost strictly drops whenever any span is
//! parked.

mod resident;
mod spans;

use crate::ancilla;
use crate::pebble;
use recant_energy::WORD_BITS;
use recant_mir::cost::Events;
use recant_mir::ir::{Block, FlagOp, Instr, Link, Module, Proc, Value};
use recant_mir::{park, wf};
use spans::{BlockCtx, analyze_block};
use std::collections::HashMap;
use std::sync::Arc;

/// Explicit pricing for break-even idle-register parking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParkPrice {
    /// Per-idle-step refresh/hold cost of keeping one live register unparked.
    pub idle_step: u64,
    /// Cost of `park s` (peak park).
    pub park_cost: u64,
    /// Cost of `wake s` (peak wake).
    pub wake_cost: u64,
    /// Cost of `parkz s` (NullZero park).
    pub parkz_cost: u64,
    /// Cost of `wakez s` (NullZero wake).
    pub wakez_cost: u64,
}

impl Default for ParkPrice {
    /// Sensible adiabatic defaults (UNCALIBRATED `[I]`, no stage-2 set): NullZero
    /// `parkz`/`wakez` breaks even above 4 idle steps (`2 + 2`) and peak
    /// `park`/`wake` breaks even above 8 idle steps (`4 + 4`).
    fn default() -> ParkPrice {
        ParkPrice {
            idle_step: 1,
            park_cost: 4,
            wake_cost: 4,
            parkz_cost: 2,
            wakez_cost: 2,
        }
    }
}

impl ParkPrice {
    /// Pricing with `idle_step == 0`, so no span is ever above break-even.
    pub fn disabled() -> ParkPrice {
        ParkPrice {
            idle_step: 0,
            ..ParkPrice::default()
        }
    }

    /// Pricing where every `park`/`wake`/`parkz`/`wakez` transition costs
    /// `switch_cost`.
    pub fn uniform(idle_step: u64, switch_cost: u64) -> ParkPrice {
        ParkPrice {
            idle_step,
            park_cost: switch_cost,
            wake_cost: switch_cost,
            parkz_cost: switch_cost,
            wakez_cost: switch_cost,
        }
    }

    /// Transition cost of a `park`/`wake` (`zero == false`) or `parkz`/`wakez`
    /// (`zero == true`) pair.
    pub fn pair_cost(&self, zero: bool) -> u64 {
        if zero {
            self.parkz_cost.saturating_add(self.wakez_cost)
        } else {
            self.park_cost.saturating_add(self.wake_cost)
        }
    }

    /// Strictly above break-even: `steps * idle_step > pair_cost(zero)`.
    pub fn above_breakeven(&self, steps: u64, zero: bool) -> bool {
        u128::from(steps) * u128::from(self.idle_step) > u128::from(self.pair_cost(zero))
    }

    /// Best mode (`zero: bool`) to park a span whose slot has `known_zero`,
    /// returning `Some(z)` iff strictly above break-even.
    fn pick_mode(&self, steps: u64, known_zero: bool) -> Option<bool> {
        let z = known_zero && self.pair_cost(true) <= self.pair_cost(false);
        self.above_breakeven(steps, z).then_some(z)
    }

    fn flag_cost(&self, op: FlagOp) -> Option<u64> {
        match op {
            FlagOp::Park { z } => Some(if z { self.parkz_cost } else { self.park_cost }),
            FlagOp::Wake { z } => Some(if z { self.wakez_cost } else { self.wake_cost }),
            FlagOp::Burn
            | FlagOp::Unburn
            | FlagOp::InExch
            | FlagOp::InEnd
            | FlagOp::OutCommit
            | FlagOp::UnInExch
            | FlagOp::UnInEnd
            | FlagOp::UnOutCommit => None,
        }
    }

    /// Total idle-refresh + park/wake transition cost of `m`'s `main`.
    ///
    /// Static loop-body span lengths and `park`/`wake` transitions are each
    /// counted once per reachable block (not weighted by trip counts).
    pub fn total(&self, m: &Module) -> u64 {
        let callees = pebble::callee_events(m);
        self.main_total(m, &callees)
    }

    /// [`Self::total`] with precomputed callee worst-case events.
    pub(crate) fn main_total(&self, m: &Module, callees: &[Events]) -> u64 {
        if let Ok(checked) = wf::check(m)
            && let Ok(trace) = park::trace_main(&checked)
        {
            return self.main_total_traced(m, &trace, callees);
        }
        self.main_total_unchecked(m, callees)
    }

    fn main_total_traced(&self, m: &Module, trace: &park::Trace, callees: &[Events]) -> u64 {
        let mut total = 0u64;
        for (b, states) in m.main.blocks.iter().zip(&trace.blocks) {
            let Some(states) = states else {
                continue;
            };
            for (pos, i) in b.body.iter().enumerate() {
                if let Instr::Flag { op, .. } = i
                    && let Some(cost) = self.flag_cost(*op)
                {
                    total = total.saturating_add(cost);
                } else {
                    let steps = instr_work_steps(i, callees);
                    let live = states[pos].iter().filter(|f| f.is_none()).count() as u64;
                    total = total
                        .saturating_add(live.saturating_mul(steps).saturating_mul(self.idle_step));
                }
            }
        }
        total
    }

    fn main_total_unchecked(&self, m: &Module, callees: &[Events]) -> u64 {
        let n_vars = m.vars.len() as u64;
        m.main
            .blocks
            .iter()
            .flat_map(|b| &b.body)
            .fold(0u64, |acc, i| {
                let c = match i {
                    Instr::Flag { op, .. } if self.flag_cost(*op).is_some() => {
                        self.flag_cost(*op).unwrap_or(0)
                    }
                    _ => n_vars
                        .saturating_mul(instr_work_steps(i, callees))
                        .saturating_mul(self.idle_step),
                };
                acc.saturating_add(c)
            })
    }
}

/// One maximal contiguous idle span `[start, end)` of a live store variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParkSpan {
    /// Block index in `main`.
    pub block: usize,
    /// Store variable slot.
    pub slot: usize,
    /// First body instruction index covered by the park.
    pub start: usize,
    /// Exclusive end body instruction index (`wake` is placed before `end`).
    pub end: usize,
    /// Static work-step length of `[start, end)` (callee worst-case steps included).
    pub steps: u64,
    /// True when `slot` is provably `0` at `start` (`parkz`/`wakez` eligible).
    pub zero: bool,
}

/// Report of [`park_idle`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parked {
    /// Idle-refresh + park/wake cost of `main` before `park_idle`.
    pub cost_before: u64,
    /// Idle-refresh + park/wake cost of `main` after `park_idle`.
    pub cost_after: u64,
    /// Candidate maximal idle spans analyzed.
    pub spans_found: usize,
    /// Peak `park`/`wake` pairs emitted.
    pub peak_parks: usize,
    /// NullZero `parkz`/`wakez` pairs emitted.
    pub zero_parks: usize,
}

/// Non-park work steps of a callee's inferred worst-case events.
fn callee_work_steps(Events(e): Events) -> u64 {
    e[0].saturating_add(e[1] / WORD_BITS)
        .saturating_add(e[4])
        .saturating_add(e[5])
}

/// Static work-step length of one instruction in `main` (`park`/`wake` flag
/// transitions contribute 0 so they do not perturb other slots' idle-step
/// lengths; calls include `1 + callee_work_steps`).
pub(crate) fn instr_work_steps(i: &Instr, callees: &[Events]) -> u64 {
    match i {
        Instr::Flag {
            op: FlagOp::Park { .. } | FlagOp::Wake { .. },
            ..
        } => 0,
        Instr::Call { proc, .. } => {
            1u64.saturating_add(callees.get(*proc).copied().map_or(0, callee_work_steps))
        }
        _ => 1,
    }
}

/// Largest `Value` id appearing in `p`.
fn max_value(p: &Proc) -> u32 {
    let mut top = 0u32;
    let mut see = |v: Value| top = top.max(v.0);
    for b in &p.blocks {
        b.head.values().iter().for_each(|v| see(*v));
        for i in &b.body {
            match i {
                Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                    see(*dst)
                }
                Instr::Swap { dst, .. } => {
                    see(dst.0);
                    see(dst.1);
                }
                Instr::Call { results, .. } => results.iter().for_each(|v| see(*v)),
            }
        }
        b.tail.values().iter().for_each(|v| see(*v));
    }
    top
}

fn rewrite_block(b: &Block, chosen: &[ParkSpan], next_val: &mut u32) -> (Vec<Instr>, Link) {
    let len = b.body.len();
    let mut starts: Vec<Vec<(usize, bool)>> = vec![Vec::new(); len + 1];
    let mut ends: Vec<Vec<(usize, bool)>> = vec![Vec::new(); len + 1];
    for sp in chosen {
        starts[sp.start].push((sp.slot, sp.zero));
        ends[sp.end].push((sp.slot, sp.zero));
    }
    for v in &mut starts {
        v.sort_by_key(|&(s, _)| s);
    }
    for v in &mut ends {
        v.sort_by_key(|&(s, _)| std::cmp::Reverse(s));
    }
    let slot_of = ancilla::slots(b);
    let mut cur: Vec<Value> = b.head.values().to_vec();
    let mut remap: HashMap<Value, Value> = HashMap::new();
    let mut out = Vec::with_capacity(len + 2 * chosen.len());
    let mut emit_flag = |out: &mut Vec<Instr>,
                         cur: &mut [Value],
                         remap: &mut HashMap<Value, Value>,
                         s: usize,
                         op: FlagOp| {
        *next_val += 1;
        let dst = Value(*next_val);
        let src = cur[s];
        out.push(Instr::Flag { op, dst, src });
        remap.insert(src, dst);
        cur[s] = dst;
    };

    for (pos, orig) in b.body.iter().enumerate() {
        for &(s, z) in &ends[pos] {
            emit_flag(&mut out, &mut cur, &mut remap, s, FlagOp::Wake { z });
        }
        for &(s, z) in &starts[pos] {
            emit_flag(&mut out, &mut cur, &mut remap, s, FlagOp::Park { z });
        }
        let mut ins = orig.clone();
        if !remap.is_empty() {
            pebble::rewrite::subst_instr(&mut ins, &remap);
        }
        out.push(ins);
        match orig {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => cur[slot_of[src]] = *dst,
            Instr::Swap { dst, src } => {
                cur[slot_of[&src.0]] = dst.0;
                cur[slot_of[&src.1]] = dst.1;
            }
            Instr::Call { results, .. } => {
                for (s, &r) in results.iter().enumerate() {
                    cur[s] = r;
                }
            }
        }
    }
    for &(s, z) in &ends[len] {
        emit_flag(&mut out, &mut cur, &mut remap, s, FlagOp::Wake { z });
    }
    let mut tail = b.tail.clone();
    if !remap.is_empty() {
        pebble::rewrite::subst_link(&mut tail, &remap);
    }
    (out, tail)
}

/// Distinct variable indices targeted by `park`/`wake`/`parkz`/`wakez` in `m`.
/// Returns empty when `m` fails `wf::check`.
pub fn park_targets(m: &Module) -> Vec<usize> {
    if wf::check(m).is_err() {
        return Vec::new();
    }
    resident::existing_park_targets(m)
        .into_iter()
        .enumerate()
        .filter_map(|(s, p)| p.then_some(s))
        .collect()
}

/// Analyze every maximal contiguous idle span of `m`'s `main` under entry
/// contract `zero`. Returns empty when `m` fails `wf::check` or `park::check`.
pub fn spans(m: &Module, zero: &[u32]) -> Vec<ParkSpan> {
    let Ok(checked) = wf::check(m) else {
        return Vec::new();
    };
    let Ok(trace) = park::trace_main(&checked) else {
        return Vec::new();
    };
    let sums = ancilla::summarize(m);
    let callees = pebble::callee_events(m);
    let mut all = Vec::new();
    for (bi, (b, states)) in m.main.blocks.iter().zip(&trace.blocks).enumerate() {
        let Some(flags) = states.as_deref() else {
            continue;
        };
        let ctx = BlockCtx {
            block_idx: bi,
            entry: matches!(b.head, Link::Ends(_)),
            zero,
            flags,
            sums: &sums,
            park_sums: &trace.sums,
            callees: &callees,
        };
        all.extend(analyze_block(b, &ctx));
    }
    all
}

/// Emit break-even `park`/`wake` and `parkz`/`wakez` pairs over idle register
/// spans in `m`'s `main` under entry contract `zero` and `price`.
///
/// Modules failing `wf::check` or `park::check` are returned unchanged
/// (preserving `SParked` stops identically). Output is validated with
/// `wf::check`, `park::check`, and strict cost improvement
/// (`cost_after < cost_before`). Equivalence certificates
/// (`recant_smt::pebble::forward_equiv`) prove forward execution under `zero`
/// (`SNull` can occur on backward runs via `wakez`, matching `burn`).
pub fn park_idle(m: &Module, zero: &[u32], price: &ParkPrice) -> (Module, Parked) {
    let callees = pebble::callee_events(m);
    park_idle_with(m, zero, price, &callees)
}

pub(crate) fn park_idle_with(
    m: &Module,
    zero: &[u32],
    price: &ParkPrice,
    callees: &[Events],
) -> (Module, Parked) {
    let unchanged_with = |cost_before, spans_found| {
        (
            m.clone(),
            Parked {
                cost_before,
                cost_after: cost_before,
                spans_found,
                peak_parks: 0,
                zero_parks: 0,
            },
        )
    };
    let Ok(checked) = wf::check(m) else {
        return unchanged_with(price.main_total_unchecked(m, callees), 0);
    };
    let Ok(trace) = park::trace_main(&checked) else {
        return unchanged_with(price.main_total_unchecked(m, callees), 0);
    };
    let cost_before = price.main_total_traced(m, &trace, callees);
    let unchanged = |spans_found| unchanged_with(cost_before, spans_found);
    let sums = ancilla::summarize(m);

    let mut per_block: Vec<Vec<ParkSpan>> = vec![Vec::new(); m.main.blocks.len()];
    let mut spans_found = 0usize;
    for (bi, (b, states)) in m.main.blocks.iter().zip(&trace.blocks).enumerate() {
        let Some(flags) = states.as_deref() else {
            continue;
        };
        let ctx = BlockCtx {
            block_idx: bi,
            entry: matches!(b.head, Link::Ends(_)),
            zero,
            flags,
            sums: &sums,
            park_sums: &trace.sums,
            callees,
        };
        let found = analyze_block(b, &ctx);
        spans_found += found.len();
        for mut sp in found {
            if let Some(z) = price.pick_mode(sp.steps, sp.zero) {
                sp.zero = z;
                per_block[bi].push(sp);
            }
        }
    }
    let total_chosen = resident::cap_to_resident(m, price, &mut per_block);
    if total_chosen == 0 {
        return unchanged(spans_found);
    }
    let mut next_val = max_value(&m.main);
    let need = u32::try_from(total_chosen)
        .ok()
        .and_then(|n| n.checked_mul(2));
    if need.and_then(|n| next_val.checked_add(n)).is_none() {
        return unchanged(spans_found);
    }
    let mut out = m.clone();
    let (mut peak_parks, mut zero_parks) = (0usize, 0usize);
    for (bi, chosen) in per_block.iter().enumerate() {
        if chosen.is_empty() {
            continue;
        }
        for sp in chosen {
            if sp.zero {
                zero_parks += 1;
            } else {
                peak_parks += 1;
            }
        }
        let (body, tail) = rewrite_block(&out.main.blocks[bi], chosen, &mut next_val);
        let blk = Arc::make_mut(&mut out.main.blocks[bi]);
        blk.body = body;
        blk.tail = tail;
    }
    let Ok(out_checked) = wf::check(&out) else {
        return unchanged(spans_found);
    };
    let Ok(out_trace) = park::trace_main(&out_checked) else {
        return unchanged(spans_found);
    };
    let cost_after = price.main_total_traced(&out, &out_trace, callees);
    if cost_after >= cost_before {
        return unchanged(spans_found);
    }
    (
        out,
        Parked {
            cost_before,
            cost_after,
            spans_found,
            peak_parks,
            zero_parks,
        },
    )
}
