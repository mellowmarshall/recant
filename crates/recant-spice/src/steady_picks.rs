//! #274's datapath picks on steady cycles (issue #517, item 2).
//!
//! #274 re-checked the #16 pick rule ([`crate::vdd_flavor_pick`]: every
//! datapath cell within `50 %` of the bench tolerances at the 15 corner ×
//! temperature pairs, and within the plain tolerances one swept supply
//! step lower; the lowest buffer energy per operation at TT 25 °C) with the
//! harmonic banks in place of the trapezoid, on the old window (the second
//! pass, which ends with the run: [`crate::bank_steady`]). Here the same
//! rule runs on the steady window ([`crate::cell_steady`]) for the plain
//! `N = 9` bank ([`bank`]) and the `SRAM` candidates ([`candidates`]) at both
//! ramps of the bank's picks ([`RAMPS`]). The rule itself is #274's code
//! ([`crate::vdd_flavor_pick::best`], [`crate::vdd_flavor_harmonic::verdict`])
//! on the steady runs.

use crate::clocks::Shape;
use crate::harmonic::Bank;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_pick::{self as pick, DATAPATH_CELLS, MARGIN, Pick};
use crate::vdd_flavor_results::Results;

/// The ramps, `1 MHz` first (the frequency where #274's rule moved the
/// pick): cycles of `1 µs` and `100 ns`.
pub const RAMPS: [f64; 2] = [100e-9, 10e-9];

/// The candidates' supplies at `ramp`, V: each pick and its nearest
/// rivals by #274's ranking (run notes, the choices of 21:38 and 22:02).
/// `10 MHz`: `0.65` (#274's bank pick) and `0.70` (the code's pick, #290);
/// `1 MHz`: `0.55` (fails with the bank in #274) and `0.60` (the pick;
/// `0.65` cannot win while `0.60` passes: the buffer's energy rises with
/// the supply).
pub fn candidates(ramp: f64) -> &'static [f64] {
    if ramp < 50e-9 {
        &[0.65, 0.70]
    } else {
        &[0.55, 0.60]
    }
}

/// The supplies run at `ramp`: the candidates and the droop step of the
/// lowest, lowest first.
pub fn supplies(ramp: f64) -> Vec<f64> {
    let c = candidates(ramp);
    let mut v: Vec<f64> = pick::below(c[0])
        .into_iter()
        .chain(c.iter().copied())
        .collect();
    v.dedup();
    v
}

/// The bank of #274's `1 MHz` pick: the plain series of order 9.
pub fn bank() -> Bank {
    crate::vdd_flavor_candidates::harmonic_banks()[0]
}

/// `10 MHz` or `1 MHz` for a ramp of [`RAMPS`].
pub fn mhz(ramp: f64) -> String {
    format!("{} MHz", (0.1 / (ramp * 1e6)).round())
}

/// The rule's verdict on one candidate, with its worst runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// `yes`, `no` or `incomplete` (#274's words).
    pub verdict: &'static str,
    /// The largest margin used at the point (limit [`MARGIN`]).
    pub point: f64,
    /// The largest margin used one step lower (limit `1`).
    pub droop: f64,
    /// The run of the larger share of its limit: cell, condition, supply.
    pub binding: String,
}

/// The largest used of the datapath cells at `vdd` with `shape`, and where.
fn worst(r: &Results, shape: &Shape, vdd: f64, ramp: f64) -> (f64, String) {
    let t = pick::clocks(vdd, ramp, shape);
    let mut w = (0.0, String::from("—"));
    for &cell in &DATAPATH_CELLS {
        for c in Cond::all() {
            let u = pick::used(r.run_with(cell, crate::asap7::Flavor::Sram, c, &t));
            if u > w.0 {
                w = (u, format!("{} {} {vdd:.2} V", cell.name(), c.label()));
            }
        }
    }
    w
}

/// The rule's verdict on `SRAM` at `vdd` with `shape` at `ramp`.
pub fn verdict(r: &Results, shape: &Shape, vdd: f64, ramp: f64) -> Verdict {
    let p = Pick {
        flavor: crate::asap7::Flavor::Sram,
        vdd,
        energy: 0.0,
    };
    let at = worst(r, shape, vdd, ramp);
    let lo = pick::below(vdd).map_or((f64::INFINITY, "—".into()), |v| worst(r, shape, v, ramp));
    let binding = if at.0 / MARGIN >= lo.0 {
        at.1.clone()
    } else {
        lo.1.clone()
    };
    Verdict {
        verdict: crate::vdd_flavor_harmonic::verdict(r, shape, &p, ramp),
        point: at.0,
        droop: lo.0,
        binding,
    }
}

/// The rule's pick ([`pick::best`]): the eligible point with the lowest
/// buffer energy per operation at TT 25 °C.
pub fn pick(r: &Results, shape: &Shape, ramp: f64) -> Option<Pick> {
    pick::best(r, shape, &DATAPATH_CELLS, ramp)
}

/// #274's search: the first candidate in the trapezoid's order that passes
/// with the bank (the `SRAM` candidates' trapezoid buffer energy rises
/// with the supply at both ramps: `tests/steady_picks.rs`).
pub fn search(r: &Results, shape: &Shape, ramp: f64) -> Option<f64> {
    candidates(ramp)
        .iter()
        .copied()
        .find(|&v| verdict(r, shape, v, ramp).verdict == "yes")
}

/// Whether verdict `v` passes firmly (load-bearing under owner's #274 / #586
/// decision, #663 / #665): `"yes"` and strictly below `95 %`
/// ([`crate::bank_margins::FIRM`]) of both the point limit ([`MARGIN`]) and
/// the droop limit (`1.0`), excluding the closed `5 %` [`near_limit`] band
/// around each limit.
///
/// Rejects `10 MHz SRAM 0.65 V` (`droop = 0.974`, within `5 %` of `1.0`,
/// fragile/non-load-bearing) while accepting `10 MHz SRAM 0.70 V` (`0.196` /
/// `0.387`) and `1 MHz SRAM 0.60 V` (`0.187` / `0.437`).
pub fn is_firm(v: &Verdict) -> bool {
    let firm = crate::bank_margins::FIRM;
    v.verdict == "yes"
        && v.point >= 0.0
        && v.droop >= 0.0
        && v.point < MARGIN * firm
        && v.droop < firm
}

/// Owner-adopted load-bearing search (#274 / #586 / #663): the first candidate
/// in [`candidates`] whose [`verdict`] satisfies [`is_firm`]. At `10 MHz`,
/// skips fragile `SRAM 0.65 V` (`droop = 0.974`) and selects `SRAM 0.70 V`.
pub fn firm_search(r: &Results, shape: &Shape, ramp: f64) -> Option<f64> {
    candidates(ramp)
        .iter()
        .copied()
        .find(|&v| is_firm(&verdict(r, shape, v, ramp)))
}

/// The rule on the steady window (`tests/steady_picks.rs`, `tick/400`;
/// the largest margin used at the point and at its droop step, fractions
/// of the tolerances): `(ramp, supply, point, droop)`. The droop steps'
/// binding runs give the same figures at `tick/3200` (`0.974`, `1.094`).
pub const STEADY: [(f64, f64, f64, f64); 4] = [
    (100e-9, 0.55, 0.437, 1.094),
    (100e-9, 0.60, 0.187, 0.437),
    (10e-9, 0.65, 0.387, 0.974),
    (10e-9, 0.70, 0.196, 0.387),
];

/// The buffer's energy per operation at TT 25 °C, steady window, aJ, per
/// row of [`STEADY`]: with the bank at `tick/3200`, the trapezoid at
/// `tick/3200`, the bank at `tick/1600`.
pub const BUFFER_AJ: [[f64; 3]; 4] = [
    [3.0438, 3.0551, 3.0500],
    [3.9608, 3.9518, 3.9687],
    [0.8000, 0.7731, 0.8064],
    [0.8985, 0.8600, 0.9063],
];

/// The buffer's energy per operation at TT 25 °C, `tick/400`, aJ, on this
/// host's card at #274's two table points (`1 MHz` `SRAM 0.55 V`, `10 MHz`
/// `SRAM 0.65 V`): the bank on the old window, the trapezoid on the old
/// window, the bank on the steady window (`tests/steady_picks.rs`). #274's
/// table (its card): `3.85` / `3.06` aJ and `2.03` / `0.77` aJ.
pub const OLD_POINT: [[f64; 3]; 2] = [[3.8534, 3.0551, 3.0931], [2.0260, 0.7731, 0.8549]];

/// Whether a margin used `u` sits within the closed `5 %` band around its
/// positive `limit` (`[FIRM * limit, (2 - FIRM) * limit]`, rule R2 (c) of the
/// run notes; avoids IEEE-754 subtraction drift at `0.95 * limit`).
pub fn near_limit(u: f64, limit: f64) -> bool {
    let firm = crate::bank_margins::FIRM;
    limit > 0.0 && u >= limit * firm && u <= limit * (2.0 - firm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asap7::Flavor;
    use crate::clocks::Timing;
    use crate::vdd_flavor_results::Run;

    fn run(cell: crate::s2lal::Cell, c: Cond, t: Timing, window: f64) -> Run {
        Run {
            cell,
            flavor: Flavor::Sram,
            cond: c,
            timing: t,
            outcome: Some(crate::s2lal_bench::Outcome {
                ops: 2,
                phases: vec![crate::energy::Flow::default(); 8],
                data: Default::default(),
                supply: Default::default(),
                clamps: Default::default(),
                swing_error: 0.0,
                worst: String::new(),
                track: Some((window, String::new())),
                devices: None,
                loads: 0.0,
                transistors: 0,
                points: 0,
            }),
            window: Some(window),
            rule: None,
            error: None,
        }
    }

    /// Every cell at every condition of `vdd` at `ramp` with the window's
    /// tracking `w` (fraction of `Vdd`).
    fn fill(r: &mut Results, vdd: f64, ramp: f64, w: f64) {
        let t = pick::clocks(vdd, ramp, &Shape::Harmonic(bank()));
        for &cell in &DATAPATH_CELLS {
            for c in Cond::all() {
                r.runs.push(run(cell, c, t, w));
            }
        }
    }

    #[test]
    fn the_steady_figures_keep_the_picks_and_10_mhz_sits_near_its_limit() {
        let v: Vec<f64> = STEADY
            .iter()
            .flat_map(|x| [x.0 * 1e7, x.1, x.2, x.3])
            .collect();
        let e: Vec<f64> = BUFFER_AJ.iter().flatten().copied().collect();
        let near = |a: (f64, f64, usize), b: (f64, f64, usize)| {
            (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-8 && a.2 == b.2
        };
        let g = crate::steady_margins::sums;
        assert!(near(g(&v), (8.799, 64.769, 16)), "{:?}", g(&v));
        assert!(near(g(&e), (26.0745, 126.0814, 12)), "{:?}", g(&e));
        // 1 MHz: 0.55 V fails at its droop step, 0.60 V passes firmly: the pick.
        // 10 MHz: 0.65 V passes raw at 0.974 droop (fragile, non-load-bearing),
        // while 0.70 V passes firmly (sole load-bearing 10 MHz pick, #274 / #586 / #663).
        let ok = |r: &(f64, f64, f64, f64)| r.2 <= MARGIN && r.3 <= 1.0;
        assert_eq!(STEADY.map(|r| ok(&r)), [false, true, true, true]);
        let firm = STEADY.map(|r| {
            is_firm(&Verdict {
                verdict: if ok(&r) { "yes" } else { "no" },
                point: r.2,
                droop: r.3,
                binding: String::new(),
            })
        });
        assert_eq!(firm, [false, true, false, true]);
        // 10 MHz: 0.65 V wins by 0.0985 aJ (step error 0.0014 aJ), but its
        // droop step sits within 5 % of the limit (rule R2 (c))
        let m = |n: usize| BUFFER_AJ[3][n] - BUFFER_AJ[2][n];
        assert!((m(0) - 0.0985).abs() < 1e-9 && (m(0) - m(2)).abs() < 0.0015);
        assert!(near_limit(STEADY[2].3, 1.0) && !near_limit(STEADY[0].3, 1.0));
        // the old window on this card: the bank adds +0.80 / +1.25 aJ; the
        // steady window +0.04 / +0.08 aJ (tick/400)
        let o: Vec<f64> = OLD_POINT.iter().flatten().copied().collect();
        assert!(near(g(&o), (13.6556, 36.3418, 6)), "{:?}", g(&o));
        let adds = OLD_POINT.map(|p| (p[0] - p[1], p[2] - p[1]));
        assert!(adds.iter().all(|a| a.0 > 0.79 && a.1 < 0.09), "{adds:?}");
    }

    #[test]
    fn the_candidates_and_their_droop_steps() {
        assert_eq!(supplies(RAMPS[0]), vec![0.50, 0.55, 0.60]);
        assert_eq!(supplies(RAMPS[1]), vec![0.60, 0.65, 0.70]);
        assert_eq!(
            (mhz(RAMPS[0]), mhz(RAMPS[1])),
            ("1 MHz".into(), "10 MHz".into())
        );
        assert!(bank().is_ideal() && bank().n == 9);
        // within 5 % of a limit, either side (closed band [0.95, 1.05] * limit)
        assert!(near_limit(0.524, 0.5) && near_limit(0.951, 1.0) && near_limit(1.049, 1.0));
        assert!(near_limit(0.5 * 0.95, 0.5) && near_limit(0.5 * 1.05, 0.5));
        assert!(near_limit(0.95, 1.0) && near_limit(1.05, 1.0));
        assert!(!near_limit(0.474, 0.5) && !near_limit(1.051, 1.0));
    }

    #[test]
    fn a_candidate_passes_with_margin_and_its_droop_step_plainly() {
        let ramp = RAMPS[0];
        let mut r = Results::default();
        // 0.55 V: 40 % of the tracking tolerance; 0.50 V (its droop): 110 %
        fill(&mut r, 0.55, ramp, 0.04);
        fill(&mut r, 0.50, ramp, 0.11);
        fill(&mut r, 0.60, ramp, 0.03);
        let h = Shape::Harmonic(bank());
        let v = verdict(&r, &h, 0.55, ramp);
        assert_eq!(v.verdict, "no");
        assert!(
            (v.point - 0.4).abs() < 1e-12 && (v.droop - 1.1).abs() < 1e-12,
            "{v:?}"
        );
        assert!(v.binding.contains("0.50 V"), "{}", v.binding);
        let w = verdict(&r, &h, 0.60, ramp);
        assert_eq!(w.verdict, "yes");
        assert!(
            w.binding.contains("0.55 V") || w.binding.contains("0.60 V"),
            "{}",
            w.binding
        );
        // the search takes the first candidate that passes: 0.60
        assert_eq!(search(&r, &h, ramp), Some(0.60));
        // an incomplete candidate is passed over: 0.55 without its droop runs
        let mut part = Results::default();
        fill(&mut part, 0.55, ramp, 0.04);
        fill(&mut part, 0.60, ramp, 0.03);
        assert_eq!(verdict(&part, &h, 0.55, ramp).verdict, "incomplete");
        assert_eq!(search(&part, &h, ramp), Some(0.60));
        // a missing run is incomplete, not a fail
        assert_eq!(
            verdict(&Results::default(), &h, 0.60, ramp).verdict,
            "incomplete"
        );
    }

    #[test]
    fn firm_search_skips_fragile_10_mhz_065v_and_picks_070v() {
        let ramp = RAMPS[1]; // 10 MHz
        let mut r = Results::default();
        // Tracking tolerance is 0.10 of Vdd, so window = 0.0974 -> used = 0.974 (fragile droop)
        fill(&mut r, 0.60, ramp, 0.0974);
        fill(&mut r, 0.65, ramp, 0.0387);
        fill(&mut r, 0.70, ramp, 0.0196);
        let h = Shape::Harmonic(bank());
        let v65 = verdict(&r, &h, 0.65, ramp);
        let v70 = verdict(&r, &h, 0.70, ramp);
        assert_eq!(v65.verdict, "yes");
        assert!(!is_firm(&v65), "0.65 V at 0.974 droop must not be firm");
        assert!(is_firm(&v70), "0.70 V at 0.196/0.387 must be firm");
        assert_eq!(search(&r, &h, ramp), Some(0.65));
        assert_eq!(firm_search(&r, &h, ramp), Some(0.70));

        // Pin the strict < 95 % exclusion boundary: equality on either margin
        // rejects the pick; strictly below 95 % on both accepts. Also reject
        // out-of-range, negative, and non-finite hand-built verdicts.
        assert!(is_firm(&Verdict {
            verdict: "yes",
            point: MARGIN * 0.9499,
            droop: 0.9499,
            binding: String::new(),
        }));
        assert!(!is_firm(&Verdict {
            verdict: "yes",
            point: MARGIN * 0.95,
            droop: 0.5,
            binding: String::new(),
        }));
        assert!(!is_firm(&Verdict {
            verdict: "yes",
            point: 0.1,
            droop: 0.95,
            binding: String::new(),
        }));
        assert!(!is_firm(&Verdict {
            verdict: "yes",
            point: MARGIN * 0.95,
            droop: 0.95,
            binding: String::new(),
        }));
        assert!(!is_firm(&Verdict {
            verdict: "yes",
            point: 0.1,
            droop: 1.2,
            binding: String::new(),
        }));
        assert!(!is_firm(&Verdict {
            verdict: "yes",
            point: -0.1,
            droop: 0.5,
            binding: String::new(),
        }));
        assert!(!is_firm(&Verdict {
            verdict: "yes",
            point: 0.1,
            droop: f64::NAN,
            binding: String::new(),
        }));
    }
}
