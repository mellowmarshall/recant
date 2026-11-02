//! INVx1 of the ASAP7 7.5-track library, simulated with ngspice and BSIM-CMG
//! 111, against the ASAP7 Liberty characterization (issue #14).
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default `/data/Dev/recant-tools`). Run with
//! `cargo test --release -p recant-spice --test asap7_invx1 -- --ignored --nocapture`.

use recant_spice::asap7::{self, Case, Flavor};
use recant_spice::{calibration, card, compare};

/// The LVT TT shifts, fitted to that case's leakage only (see `calibration`).
const SHIFT: (f64, f64) = (
    calibration::LVT_TT[0].dvtshift,
    calibration::LVT_TT[1].dvtshift,
);

fn pct(sim: f64, lib: f64) -> f64 {
    100.0 * (sim / lib - 1.0)
}

/// Run one case with [`SHIFT`] on all 49 delay-table points; print it;
/// check that every delay and transition is within `delay_tol` percent of
/// the Liberty value (or within [`compare::FLOOR_PS`]), and the two leakage
/// values within `leak_tol` percent.
fn check(flavor: Flavor, corner: &str, delay_tol: f64, leak_tol: f64) {
    let case = Case::load(&asap7::tools_dir(), flavor, corner).expect("case");
    let points = case.points(SHIFT, 0..=6).expect("delays");
    let l = case.leakage(SHIFT).expect("leakage");
    let c = case.conditions;
    println!(
        "{} {corner} ({} V, {} C): leakage {:+.1}% {:+.1}%",
        flavor.lib(),
        c.vdd,
        c.temp,
        pct(l.sim_in_low, l.lib_in_low),
        pct(l.sim_in_high, l.lib_in_high)
    );
    for (k, q) in compare::QUANTITIES.iter().enumerate() {
        let s = compare::stats(&points, k);
        println!(
            "  {q:<16} mean {:+.2}% mean|e| {:.2}% max|e| {:.2}% (over 1 ps: {:.2}%)",
            s.mean, s.mean_abs, s.max_abs, s.max_abs_over_floor
        );
        assert!(
            s.max_abs_over_floor <= delay_tol,
            "{} {corner} {q}: error {:.2}% over {delay_tol}%",
            flavor.lib(),
            s.max_abs_over_floor
        );
    }
    for (sim, lib) in [(l.sim_in_low, l.lib_in_low), (l.sim_in_high, l.lib_in_high)] {
        assert!(
            pct(sim, lib).abs() <= leak_tol,
            "{} {corner}: leakage {sim:.2} pW vs {lib:.2} pW",
            flavor.lib()
        );
    }
}

// The tolerances below are the maxima observed on 2026-11-02 (ngspice 45.2,
// BSIM-CMG 111.2.1, gmin 1e-18, Liberty driver waveforms) plus a margin;
// they guard against regressions, and the PR records the measured values.

/// The calibration case. Its leakage was fitted (observed +0.2% / +0.0%), so
/// the 1% bound only checks that the fit is reproduced; its delays were not
/// fitted (observed 3.1%).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn lvt_tt() {
    check(Flavor::Lvt, "TT", 4.0, 1.0);
}

/// The LVT TT shifts carried unchanged to every other flavor and corner:
/// delays observed within 4.5%, leakage within 7.2%, except RVT FF with the
/// input high (−13.6%; that case's own PMOS fit is −9.7 mV, not −6.2 mV).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn other_flavors_and_corners() {
    for corner in ["TT", "FF", "SS"] {
        for flavor in Flavor::ALL {
            match (flavor, corner) {
                (Flavor::Lvt, "TT") => {}
                (Flavor::Sram, "FF" | "SS") => {} // no SRAM Liberty at these corners
                (Flavor::Rvt, "FF") => check(flavor, corner, 6.0, 15.0),
                _ => check(flavor, corner, 6.0, 8.0),
            }
        }
    }
}

/// The TT cards convert to the eight ASAP7 device models, each a BSIM-CMG
/// OSDI card with its type and the card's parameters (values from
/// `7nm_TT_160803.pm`). On 2026-11-02 the output was also byte-identical to
/// the original (Python) converter's output (#14).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn tt_cards_convert() {
    let t = asap7::tools_dir();
    let params =
        std::fs::read_to_string(t.join("src/va/bsimcmg_parameters.include")).expect("params");
    let cards =
        std::fs::read_to_string(t.join("src/asap7-models/7nm_TT_160803.pm")).expect("cards");
    let conv = card::convert(&card::declared_params(&params), &cards);
    let dropped: Vec<&str> = conv.dropped.iter().map(String::as_str).collect();
    assert_eq!(dropped, ["capmod", "coremod", "etaqm", "nseg", "version"]);
    let heads: Vec<&str> = conv
        .lib
        .lines()
        .filter(|l| l.starts_with(".model "))
        .collect();
    assert_eq!(
        heads,
        [
            ".model nmos_lvt bsimcmg_va type=1",
            ".model nmos_rvt bsimcmg_va type=1",
            ".model nmos_slvt bsimcmg_va type=1",
            ".model nmos_sram bsimcmg_va type=1",
            ".model pmos_lvt bsimcmg_va type=-1",
            ".model pmos_rvt bsimcmg_va type=-1",
            ".model pmos_slvt bsimcmg_va type=-1",
            ".model pmos_sram bsimcmg_va type=-1",
        ]
    );
    let nmos_lvt = &conv.lib
        [conv.lib.find(".model nmos_lvt").unwrap()..conv.lib.find(".model nmos_rvt").unwrap()];
    for p in [
        "+ phig=4.307",
        "+ u0=0.0283",
        "+ eot=1e-009",
        "+ igcmod=1",
        "+ dvtshift=0",
    ] {
        assert!(nmos_lvt.lines().any(|l| l == p), "{p} missing");
    }
    assert!(!conv.lib.contains("level="));
}
