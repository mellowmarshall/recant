//! Pass 2, slice 1 (issue #26): priced hybrid pebbling of `main`'s clean
//! ancillas, `recant` (keep the reversible uncompute) or `burn` (erase the
//! word instead), per ancilla, at the lower price. Opt-in: not part of
//! `crate::pipeline` (`recant ... --opt` never burns).
//!
//! **The regions** are `crate::ancilla`'s: a variable that goes from a
//! word known to be 0 back to that word through updates. The updates
//! after the last read of its values (the *tail*) only bring it back to
//! 0, so one `burn` of the value before the tail, defining the tail's
//! last value, gives every later instruction the same word: the forward
//! run of `main` ends with the same store, bit for bit, from every start
//! that meets the entry contract (tests/opt/pebble.rs). The backward run
//! stops at the burn with `SHorizon` (R-HORIZON): that is what a burn is.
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
//! weighted: `op` per `data` event (an update or a swap) and `bit` per
//! `erased_bits` (32 for each burn). The default weighs each class 1, so a
//! burn is 32 updates. Until the simulation gate (#23) closes no weight is
//! calibrated; a caller sets them. The total is static (each instruction
//! once): a region's choice changes its block's instructions only, and a
//! block's passes multiply both choices alike.
//!
//! **Never worse.** The chosen set's cost is at most every other
//! subset's searched, the empty one (all-recant) and the full one
//! (all-burn) included, in each block, so the module's total is at most
//! `min(all_recant, all_burn)` ([`Pebbled`]). A result that is not well
//! formed, or that the park-flag check refuses, is not taken: the module
//! is given back as it is.

use crate::ancilla::{self, Ancilla};
use recant_mir::cost::{Events, WORD_BITS};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Instr, Link, Module};
use recant_mir::{park, wf};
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
}

impl Default for PebbleCost {
    /// Each class weighs 1: a burn is [`WORD_BITS`] updates.
    fn default() -> PebbleCost {
        PebbleCost { op: 1, bit: 1 }
    }
}

impl PebbleCost {
    /// A burn that costs exactly `ratio` updates: `op` is [`WORD_BITS`]
    /// and `bit` is `ratio`.
    pub fn burn_ratio(ratio: u64) -> PebbleCost {
        PebbleCost {
            op: WORD_BITS,
            bit: ratio,
        }
    }

    /// The price of one burn.
    pub fn burn(&self) -> u64 {
        self.bit.saturating_mul(WORD_BITS)
    }

    /// The price of one instruction as it runs forward (a call's callee
    /// apart).
    pub fn instr(&self, i: &Instr) -> u64 {
        let Events(e) = Events::of(Oriented::of(i, Dir::Forward));
        self.op
            .saturating_mul(e[0])
            .saturating_add(self.bit.saturating_mul(e[1]))
    }

    /// The static price of `m`: every instruction of every procedure and
    /// of `main`, once.
    pub fn total(&self, m: &Module) -> u64 {
        m.procs
            .iter()
            .chain([&m.main])
            .flat_map(|p| &p.blocks)
            .flat_map(|b| &b.body)
            .fold(0u64, |t, i| t.saturating_add(self.instr(i)))
    }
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
    /// The clean-ancilla regions found.
    pub regions: usize,
    /// The burns written.
    pub burns: usize,
    /// The updates removed (their tails).
    pub removed: usize,
}

/// One block's regions and their cuts: `cuts[r]` is `Some(j)` when region
/// `r` is burned at `vj` (its updates from position `chain[j]` on go).
struct Cut {
    cuts: Vec<Option<usize>>,
    /// The price change: the burns' price less the removed updates'.
    delta: i128,
}

/// The tails of the regions `pick` burns, at their fixed point.
fn cut(rs: &[Ancilla], pick: &[bool], body: &[Instr], price: &PebbleCost) -> Cut {
    let mut gone = vec![false; body.len()];
    let mut cuts: Vec<Option<usize>> = vec![None; rs.len()];
    loop {
        let mut moved = false;
        for (r, a) in rs.iter().enumerate().filter(|(r, _)| pick[*r]) {
            let j = a.last_read(&gone);
            if cuts[r] != Some(j) {
                a.chain[j..].iter().for_each(|&p| gone[p] = true);
                cuts[r] = Some(j);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let burns = cuts.iter().flatten().count() as i128;
    let freed: i128 = (0..body.len())
        .filter(|&p| gone[p])
        .map(|p| i128::from(price.instr(&body[p])))
        .sum();
    Cut {
        cuts,
        delta: burns * i128::from(price.burn()) - freed,
    }
}

/// The better of two cuts: the lower price, then fewer burns (the
/// reversible choice on a tie).
fn better(a: Cut, b: Cut) -> Cut {
    let n = |c: &Cut| c.cuts.iter().flatten().count();
    if (b.delta, n(&b)) < (a.delta, n(&a)) {
        b
    } else {
        a
    }
}

/// The cheapest cut of one block's regions (module doc).
fn choose(rs: &[Ancilla], body: &[Instr], price: &PebbleCost) -> Cut {
    let n = rs.len();
    let of = |pick: &[bool]| cut(rs, pick, body, price);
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
        let Some((r, c)) = step.min_by_key(|(_, c)| c.delta) else {
            break;
        };
        if c.delta >= here.delta {
            break;
        }
        pick[r] = true;
        here = c;
    }
    better(best, here)
}

/// `body` with each burned region's tail replaced by one burn.
fn rewrite(rs: &[Ancilla], cuts: &[Option<usize>], body: &[Instr]) -> Vec<Instr> {
    let mut drop = vec![false; body.len()];
    let mut burn = vec![None; body.len()];
    for (a, j) in rs.iter().zip(cuts) {
        let Some(j) = *j else { continue };
        a.chain[j..].iter().for_each(|&p| drop[p] = true);
        burn[a.chain[j]] = Some(Instr::Flag {
            op: FlagOp::Burn,
            dst: a.vals[a.len()],
            src: a.vals[j],
        });
    }
    let kept = body.iter().zip(drop).zip(burn);
    kept.filter_map(|((i, d), b)| b.or_else(|| (!d).then(|| i.clone())))
        .collect()
}

/// `m` with every region of `main` burned (`all`) or as [`choose`] picks,
/// the regions found and the burns written.
fn pebbled(m: &Module, zero: &[u32], price: &PebbleCost, all: bool) -> (Module, usize, usize) {
    let mut out = m.clone();
    let (mut found, mut burns) = (0, 0);
    for b in &mut out.main.blocks {
        let entry = matches!(b.head, Link::Ends(_));
        let rs = ancilla::regions(b, entry, zero);
        if rs.is_empty() {
            continue;
        }
        found += rs.len();
        let c = match all {
            true => cut(rs.as_slice(), &vec![true; rs.len()], &b.body, price),
            false => choose(&rs, &b.body, price),
        };
        let n = c.cuts.iter().flatten().count();
        if n > 0 {
            burns += n;
            let body = rewrite(&rs, &c.cuts, &b.body);
            Arc::make_mut(b).body = body;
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
    let all_recant = price.total(m);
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
    let (burned, regions, _) = pebbled(m, zero, price, true);
    let all_burn = match clean(&burned) {
        true => price.total(&burned),
        false => all_recant,
    };
    let (out, _, burns) = pebbled(m, zero, price, false);
    let cost = price.total(&out);
    let keep = |out: Module, cost: u64, burns: usize| {
        let removed = crate::cost::rmir(m) - crate::cost::rmir(&out);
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
