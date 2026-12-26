//! Pass 2's price from a CALIBRATED stage-2 set (#1000, closing #26): the
//! one bridge from `recant_energy`'s class costs to [`PebbleCost`] and
//! [`ParkPrice`], so the pass weighs `recant` against `burn` with the same
//! E_c that `recant profile --energy` prints (`recant_energy::per_step`).
//!
//! **The points.** One [`Point`] per η of the set and per end of its range
//! (every input at its low end, then every input at its high end), so a
//! choice is checked at every price the set allows.
//!
//! **The weights**, each E_c in [`UNIT`]s (millionths of E_CMOS, rounded):
//! - `op`: the `forward` class. The pass cannot tell an uncompute update
//!   from a forward one, so the set's `uncompute` must cost the same at
//!   every point, or the set is refused.
//! - `bit`: the `burn` class over [`WORD_BITS`] (one burn erases a word).
//! - `memory` and `control`: their classes.
//! - every `park`, `wake`, `parkz` and `wakez`: the `park` class.
//! - `idle_step`: 0. No class of the set prices a held register: a
//!   step's E_cell holds every register bit (the set's `held-bits` and
//!   `step-per-cycle` assumptions) whether it is parked or not, so a park
//!   saves nothing the set counts, and no idle span breaks even.
//!
//! A set that is not CALIBRATED with its gate closed is refused: an
//! UNCALIBRATED price is a caller's choice, not a derivation.

use super::{ParkWeights, PebbleCost, PisaTCostModel};
use crate::park_opt::ParkPrice;
use recant_energy::{Cost, Params, WORD_BITS, default_set, per_step};

/// The unit of a calibrated weight: one millionth of E_CMOS.
pub const UNIT: f64 = 1e-6;

/// The classes the weights read, as the set names them.
pub const CLASSES: [&str; 6] = ["forward", "uncompute", "burn", "park", "memory", "control"];

/// The price at one η and one end of the set's range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// The η.
    pub eta: f64,
    /// Every input at its high end (else its low end).
    pub hi: bool,
    /// The pebbling weights.
    pub cost: PebbleCost,
    /// The parking weights.
    pub park: ParkPrice,
}

impl Point {
    #[doc = "Construct the calibrated PISA-T target cost model for this point."]
    pub fn pisa_model(&self) -> PisaTCostModel {
        PisaTCostModel::from(self.cost).with_park(ParkWeights::from(self.park))
    }
}

/// `e` E_CMOS in [`UNIT`]s, rounded; `what` names it in a refusal.
fn units(e: f64, what: &str) -> Result<u64, String> {
    let u = e / UNIT;
    match u.is_finite() && u >= 0.0 && u < u64::MAX as f64 {
        true => Ok(u.round() as u64),
        false => Err(format!("{what}: {e} E_CMOS is no weight")),
    }
}

/// E_c of each class of [`CLASSES`], in that order, at `eta` and `hi`.
fn per_class(p: &Params, eta: f64, hi: bool) -> Result<[f64; 6], String> {
    let mut e = [0.0; 6];
    for (slot, name) in e.iter_mut().zip(CLASSES) {
        let c: &Cost = p
            .costs
            .iter()
            .find(|c| c.class == name)
            .ok_or(format!("`{}` has no class `{name}`", p.calibration.name))?;
        *slot = per_step(p, c, eta, hi);
    }
    Ok(e)
}

/// The price at every η of `p` and both ends of its range (module doc).
/// Refused: a set that is not CALIBRATED with its gate closed, a missing
/// class, and an `uncompute` that costs other than `forward`.
pub fn points(p: &Params) -> Result<Vec<Point>, String> {
    let c = &p.calibration;
    if !(c.calibrated && c.gate_closed) {
        return Err(format!(
            "`{}` is not CALIBRATED with its gate closed",
            c.name
        ));
    }
    let mut out = Vec::with_capacity(2 * p.eta.0.len());
    for &eta in &p.eta.0 {
        for hi in [false, true] {
            let e = per_class(p, eta, hi)?;
            let w = |k: usize| units(e[k], &format!("class `{}` at eta {eta}", CLASSES[k]));
            let [forward, uncompute, park, memory, control] = [w(0)?, w(1)?, w(3)?, w(4)?, w(5)?];
            if forward != uncompute {
                return Err(format!(
                    "`{}` at eta {eta}: uncompute {uncompute} is not forward {forward}",
                    c.name
                ));
            }
            let bit = units(
                e[2] / WORD_BITS as f64,
                &format!("a burned bit at eta {eta}"),
            )?;
            let cost = PebbleCost {
                op: forward,
                bit,
                memory,
                control,
            };
            out.push(Point {
                eta,
                hi,
                cost,
                park: ParkPrice::uniform(0, park),
            });
        }
    }
    Ok(out)
}

/// [`points`] of the default set (`recant_energy::default_set`, the
/// CALIBRATED `stage2-10MHz`).
pub fn default_points() -> Result<Vec<Point>, String> {
    points(&default_set())
}
