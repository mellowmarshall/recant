#![doc = "Pass 2 hybrid pebbling (`recant` vs. `burn`) and break-even idle-register parking parameterized over `TargetCostModel`."]

pub mod calibrated;
pub mod compare;
pub(crate) mod rewrite;
mod search;

use crate::park_opt::{self, ParkPrice};
use recant_energy::WORD_BITS;
use recant_mir::cost::Events;
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, Expr, Instr, Module, Proc};
use recant_mir::target::{callee_costs, callees_from_events, main_exec_cost, main_total_cost};
use recant_mir::{park, wf};
use search::{Candidate, HoldMode, pebbled};

pub use recant_mir::target::{
    Adiabatic2LalCostModel, CalleeCost, NativeHostCostModel, OpticalMziCostModel, ParkWeights,
    PisaTCostModel, TargetArch, TargetCostModel,
};

#[doc = "Maximum clean-ancilla regions per block evaluated by exhaustive subset search."]
pub const EXHAUSTIVE: usize = 12;

#[doc = "Event-class weights for the default PISA-T hybrid pebbling cost model."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PebbleCost {
    #[doc = "Price per reversible data event (update or swap)."]
    pub op: u64,
    #[doc = "Price per irreversibly erased bit (one burn erases `WORD_BITS`)."]
    pub bit: u64,
    #[doc = "Price per memory event (EXCH or MXOR)."]
    pub memory: u64,
    #[doc = "Price per control event (call, uncall, or block end)."]
    pub control: u64,
}

impl Default for PebbleCost {
    fn default() -> PebbleCost {
        PebbleCost {
            op: 1,
            bit: 1,
            memory: 0,
            control: 0,
        }
    }
}

impl From<PebbleCost> for PisaTCostModel {
    fn from(c: PebbleCost) -> Self {
        PisaTCostModel::new(c.op, c.bit, c.memory, c.control)
    }
}

impl From<PisaTCostModel> for PebbleCost {
    fn from(m: PisaTCostModel) -> Self {
        PebbleCost {
            op: m.op,
            bit: m.bit,
            memory: m.memory,
            control: m.control,
        }
    }
}

impl From<ParkWeights> for ParkPrice {
    fn from(w: ParkWeights) -> Self {
        ParkPrice {
            idle_step: w.idle_step,
            park_cost: w.park_cost,
            wake_cost: w.wake_cost,
            parkz_cost: w.parkz_cost,
            wakez_cost: w.wakez_cost,
        }
    }
}

impl From<ParkPrice> for ParkWeights {
    fn from(p: ParkPrice) -> Self {
        ParkWeights {
            idle_step: p.idle_step,
            park_cost: p.park_cost,
            wake_cost: p.wake_cost,
            parkz_cost: p.parkz_cost,
            wakez_cost: p.wakez_cost,
        }
    }
}

impl PebbleCost {
    #[doc = "Weights where one 32-bit burn costs exactly `ratio` reversible data ops."]
    pub fn burn_ratio(ratio: u64) -> PebbleCost {
        PebbleCost {
            op: WORD_BITS,
            bit: ratio,
            ..PebbleCost::default()
        }
    }

    #[doc = "Price of one 32-bit burn."]
    pub fn burn(&self) -> u64 {
        PisaTCostModel::from(*self).burn_word_cost()
    }

    #[doc = "Weighted price of an inferred event count."]
    pub fn events(&self, events: Events) -> u64 {
        PisaTCostModel::from(*self).events_cost(events)
    }

    #[doc = "Price of one forward instruction, excluding any callee body."]
    pub fn instr(&self, i: &Instr) -> u64 {
        PisaTCostModel::from(*self).instr_cost(i)
    }

    #[doc = "Total price of `m.main`, including each callee's inferred worst-case events."]
    pub fn total(&self, m: &Module) -> u64 {
        let model = PisaTCostModel::from(*self);
        let callees = callee_costs(m, &model);
        main_exec_cost(m, &model, &callees)
    }
}

fn static_events(p: &Proc) -> Events {
    p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(Events::default(), |acc, i| {
            acc.plus(Events::of(Oriented::of(i, Dir::Forward)))
        })
}

pub(crate) fn callee_events(m: &Module) -> Vec<Events> {
    if m.procs.is_empty() {
        return Vec::new();
    }
    if wf::check(m).is_ok() {
        let costs = recant_mir::cost::infer(m);
        m.procs
            .iter()
            .zip(costs.procs)
            .map(|(p, w)| w.unwrap_or_else(|_| static_events(p)))
            .collect()
    } else {
        m.procs.iter().map(static_events).collect()
    }
}

pub(super) fn resolve_callees(
    m: &Module,
    model: &dyn TargetCostModel,
) -> (Vec<Events>, Vec<CalleeCost>) {
    let ev = callee_events(m);
    let cc = if model.uses_event_callees() {
        callees_from_events(&ev, model)
    } else {
        callee_costs(m, model)
    };
    (ev, cc)
}

fn main_data(m: &Module, callees: &[Events]) -> u64 {
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(0u64, |t, i| {
            let d = match i {
                Instr::Call { proc, .. } => callees.get(*proc).map_or(0, |e| e.0[0]),
                _ => Events::of(Oriented::of(i, Dir::Forward)).0[0],
            };
            t.saturating_add(d)
        })
}

#[doc = "Report of a Pass 2 hybrid pebbling run."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pebbled {
    #[doc = "Cost of the input module with every clean ancilla uncomputed."]
    pub all_recant: u64,
    #[doc = "Cost with every clean-ancilla region burned."]
    pub all_burn: u64,
    #[doc = "Cost of the chosen output schedule."]
    pub cost: u64,
    #[doc = "Clean-ancilla regions (update chains and call pairs) discovered."]
    pub regions: usize,
    #[doc = "Number of burn instructions emitted."]
    pub burns: usize,
    #[doc = "Number of reversible data operations removed."]
    pub removed: usize,
}

fn clean(m: &Module) -> bool {
    wf::check(m).is_ok_and(|c| park::check(&c).is_ok())
}

#[doc = "Extract `ParkPrice` weights from a `TargetCostModel`."]
pub fn park_price_of(model: &dyn TargetCostModel) -> ParkPrice {
    ParkPrice::from(model.park_weights())
}

#[doc = "Run Pass 2 hybrid pebbling on `m` under entry contract `zero` using any `TargetCostModel`."]
pub fn pebble_with_model(
    m: &Module,
    zero: &[u32],
    model: &dyn TargetCostModel,
) -> (Module, Pebbled) {
    let (ev_callees, callees) = resolve_callees(m, model);
    let all_recant = main_total_cost(m, model, &callees);
    if !clean(m) {
        let report = Pebbled {
            all_recant,
            all_burn: all_recant,
            cost: all_recant,
            regions: 0,
            burns: 0,
            removed: 0,
        };
        return (m.clone(), report);
    }
    let hold_mode = HoldMode::ModelDepth {
        n_vars: m.vars.len() as u64,
    };
    let (burned, regions, _) = pebbled(m, zero, model, &callees, true, hold_mode);
    let all_burn = match clean(&burned) {
        true => main_total_cost(&burned, model, &callees),
        false => all_recant,
    };
    let (out, _, burns) = pebbled(m, zero, model, &callees, false, hold_mode);
    let cost = main_total_cost(&out, model, &callees);
    let orig_data = main_data(m, &ev_callees);
    let keep = |out: Module, cost: u64, burns: usize| {
        let removed = usize::try_from(orig_data.saturating_sub(main_data(&out, &ev_callees)))
            .unwrap_or(usize::MAX);
        let report = Pebbled {
            all_recant,
            all_burn,
            cost,
            regions,
            burns,
            removed,
        };
        (out, report)
    };
    if burns == 0 || cost > all_recant.min(all_burn) || !clean(&out) {
        return keep(m.clone(), all_recant, 0);
    }
    keep(out, cost, burns)
}

#[doc = "Run Pass 2 hybrid pebbling on `m` using the default cost model for `arch`."]
pub fn pebble_for(m: &Module, zero: &[u32], arch: TargetArch) -> (Module, Pebbled) {
    let model = arch.default_model();
    pebble_with_model(m, zero, model.as_ref())
}

#[doc = "Run Pass 2 hybrid pebbling on `m` with PISA-T `PebbleCost` weights."]
pub fn pebble(m: &Module, zero: &[u32], price: &PebbleCost) -> (Module, Pebbled) {
    let model = PisaTCostModel::from(*price);
    pebble_with_model(m, zero, &model)
}

#[doc = "Run consensus hybrid pebbling across a slice of target cost models, accepting only unanimous changes."]
pub fn pebble_step_with(
    m: &Module,
    zero: &[u32],
    models: &[&dyn TargetCostModel],
    keep: &mut dyn FnMut(&Module, &Module) -> bool,
) -> Module {
    if m.has_io() || m.any_expr(Expr::can_assert) {
        return m.clone();
    }
    let mut chosen = models
        .iter()
        .map(|model| pebble_with_model(m, zero, *model).0);
    match chosen.next() {
        Some(first) if first != *m && chosen.all(|o| o == first) && keep(m, &first) => first,
        _ => m.clone(),
    }
}

#[doc = "Report of a combined Pass 2 hybrid pebbling and idle-register parking run."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PebblePark {
    #[doc = "Combined execution and parking cost of `m` with all ancillas uncomputed."]
    pub all_recant: u64,
    #[doc = "Combined execution and parking cost with every region burned and no added parks."]
    pub all_burn: u64,
    #[doc = "Combined cost of the winning burn schedule before idle parking."]
    pub cost_without_park: u64,
    #[doc = "Combined cost of the final module after idle parking."]
    pub cost: u64,
    #[doc = "Clean-ancilla regions discovered."]
    pub regions: usize,
    #[doc = "Burn instructions emitted."]
    pub burns: usize,
    #[doc = "Reversible data operations removed."]
    pub removed: usize,
    #[doc = "Maximal idle spans analyzed on the winning burn schedule."]
    pub spans_found: usize,
    #[doc = "Peak park/wake pairs emitted."]
    pub peak_parks: usize,
    #[doc = "NullZero parkz/wakez pairs emitted."]
    pub zero_parks: usize,
}

#[doc = "Run combined Pass 2 hybrid pebbling and break-even idle parking under any `TargetCostModel`."]
pub fn pebble_with_park_model(
    m: &Module,
    zero: &[u32],
    model: &dyn TargetCostModel,
) -> (Module, PebblePark) {
    let park_price = park_price_of(model);
    let (ev_callees, callees) = resolve_callees(m, model);
    let total = |x: &Module| {
        main_exec_cost(x, model, &callees).saturating_add(park_price.main_total(x, &ev_callees))
    };
    let all_recant = total(m);
    if !clean(m) {
        let rep = PebblePark {
            all_recant,
            all_burn: all_recant,
            cost_without_park: all_recant,
            cost: all_recant,
            regions: 0,
            burns: 0,
            removed: 0,
            spans_found: 0,
            peak_parks: 0,
            zero_parks: 0,
        };
        return (m.clone(), rep);
    }
    let zero_hold = HoldMode::ParkSteps {
        step_hold: 0,
        callee_events: &ev_callees,
    };
    let (burned_all, regions, all_burns) = pebbled(m, zero, model, &callees, true, zero_hold);
    let burned_ok = clean(&burned_all);
    let all_burn = match burned_ok {
        true => total(&burned_all),
        false => all_recant,
    };
    let mut bases = vec![(m.clone(), 0usize)];
    if burned_ok && all_burns > 0 {
        bases.push((burned_all, all_burns));
    }
    if regions > 0 {
        let mut holds = vec![0u64];
        if park_price.idle_step > 0 {
            holds.push(park_price.idle_step);
            let full = (m.vars.len() as u64).saturating_mul(park_price.idle_step);
            if full > park_price.idle_step {
                holds.push(full);
            }
        }
        for step_hold in holds {
            let mode = HoldMode::ParkSteps {
                step_hold,
                callee_events: &ev_callees,
            };
            let (cand, _, b) = pebbled(m, zero, model, &callees, false, mode);
            if b > 0 && clean(&cand) {
                bases.push((cand, b));
            }
        }
        if model.hold_per_slot_step() > 0 {
            let depth_mode = HoldMode::ModelDepth {
                n_vars: m.vars.len() as u64,
            };
            let (cand, _, b) = pebbled(m, zero, model, &callees, false, depth_mode);
            if b > 0 && clean(&cand) {
                bases.push((cand, b));
            }
        }
    }
    let orig_data = main_data(m, &ev_callees);
    let mut best: Option<(Module, PebblePark)> = None;
    for (base, burns) in bases {
        let cost_without_park = total(&base);
        let (parked, rep) = park_opt::park_idle_with(&base, zero, &park_price, &ev_callees);
        let parked_cost = total(&parked);
        let (out, cost, peak_parks, zero_parks) =
            if clean(&parked) && parked_cost <= cost_without_park {
                (parked, parked_cost, rep.peak_parks, rep.zero_parks)
            } else {
                (base, cost_without_park, 0, 0)
            };
        let removed = usize::try_from(orig_data.saturating_sub(main_data(&out, &ev_callees)))
            .unwrap_or(usize::MAX);
        let cand_rep = PebblePark {
            all_recant,
            all_burn,
            cost_without_park,
            cost,
            regions,
            burns,
            removed,
            spans_found: rep.spans_found,
            peak_parks,
            zero_parks,
        };
        let key = |r: &PebblePark| (r.cost, r.burns, r.peak_parks + r.zero_parks);
        if best.as_ref().is_none_or(|(_, b)| key(&cand_rep) < key(b)) {
            best = Some((out, cand_rep));
        }
    }
    let (out, rep) = best.expect("all-recant candidate always present");
    debug_assert!(
        rep.cost <= all_recant.min(all_burn) && rep.cost <= rep.cost_without_park && clean(&out),
        "pebble_with_park_model candidate violated invariant: {rep:?}"
    );
    (out, rep)
}

#[doc = "Run combined Pass 2 hybrid pebbling and idle parking using the default model for `arch`."]
pub fn pebble_with_park_for(m: &Module, zero: &[u32], arch: TargetArch) -> (Module, PebblePark) {
    let model = arch.default_model();
    pebble_with_park_model(m, zero, model.as_ref())
}

#[doc = "Run combined Pass 2 hybrid pebbling and idle parking with explicit PISA-T `PebbleCost` and `ParkPrice`."]
pub fn pebble_with_park(
    m: &Module,
    zero: &[u32],
    price: &PebbleCost,
    park_price: &ParkPrice,
) -> (Module, PebblePark) {
    let model = PisaTCostModel::from(*price).with_park(ParkWeights::from(*park_price));
    pebble_with_park_model(m, zero, &model)
}
