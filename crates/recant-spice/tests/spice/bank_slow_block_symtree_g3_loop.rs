//! Issue #774 Gate 3, Step 0 (no ngspice): the slow loop's closed-loop
//! replay ([`rp::closed`]) back-tested on Gate 2's plant and checked on
//! Gate 3's pre-registered plant, both over 200 seeds.
//!
//! - Gate 2's plant: per rail a static `dV0(0)` ([`G2_DV0`], read from
//!   its stored strobes by the cached test) and its `G_dc` ([`G_DC_G2`]).
//!   The closed loop is judged on Gate 2's outcome statistically (a
//!   recorded base is not a back-test: at its own seed it replays the
//!   run whatever `G_dc`): no seed holds 8/8, none holds φ2, φ4 or φ5,
//!   at least 90 % hold φ0, φ1, φ6 and φ7, and at least 7 of 8 rails
//!   held (most seeds) or not as in Gate 2, by cycle 1,535.
//! - Gate 3's plant: every rail [`G_DC_G3`]. A static `dV0(0)` of `0` or
//!   `±0.04 mV` holds 8/8 by cycle 1,023 on at least 98 % of 200 seeds;
//!   one of `±0.20 mV` on none (the line can fail).
//! - Step 1.5's sensitivity pins (issue #774): at Gate 3's `G_dc`,
//!   `±0.05 mV` (the GO line) and the mixed-sign [`MIXED`] hold 8/8 on at
//!   least 98 %, `±0.10 mV` (the cliff) strictly between 5 % and 85 %; at
//!   1.5× `G_dc` ([`G_DC_G3_HIGH`]) the shares at `0`, `±0.04`, `±0.05 mV`
//!   and [`MIXED`] are measured and pinned; Step 1's GO rule fails below
//!   95 % there.
use crate::bank_slow_block::{LAW, LOOP};
use crate::bank_slow_block_symtree_g2_rule::held_by;
use crate::bank_slow_block_symtree_g3_go::{
    BY, G2_HELD, MC_SHARE, MC_SHARE_HIGH, Step1, design, step1_go,
};
use recant_meter::Unit;
use recant_spice::bank::Design;
use recant_spice::bank_g3_replay::{self as rp, G_DC_G3, G_DC_G3_HIGH};
use recant_spice::bank_slow::{STROBES, strobe};
use recant_spice::clocks::TICKS;

/// Gate 2's cycles.
pub(crate) const G2_CYCLES: usize = 1536;

/// The unit of Gate 2's per-rail `G_dc`, S (#754's forensic fit).
const G_UNIT: f64 = 0.1772e-3;

/// Gate 2's DC conductance per rail, S: #754's per-rail fit, in units
/// of [`G_UNIT`] (`0` on φ0 and φ7: a pure capacitor there).
pub(crate) const G_DC_G2: [f64; TICKS] = [
    0.0,
    2.0 * G_UNIT,
    5.0 * G_UNIT,
    7.0 * G_UNIT,
    6.0 * G_UNIT,
    4.0 * G_UNIT,
    G_UNIT,
    0.0,
];

/// Gate 2's `dV0(0)` per rail, V: the stored strobes' mean error over
/// its steady cycles `8 .. 16` ([`strobe_dv0`]; pinned, checked by
/// `gate3_step0_cached_gate2_replay`).
pub(crate) const G2_DV0: [f64; TICKS] = [
    -0.00030650027804937803,
    -0.00048093772677333224,
    -0.0005604231872618302,
    0.00023713904912039436,
    0.000726958301637242,
    0.0009471140117836914,
    0.00037216705613288704,
    -0.000659504014609999,
];

/// The seeds of each statistical check.
const SEEDS: u64 = 200;

/// A rail's strobes' mean error over cycles `w`, V.
pub(crate) fn strobe_dv0(d: &Design, v: &[[f64; STROBES]], w: std::ops::Range<usize>) -> f64 {
    let n = (w.len() * STROBES) as f64;
    let e = |c: usize| (0..STROBES).map(move |j| v[c][j] - d.target_at(strobe(c, j)));
    w.flat_map(e).sum::<f64>() / n
}

/// Gate 2's closed-loop back-test (module notes): over 200 seeds, the
/// share with 8/8 by 1,535, per rail its share, and the rails whose
/// majority outcome is Gate 2's. Panics on a miss.
pub(crate) fn gate2_back_test(d: &Design, tau: f64) -> (f64, Vec<f64>, usize) {
    let by = G2_CYCLES - 1;
    let gs = (&G2_DV0[..], &G_DC_G2[..]);
    recant_meter::charge(Unit::Sweep, SEEDS * TICKS as u64);
    let (all, each) = rp::static_share(d, (&LOOP, &LAW), tau, gs, (0..SEEDS, by));
    let pct: Vec<f64> = each.iter().map(|x| (1000.0 * x).round() / 10.0).collect();
    let agree = |p: usize| (each[p] >= 0.5) == G2_HELD[p].is_some();
    let matched = (0..TICKS).filter(|p| agree(*p)).count();
    eprintln!(
        "### Gate 2 closed-loop back-test ({SEEDS} seeds, by {by}): 8/8 {:.1} %, per rail % {pct:?}, {matched}/8 rails as Gate 2",
        100.0 * all
    );
    assert_eq!(all, 0.0, "Gate 2 held no 8/8");
    for p in [2, 4, 5] {
        assert_eq!(each[p], 0.0, "φ{p} never held in Gate 2");
    }
    for p in [0, 1, 6, 7] {
        assert!(each[p] >= 0.9, "φ{p}: {}", each[p]);
    }
    assert!(matched >= 7, "{matched}/8 rails as Gate 2");
    (all, each, matched)
}

/// The closed-loop holds of a static plant `dv0[p]` off target per rail
/// with Gate 3's conductances, at `seed` over 1,024 cycles.
pub(crate) fn gate3_holds(d: &Design, tau: f64, dv0: &[f64], seed: u64) -> Vec<Option<usize>> {
    recant_meter::charge(Unit::Sweep, dv0.len() as u64);
    rp::static_holds(d, (&LOOP, &LAW), tau, (dv0, &G_DC_G3), (BY + 1, seed))
}

/// Over seeds `0 .. 200`, [`gate3_holds`]'s share of 8/8 by [`BY`] and
/// per rail.
pub(crate) fn gate3_share(d: &Design, tau: f64, dv0: &[f64]) -> (f64, Vec<f64>) {
    gate3_share_at(d, tau, dv0, &G_DC_G3)
}

/// [`gate3_share`] at the conductances `g` (S) per rail.
pub(crate) fn gate3_share_at(d: &Design, tau: f64, dv0: &[f64], g: &[f64]) -> (f64, Vec<f64>) {
    recant_meter::charge(Unit::Sweep, SEEDS * dv0.len() as u64);
    rp::static_share(d, (&LOOP, &LAW), tau, (dv0, g), (0..SEEDS, BY))
}

/// Step 1.5's mixed-sign `dV0(0)` per rail, V.
pub(crate) const MIXED: [f64; TICKS] = [
    0.04e-3, -0.04e-3, 0.04e-3, -0.04e-3, -0.04e-3, 0.04e-3, -0.04e-3, 0.04e-3,
];

#[test]
fn gate3_step0_g_dc_zero_rail_is_a_capacitor() {
    let (d, tau) = design();
    assert_eq!((G_DC_G2[0], G_DC_G2[7]), (0.0, 0.0));
    // φ7's Gate 2 plant: G_dc 0 from −0.66 mV, held at cycle 511
    let b = rp::Base::fixed(&d, rp::offset(&d, G2_DV0[7], G2_CYCLES));
    let p = rp::RailPlant::new(&d, tau, G_DC_G2[7]);
    let r = rp::closed(&d, (&LOOP, &LAW), tau, (&b, &p), (7, 0));
    eprintln!("### φ7 G_dc 0 from −0.66 mV, seed 0: held {:?}", r.held);
    assert_eq!(r.held, Some(511), "{r:?}");
}

#[test]
fn gate3_step0_closed_loop_seed0_smoke() {
    let (d, tau) = design();
    for (name, dv, expect_all) in [
        ("0", [0.0; TICKS], true),
        ("+0.04", [0.04e-3; TICKS], true),
        ("mixed ±0.04", MIXED, true),
        ("+0.20", [0.20e-3; TICKS], false),
    ] {
        let held = gate3_holds(&d, tau, &dv, 0);
        if expect_all {
            assert_eq!(held_by(&held, BY), TICKS, "{name}: {held:?}");
        } else {
            assert_eq!(held_by(&held, BY), 0, "{name}: {held:?}");
        }
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_gate3_step0_closed_loop_gate2_back_test() {
    let _budget = recant_meter_budgets::budget!();
    let (d, tau) = design();
    gate2_back_test(&d, tau);
}

#[test]
#[ignore = "tier2"]
fn tier2_gate3_step0_closed_loop_gate3_falsifiable() {
    let _budget = recant_meter_budgets::budget!();
    let (d, tau) = design();
    for dv in [0.0, 0.04e-3, -0.04e-3, 0.20e-3, -0.20e-3] {
        let held = gate3_holds(&d, tau, &[dv; TICKS], 0);
        let (all, each) = gate3_share(&d, tau, &[dv; TICKS]);
        eprintln!(
            "### Gate 3 closed loop, dV0(0) {:+.2} mV: seed 0 {held:?} ({}/8 by {BY}); {SEEDS} seeds 8/8 {:.1} %, per rail {each:?}",
            dv * 1e3,
            held_by(&held, BY),
            100.0 * all
        );
        if dv.abs() <= 0.04e-3 {
            assert_eq!(held_by(&held, BY), 8, "{dv:e}: {held:?}");
            assert!(all >= MC_SHARE, "{dv:e}: {all}");
        } else {
            assert_eq!(all, 0.0, "{dv:e}: the line can fail");
        }
    }
}

/// Step 1.5's sweep: `dV0(0)` per rail (V), and the seeds of 200 with
/// 8/8 held by [`BY`] at 1.0× and 1.5× `G_dc` (measured, pinned).
const SWEEP: [(&str, f64, (u32, u32)); 7] = [
    ("0", 0.0, (200, 200)),
    ("+0.04", 0.04e-3, (199, 200)),
    ("-0.04", -0.04e-3, (200, 196)),
    ("+0.05", 0.05e-3, (199, 191)),
    ("-0.05", -0.05e-3, (200, 192)),
    ("+0.10", 0.10e-3, (110, 27)),
    ("-0.10", -0.10e-3, (117, 29)),
];

#[test]
#[ignore = "tier2"]
fn tier2_gate3_step1_5_sensitivity_pins() {
    let _budget = recant_meter_budgets::budget!();
    let (d, tau) = design();
    let mut cases: Vec<(&str, [f64; TICKS], (u32, u32))> = SWEEP
        .iter()
        .map(|(n, v, k)| (*n, [*v; TICKS], *k))
        .collect();
    cases.push(("mixed ±0.04", MIXED, (200, 196)));
    for (name, dv, (k_lo, k_hi)) in cases {
        let (lo, _) = gate3_share(&d, tau, &dv);
        let (hi, each) = gate3_share_at(&d, tau, &dv, &G_DC_G3_HIGH);
        eprintln!(
            "### Step 1.5 {name} mV: 1.0× G_dc {:.1} %, 1.5× G_dc {:.1} % (per rail {each:?})",
            100.0 * lo,
            100.0 * hi
        );
        let n = |x: f64| (x * SEEDS as f64).round() as u32;
        assert_eq!((n(lo), n(hi)), (k_lo, k_hi), "{name}: pinned");
        if dv.iter().all(|v| v.abs() <= 0.05e-3) {
            assert!(lo >= MC_SHARE, "{name}: {lo}");
            assert!(hi >= MC_SHARE_HIGH, "{name} at 1.5×: {hi}");
        } else {
            assert!(lo > 0.05 && lo < 0.85, "{name}: the cliff, {lo}");
        }
    }
}

#[test]
fn gate3_step1_5_go_reads_the_high_g_dc_forecast() {
    let ok = Step1 {
        dv0: vec![0.01e-3; TICKS],
        eta: (0.98, 0.99),
        held: vec![Some(511); TICKS],
        mc: 1.0,
        mc_high: MC_SHARE_HIGH,
        budget: true,
        logic: [true; 3],
        wall: 1500.0,
    };
    assert!(step1_go(&ok).is_empty(), "{:?}", step1_go(&ok));
    let f = step1_go(&Step1 {
        mc_high: 0.945,
        ..ok
    });
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(f[0].starts_with("1.5× G_dc: 94.5 %"), "{f:?}");
}
