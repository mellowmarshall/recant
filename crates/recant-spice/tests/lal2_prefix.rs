//! The 2LAL prefix bit-slice of issue #20 on the calibrated ASAP7 cards,
//! at the 1 MHz pick of #290 (SRAM 0.60 V, 100 ns ramps), TT 25 °C, with
//! the median #17 wire: it computes every applied input combination (a
//! superset of the reachable ones) within the tolerances, its rail taps
//! accounting for the rail sources (checked in every run); with G2's mux
//! arms swapped (in both its gates), or with G1's reverse gate reading the
//! live `p` instead of its Bennett copy `p″`, it fails.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_prefix -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_chain::{Chain, Kind};
use recant_spice::lal2_chain_jobs::wiring;
use recant_spice::lal2_chain_run::{self as cr, Outcome};
use recant_spice::lal2_prefix::{self as px, PICKS};
use recant_spice::lal2_wire::Quantile;
use recant_spice::ngspice;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self, Cond};

fn bench() -> Bench {
    let mut cache = Cache::open(None).unwrap();
    vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap()
}

fn timing() -> Timing {
    let p = PICKS[1];
    Timing::new(p.vdd, p.ramp)
}

/// The estimated peak memory of a run of the slice (74 waves), bytes:
/// 15% over the largest measured, 307.5 MiB (MSIGaming, 2026-11-08, every
/// ngspice process's `VmHWM` polled every 20 ms: 298.7–307.5 MiB over 3
/// runs). The chain's default of 17 MiB per wave would be 1258 MiB (#342).
const RUN: u64 = 354 << 20;

/// Run the deck of `built` checked against the slice.
fn run(b: &Bench, built: &Chain) -> Outcome {
    let w = wiring(Quantile::Median).unwrap();
    let good = px::chain(&px::waves());
    let body = cr::deck(built, &b.setup.pair, &timing(), Some(&w));
    let pair = &b.setup.pair;
    ngspice::sized(RUN, || {
        cr::run_deck(b.tools(), pair, 25.0, &timing(), (&good, Some(&w)), &body)
    })
    .unwrap()
}

fn edited(f: &dyn Fn(&mut Kind)) -> (Chain, String) {
    let mut c = px::chain(&px::waves());
    let before = format!("{c:?}");
    for s in &mut c.signals {
        f(&mut s.kind);
    }
    assert_ne!(format!("{c:?}"), before);
    (c, String::new())
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn prefix_slice_is_functional_at_the_1mhz_pick() {
    let b = bench();
    let o = run(&b, &px::chain(&px::waves()));
    for (n, u) in &o.units {
        eprintln!(
            "{n}: track {:.4} rule {:.5} energy {:.3e} J used {:.3}",
            u.track,
            u.rule,
            u.energy,
            u.used()
        );
    }
    eprintln!(
        "own {:.3} aJ/op, loads {:.3} aJ, extra {:?}, start {:.4}",
        o.own() / o.cycles as f64 * 1e18,
        o.loads * 1e18,
        o.extra,
        o.start
    );
    assert!(o.functional(), "{o:?}");
    budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn prefix_slice_mutants_fail() {
    let b = bench();
    // G2 a cell with the wrong function: both its gates' mux arms swapped
    let (c, _) = edited(&|k| {
        if let Kind::Stage { fwd, rev, .. } = k
            && fwd.as_slice() == ["pp_", "ggn_", "gg_"]
        {
            fwd.swap(1, 2);
            rev.swap(1, 2);
        }
    });
    let o = run(&b, &c);
    eprintln!("G2 arms swapped: used {:.3}", o.used());
    assert!(
        !o.functional() && o.unit("hh_").unwrap().used() > 1.0,
        "{o:?}"
    );
    // G1's reverse gate reads the live p, not its copy p″
    let (c, _) = edited(&|k| {
        if let Kind::Stage { rev, .. } = k
            && rev.as_slice() == ["pb_", "gn3_", "g3_"]
        {
            rev[0] = "p_".into();
        }
    });
    let o = run(&b, &c);
    eprintln!("Bennett copy missing: used {:.3}", o.used());
    assert!(
        !o.functional() && o.unit("gg_").unwrap().used() > 1.0,
        "{o:?}"
    );
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issues #330, #342).
fn budget_kept() {
    let (made, bad) = ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
