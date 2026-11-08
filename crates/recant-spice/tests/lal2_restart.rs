//! The 2LAL domain stop and restart of issue #301 on the calibrated ASAP7
//! cards, at the 1 MHz pick of #290 (SRAM 0.60 V, 100 ns ramps), TT 25 °C,
//! with the median #17 wire: the chosen sequence (clocks stopped at the low
//! level and restarted phase by phase at their own rising edges, helpers
//! held high through the stop) is functional from the first restarted wave
//! with the pick rule's margin, and costs less than 1% of a clocked cycle
//! above an ideal stop and start; the stopped domain still draws a
//! measured (non-zero) energy through its held helpers. All clocks enabled
//! at one instant, or one phase a cycle early, break the 2LAL rule and
//! fail the checks.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_restart -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run::{self as cr, Outcome};
use recant_spice::lal2_prefix::PICKS;
use recant_spice::lal2_restart::{Plan, account};
use recant_spice::lal2_restart_report::{domain_energy, track_after};
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice;
use recant_spice::s2lal_bench::TRACK_TOL;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self, Cond};
use recant_spice::vdd_flavor_pick::MARGIN;

/// The estimated peak memory of a run of a plan, bytes: 15% over the
/// largest measured, 41.5 MiB (MSIGaming, 2026-11-08, every ngspice
/// process's `VmHWM` polled every 20 ms: 41.3–41.5 MiB over 4 runs).
const RUN: u64 = 48 << 20;

fn run(plan: &Plan) -> Outcome {
    let mut cache = Cache::open(None).unwrap();
    let b =
        vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let p = PICKS[1];
    let t = Timing::new(p.vdd, p.ramp);
    let w = wiring(Quantile::Median).unwrap();
    let chain = plan.chain(&t);
    ngspice::sized(RUN, || {
        cr::run(b.tools(), &b.setup.pair, 25.0, &t, &chain, Some(&w))
    })
    .unwrap()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn the_chosen_restart_is_functional_and_cheap() {
    let (o, r) = (run(&Plan::CHOSEN), run(&Plan::REFERENCE));
    let a = account(&Plan::CHOSEN, &domain_energy(&o), &domain_energy(&r)).unwrap();
    let after = track_after(&o, &Plan::CHOSEN);
    eprintln!("used {:.3}, after {after:.4}, {a:?}", o.used());
    assert!(o.functional() && o.used() <= MARGIN, "{o:?}");
    // the rule reads the domain's own clock rails: on the master clocks it
    // would count the stopped cycles' floating inputs (about 0.011)
    let rule = o.units.iter().map(|u| u.1.rule).fold(0.0, f64::max);
    assert!(rule < 0.005, "rule {rule}");
    assert!(after <= MARGIN * TRACK_TOL);
    // the restart costs under 1% of a clocked cycle above an ideal stop
    // and start, and the stopped domain (helpers held) draws energy
    assert!(a.restart.abs() < 0.01 * a.clocked, "{a:?}");
    assert!(a.stopped > 0.0 && a.stopped < 0.1 * a.clocked, "{a:?}");
    assert!(a.breakeven() < 0.01);
    budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn restarts_that_break_the_rule_fail() {
    // every clock at one instant, and phase 3 a cycle early
    for plan in &Plan::CANDIDATES[3..5] {
        let o = run(plan);
        eprintln!("{}: used {:.3}", plan.label(), o.used());
        assert!(!o.functional() && o.used() > 1.0, "{}", plan.label());
    }
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issues #330, #342).
fn budget_kept() {
    let (made, bad) = ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
