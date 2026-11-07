//! The generated 2LAL netlists of issue #37 on the calibrated ASAP7 cards,
//! at the 1 MHz pick of #290 (SRAM 0.60 V, 100 ns ramps), TT 25 °C, with
//! the median #17 wire: the adder's deck over its first 16 vectors
//! computes them, every stage within the tolerances, its forward outputs
//! the R-MIR interpreter's results and its reverse half's outputs the
//! inputs again (each signal is checked against its expected wave, whose
//! values the generator checks against the interpreter first).
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-netlist --test kernels -- --ignored --nocapture`.

use recant_netlist::kernels::ADDER;
use recant_netlist::report::{WIRE, pick, plan, waves};
use recant_netlist::schedule::chain;
use recant_spice::asap7;
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run as cr;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self, Cond};

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn adder_netlist_is_functional_at_the_1mhz_pick() {
    let p = pick();
    let mut cache = Cache::open(None).unwrap();
    let b = vdd_flavor::bench(&asap7::tools_dir(), &mut cache, p.flavor, Cond::TYPICAL).unwrap();
    let pl = plan(&ADDER).unwrap();
    let ch = chain(
        &pl.net,
        &pl.sched,
        &waves(&(ADDER.vectors)(), 0, 16, &pl.sched),
    );
    ch.check().unwrap();
    let t = Timing::new(p.vdd, p.ramp);
    let w = wiring(WIRE).unwrap();
    let o = cr::run(b.tools(), &b.setup.pair, 25.0, &t, &ch, Some(&w)).unwrap();
    for (n, u) in &o.units {
        eprintln!(
            "{n}: track {:.4} rule {:.5} used {:.3}",
            u.track,
            u.rule,
            u.used()
        );
    }
    eprintln!(
        "own {:.1} aJ/cycle, start {:.4}, {} points",
        o.own() / o.cycles as f64 * 1e18,
        o.start,
        o.points
    );
    assert!(o.functional(), "used {:.3}, start {:.4}", o.used(), o.start);
}
