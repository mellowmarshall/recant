//! Pass 2, slices 1–3 (issue #26): priced hybrid pebbling of `main`'s
//! clean ancillas (`recant` vs. `burn` per ancilla or `call`/`uncall` pair)
//! combined with break-even idle-register parking (`park`/`wake` and
//! `parkz`/`wakez` via `crate::park_opt`). Opt-in: `recant ... --opt`
//! never burns; `--opt --opt-pebble` runs [`pebble`] as
//! `crate::pipeline::pebble_step` after the passes (#2008).
//!
//! **Update regions (slice 1).** `crate::ancilla`'s update chains: a variable
//! that goes from a word known to be 0 back to that word through updates. The
//! updates after the last read of its values (the *tail*) only bring it back
//! to 0, so one `burn` of the value before the tail, defining the tail's last
//! value, gives every later instruction the same word.
//!
//! **Call pairs (slice 2).** `crate::call_ancilla`'s `call p; ...; uncall p`
//! pairs: when a pure, flag-free, memory-free procedure `p` only net-modifies
//! variables known to be 0 before `call p` (excluding statically zero-bracketed
//! locals, which `p` restores itself) and nothing between `call p` and
//! `uncall p` writes any variable `p` reads or writes, `uncall p` can be
//! replaced by one `burn` per net-modified variable.
//!
//! The forward run of `main` ends with the same store, bit for bit (and the
//! same stops), from every start that meets the entry contract. The backward
//! run stops at the burn with `SHorizon` (R-HORIZON): that is what a burn is.
//! So the pass rewrites `main` only; a procedure may be uncalled, and its
//! inverse would stop.
//!
//! **Coupled tails.** A tail's updates read other values: when one
//! ancilla's tail is burned, its reads go, and another ancilla's last read
//! can come earlier, so its tail grows. For a set of burned regions the
//! tails are the fixed point from no removal (each round only removes,
//! so it ends). The choice is per block (a region does not cross one):
//! every subset when there are at most [`EXHAUSTIVE`] regions, otherwise
//! the best of a greedy search, all-recant and all-burn.
//!
//! **The price** ([`PebbleCost`]) is `recant_mir::cost`'s event classes,
//! weighted: `op` per `data` event (an update or a swap: one reversible
//! operation, with each call in `main` priced at its own `control` event
//! and its callee's inferred worst case), `bit` per `erased_bits` (32 for
//! each burn), `memory` per `memory` event and `control` per `control`
//! event. `fanouts` has no price (`recant_mir::cost`), nor has `io` (the
//! pipeline leaves a module with I/O as it is, `Module::has_io`), and
//! `parks` is `crate::park_opt::ParkPrice`'s. The default weighs `data` and
//! `erased_bits` 1 and the rest 0, so a burn is 32 updates. [`calibrated`]
//! derives every weight from a CALIBRATED stage-2 set (#1000).
//!
//! **Never worse.** The chosen set's cost is at most every other
//! subset's searched, the empty one (all-recant) and the full one
//! (all-burn) included, in each block, so the module's total is at most
//! `min(all_recant, all_burn)` ([`Pebbled`]). A result that is not well
//! formed, or that the park-flag check refuses, is not taken: the module
//! is given back as it is.

pub mod calibrated;
pub(crate) mod rewrite;

use crate::ancilla::{self, Ancilla, CallAncilla};
use crate::park_opt::{self, ParkPrice};
use recant_energy::WORD_BITS;
use recant_mir::cost::Events;
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, Instr, Link, Module, Proc};
use recant_mir::{park, wf};
use rewrite::rewrite_block;
use std::sync::Arc;

/// The most regions of a block whose every subset is priced.
pub const EXHAUSTIVE: usize = 12;

/// The weights of the price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PebbleCost {
    /// The price of one `data` event (an update or a swap: one reversible
    /// operation).
    pub op: u64,
    /// The price of one erased bit (a burn erases [`WORD_BITS`]).
    pub bit: u64,
    /// The price of one `memory` event (an `EXCH` or `MXOR`).
    pub memory: u64,
    /// The price of one `control` event (a `call`, an `uncall` or a block
    /// end).
    pub control: u64,
}

impl Default for PebbleCost {
    /// `data` and `erased_bits` weigh 1, the rest 0: a burn is
    /// [`WORD_BITS`] updates.
    fn default() -> PebbleCost {
        PebbleCost {
            op: 1,
            bit: 1,
            memory: 0,
            control: 0,
        }
    }
}

impl PebbleCost {
    /// A burn that costs exactly `ratio` updates: `op` is [`WORD_BITS`]
    /// and `bit` is `ratio`.
    pub fn burn_ratio(ratio: u64) -> PebbleCost {
        PebbleCost {
            op: WORD_BITS,
            bit: ratio,
            ..PebbleCost::default()
        }
    }

    /// The price of one burn.
    pub fn burn(&self) -> u64 {
        self.bit.saturating_mul(WORD_BITS)
    }

    /// The weighted price of an event count (`data`, `erased_bits`,
    /// `memory` and `control`).
    pub fn events(&self, Events(e): Events) -> u64 {
        self.op
            .saturating_mul(e[0])
            .saturating_add(self.bit.saturating_mul(e[1]))
            .saturating_add(self.memory.saturating_mul(e[4]))
            .saturating_add(self.control.saturating_mul(e[5]))
    }

    /// The price of one instruction as it runs forward (a call's callee
    /// apart).
    pub fn instr(&self, i: &Instr) -> u64 {
        self.events(Events::of(Oriented::of(i, Dir::Forward)))
    }

    /// The price of one instruction in `main`, pricing each call at its
    /// own `control` event and its callee's inferred worst-case events.
    fn instr_in(&self, i: &Instr, callees: &[Events]) -> u64 {
        match i {
            Instr::Call { proc, .. } => {
                let callee = callees.get(*proc).copied().unwrap_or_default();
                self.instr(i).saturating_add(self.events(callee))
            }
            _ => self.instr(i),
        }
    }

    /// The price of `m`: every instruction of `main` once, with each call
    /// priced at its callee's inferred worst-case events (static own events
    /// as fallback when a callee has no proven bound).
    pub fn total(&self, m: &Module) -> u64 {
        let callees = callee_events(m);
        self.main_total(m, &callees)
    }

    fn main_total(&self, m: &Module, callees: &[Events]) -> u64 {
        m.main
            .blocks
            .iter()
            .flat_map(|b| &b.body)
            .fold(0u64, |t, i| t.saturating_add(self.instr_in(i, callees)))
    }
}

/// Static sum of a procedure's own non-call instruction events.
fn static_events(p: &Proc) -> Events {
    p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .fold(Events::default(), |acc, i| {
            acc.plus(Events::of(Oriented::of(i, Dir::Forward)))
        })
}

/// Worst-case events of each table procedure, falling back to static own
/// events if a procedure has no proven bound or the module is ill formed.
pub(crate) fn callee_events(m: &Module) -> Vec<Events> {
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

/// Total `data` events of `main`, counting each call at its callee's events.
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

/// What the pass did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pebbled {
    /// The price of the module as given: every ancilla uncomputed.
    pub all_recant: u64,
    /// The price with every region burned.
    pub all_burn: u64,
    /// The price of the result.
    pub cost: u64,
    /// The clean-ancilla regions (update chains and call pairs) found.
    pub regions: usize,
    /// The burns written.
    pub burns: usize,
    /// The `data` operations removed (tails and uncalled callees).
    pub removed: usize,
}

/// Either a clean-ancilla update chain or a clean-ancilla `call`/`uncall` pair.
pub(super) enum Candidate {
    Update(Ancilla),
    Call(CallAncilla),
}

/// One block's regions and their cuts: `cuts[r]` is `Some(j)` when update
/// region `r` is burned at `vj` (`chain[j..]` go), or `Some(0)` when call pair
/// `r` replaces its `uncall` with explicit burns.
struct Cut {
    cuts: Vec<Option<usize>>,
    /// Total `burn` instructions emitted by this cut.
    burns: usize,
    /// The price change: the burns' price less the removed instructions'.
    delta: i128,
}

/// The tails and uncalls of the regions `pick` burns, at their fixed point.
/// `step_hold` adds a per-step idle-register cycle penalty (0 for `pebble`).
fn cut(
    rs: &[Candidate],
    pick: &[bool],
    body: &[Instr],
    price: &PebbleCost,
    callees: &[Events],
    step_hold: u64,
) -> Cut {
    let mut gone = vec![false; body.len()];
    let mut cuts: Vec<Option<usize>> = vec![None; rs.len()];
    let mut burns = 0usize;
    for (r, c) in rs.iter().enumerate().filter(|(r, _)| pick[*r]) {
        if let Candidate::Call(pair) = c {
            gone[pair.uncall] = true;
            cuts[r] = Some(0);
            burns += pair.slots.len();
        }
    }
    loop {
        let mut moved = false;
        for (r, c) in rs.iter().enumerate().filter(|(r, _)| pick[*r]) {
            let Candidate::Update(a) = c else { continue };
            let j = a.last_read(&gone);
            if cuts[r] != Some(j) {
                a.chain[j..].iter().for_each(|&p| gone[p] = true);
                if cuts[r].is_none() {
                    burns += 1;
                }
                cuts[r] = Some(j);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let freed: i128 = (0..body.len()).filter(|&p| gone[p]).fold(0i128, |acc, p| {
        let op_cost = i128::from(price.instr_in(&body[p], callees));
        let hold = i128::from(park_opt::instr_work_steps(&body[p], callees))
            .saturating_mul(i128::from(step_hold));
        acc.saturating_add(op_cost.saturating_add(hold))
    });
    let burn_each = i128::from(price.burn()).saturating_add(i128::from(step_hold));
    let burn_total = i128::try_from(burns)
        .unwrap_or(i128::MAX)
        .saturating_mul(burn_each);
    Cut {
        cuts,
        burns,
        delta: burn_total.saturating_sub(freed),
    }
}

/// The better of two cuts: the lower price, then fewer burns (the
/// reversible choice on a tie).
fn better(a: Cut, b: Cut) -> Cut {
    if (b.delta, b.burns) < (a.delta, a.burns) {
        b
    } else {
        a
    }
}

/// The cheapest cut of one block's regions (module doc).
fn choose(
    rs: &[Candidate],
    body: &[Instr],
    price: &PebbleCost,
    callees: &[Events],
    step_hold: u64,
) -> Cut {
    let n = rs.len();
    let of = |pick: &[bool]| cut(rs, pick, body, price, callees, step_hold);
    let mut best = better(of(&vec![false; n]), of(&vec![true; n]));
    if n <= EXHAUSTIVE {
        for mask in 1u32..(1 << n) {
            let pick: Vec<bool> = (0..n).map(|r| mask >> r & 1 == 1).collect();
            best = better(best, of(&pick));
        }
        return best;
    }
    let mut pick = vec![false; n];
    let mut here = of(&pick);
    loop {
        let step = (0..n).filter(|&r| !pick[r]).map(|r| {
            let mut p = pick.clone();
            p[r] = true;
            (r, of(&p))
        });
        let Some((r, c)) = step.min_by_key(|(_, c)| (c.delta, c.burns)) else {
            break;
        };
        if (c.delta, c.burns) >= (here.delta, here.burns) {
            break;
        }
        pick[r] = true;
        here = c;
    }
    better(best, here)
}

/// `m` with every region of `main` burned (`all`) or as [`choose`] picks,
/// the regions found and the burns written.
fn pebbled(
    m: &Module,
    zero: &[u32],
    price: &PebbleCost,
    callees: &[Events],
    all: bool,
    step_hold: u64,
) -> (Module, usize, usize) {
    let sums = ancilla::summarize(m);
    let mut out = m.clone();
    let (mut found, mut burns) = (0, 0);
    for b in &mut out.main.blocks {
        let entry = matches!(b.head, Link::Ends(_));
        let (us, cs) = ancilla::regions_in(b, entry, zero, &sums);
        let rs: Vec<Candidate> = us
            .into_iter()
            .map(Candidate::Update)
            .chain(cs.into_iter().map(Candidate::Call))
            .collect();
        if rs.is_empty() {
            continue;
        }
        found += rs.len();
        let c = match all {
            true => cut(&rs, &vec![true; rs.len()], &b.body, price, callees, 0),
            false => choose(&rs, &b.body, price, callees, step_hold),
        };
        if c.burns > 0 {
            burns += c.burns;
            let (body, tail) = rewrite_block(&rs, &c.cuts, b);
            let blk = Arc::make_mut(b);
            blk.body = body;
            blk.tail = tail;
        }
    }
    (out, found, burns)
}

/// Is `m` well formed, with no fault of the park-flag check?
fn clean(m: &Module) -> bool {
    wf::check(m).is_ok_and(|c| park::check(&c).is_ok())
}

/// Pass 2 on `m` (well formed) under `main`'s entry contract `zero` (as
/// `crate::pipeline::optimize_under`; a variable is a clean ancilla at the
/// start when its entry is `u32::MAX`), at `price`. Modules that fail the
/// well-formedness or park-flag check are returned unchanged so no stop
/// (`SParked`, etc.) is ever erased.
pub fn pebble(m: &Module, zero: &[u32], price: &PebbleCost) -> (Module, Pebbled) {
    let callees = callee_events(m);
    let all_recant = price.main_total(m, &callees);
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
    let (burned, regions, _) = pebbled(m, zero, price, &callees, true, 0);
    let all_burn = match clean(&burned) {
        true => price.main_total(&burned, &callees),
        false => all_recant,
    };
    let (out, _, burns) = pebbled(m, zero, price, &callees, false, 0);
    let cost = price.main_total(&out, &callees);
    let orig_data = main_data(m, &callees);
    let keep = |out: Module, cost: u64, burns: usize| {
        let removed = usize::try_from(orig_data.saturating_sub(main_data(&out, &callees)))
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

/// What Pass 2 (`burn` + break-even `park`/`wake` & `parkz`/`wakez`) did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PebblePark {
    /// Combined `PebbleCost + ParkPrice` of `m` (all-recant, no added parks).
    pub all_recant: u64,
    /// Combined `PebbleCost + ParkPrice` with every region burned (no added parks).
    pub all_burn: u64,
    /// Combined cost of the chosen burn schedule before `park_opt`.
    pub cost_without_park: u64,
    /// Combined cost of the final module after `park_opt`.
    pub cost: u64,
    /// Clean-ancilla regions (update chains and call pairs) found.
    pub regions: usize,
    /// `burn` instructions written.
    pub burns: usize,
    /// `data` operations removed (tails and uncalled callees).
    pub removed: usize,
    /// Maximal idle spans analyzed on the winning burn schedule.
    pub spans_found: usize,
    /// Peak `park`/`wake` pairs emitted.
    pub peak_parks: usize,
    /// NullZero `parkz`/`wakez` pairs emitted.
    pub zero_parks: usize,
}

/// Pass 2 combining priced `recant`-vs-`burn` pebbling with break-even
/// idle-register parking (`crate::park_opt`), minimizing combined
/// `PebbleCost + ParkPrice`.
///
/// Strictly guards both input and output with `wf::check` and `park::check`
/// and guarantees `cost <= min(all_recant, all_burn)` and
/// `cost <= cost_without_park`. Equivalence certificates
/// (`recant_smt::pebble::forward_equiv`) prove forward execution under entry
/// contract `zero`: backward runs from arbitrary end states can stop with
/// `SHorizon` at `burn` or `SNull` at `wakez`.
pub fn pebble_with_park(
    m: &Module,
    zero: &[u32],
    price: &PebbleCost,
    park_price: &ParkPrice,
) -> (Module, PebblePark) {
    let callees = callee_events(m);
    let total = |x: &Module| {
        price
            .main_total(x, &callees)
            .saturating_add(park_price.main_total(x, &callees))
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
    let (burned_all, regions, all_burns) = pebbled(m, zero, price, &callees, true, 0);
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
        for hold in holds {
            let (cand, _, b) = pebbled(m, zero, price, &callees, false, hold);
            if b > 0 && clean(&cand) {
                bases.push((cand, b));
            }
        }
    }
    let orig_data = main_data(m, &callees);
    let mut best: Option<(Module, PebblePark)> = None;
    for (base, burns) in bases {
        let cost_without_park = total(&base);
        let (parked, rep) = park_opt::park_idle_with(&base, zero, park_price, &callees);
        let parked_cost = total(&parked);
        let (out, cost, peak_parks, zero_parks) =
            if clean(&parked) && parked_cost <= cost_without_park {
                (parked, parked_cost, rep.peak_parks, rep.zero_parks)
            } else {
                (base, cost_without_park, 0, 0)
            };
        let removed = usize::try_from(orig_data.saturating_sub(main_data(&out, &callees)))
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
        "pebble_with_park candidate violated invariant: {rep:?}"
    );
    (out, rep)
}
