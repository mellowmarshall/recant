//! The 2LAL retention ring of issue #274 on the calibrated ASAP7 cards
//! (SRAM, TT 25 °C, at the #16 retention point: 0.55 V, 100 ns ramps): it
//! holds the written bit with no driver after the write, starting from the
//! other value; with one stage fewer the bit does not return in phase (the
//! timing rule fails at the link), and with the write driver left
//! connected the bit is lost.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_ring -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_ring::{STAGES, WRITE_IN};
use recant_spice::lal2_ring_run::{self as rr, RingOutcome};
use recant_spice::ngspice;
use recant_spice::s2lal_bench::SWING_TOL;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::vdd_flavor::{self, Cond};

/// Cycles after the write in these runs (the full check is the
/// `recant-s2lal --ring` run's).
const HOLD: usize = 4;

fn bench() -> Bench {
    let mut cache = Cache::open(None).unwrap();
    vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap()
}

fn timing() -> Timing {
    Timing::new(0.55, 100e-9)
}

/// The estimated peak memory of a ring run, bytes: 15% over the largest
/// measured, 24.2 MiB (MSIGaming, 2026-11-08, every ngspice process's
/// `VmHWM` polled every 20 ms: 23.5–24.2 MiB over 3 runs).
const RUN: u64 = 28 << 20;

fn run(b: &Bench, stages: usize, body: &str) -> RingOutcome {
    ngspice::sized(RUN, || {
        rr::run_deck(b.tools(), 25.0, &timing(), stages, HOLD, body)
    })
    .unwrap()
}

/// The ring starts holding the old value, is written once and holds the
/// new one in every cycle after the write; the idle write port costs a
/// negligible part of the energy.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn ring_is_written_once_and_holds() {
    let b = bench();
    let body = rr::deck(&b.setup.pair, &timing(), STAGES, 1 + HOLD, false);
    let o = run(&b, STAGES, &body);
    eprintln!("{o:?}\n{:.3} aJ/bit/cycle", o.per_bit_cycle() * 1e18);
    assert!(o.holds(), "{o:?}");
    assert!(
        o.start < SWING_TOL,
        "the operating point did not hold the old value: {o:?}"
    );
    assert!(o.write.net().abs() < 0.01 * o.net(), "{o:?}");
    budget_kept();
}

/// One stage fewer: the bit comes back to the first stage one tick late,
/// so `F_0`'s input falls while `φ_0` falls (observed 2026-11-06: 50% of
/// Vdd off a rail, against 0.004% for the full ring). A one-bit ring
/// still carries its constant value, so the timing rule is what fails.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn ring_one_stage_short_loses_the_bit() {
    let b = bench();
    let n = STAGES - 1;
    let body = rr::deck(&b.setup.pair, &timing(), n, 1 + HOLD, false);
    let o = run(&b, n, &body);
    eprintln!("{o:?}");
    assert!(!o.holds(), "{o:?}");
    budget_kept();
}

/// The write driver left connected (its T-gates kept on): the resting
/// driver pulls the ring's input to 0 and the bit is lost.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn write_driver_left_connected_loses_the_bit() {
    let b = bench();
    let t = timing();
    let body = rr::deck(&b.setup.pair, &t, STAGES, 1 + HOLD, false);
    let on = |name: &str, v: f64| format!("V{name} {name} 0 {v}\n");
    let edited: String = body
        .lines()
        .map(|l| {
            if l.starts_with(&format!("V{WRITE_IN} ")) {
                on(WRITE_IN, t.vdd)
            } else if l.starts_with(&format!("V{WRITE_IN}b ")) {
                on(&format!("{WRITE_IN}b"), 0.0)
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    assert_ne!(edited, body);
    let o = run(&b, STAGES, &edited);
    eprintln!("{o:?}");
    assert!(!o.holds(), "{o:?}");
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issues #330, #342).
fn budget_kept() {
    let (made, bad) = ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
