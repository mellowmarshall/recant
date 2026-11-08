//! 2LAL cells and harmonic-synthesized clocks on the calibrated ASAP7 cards
//! (issue #269): 2LAL functional transients over every input combination,
//! the harness against the closed form of an RC driven by the resonator
//! bank, energy conservation under the harmonic clocks for both families
//! (every source in the account, the crowbar included), and the swing that
//! the 2LAL pass PMOS (the device that stands in for boosted gate drive)
//! provides.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2 -- --ignored --nocapture`;
//! `ngspice::run` admits each simulator process by the process's memory
//! and thread budget (`ngspice_budget`).

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self, Deck};
use recant_spice::s2lal_load::Fanout;
use recant_spice::s2lal_reference;
use recant_spice::s2lal_sweep::Bench;

fn bench(flavor: Flavor, fam: Family) -> Bench {
    Bench::load(&asap7::tools_dir(), flavor)
        .expect("bench")
        .of_family(fam)
}

/// (a) Every 2LAL cell over every input combination (one per cycle, twice;
/// 2LAL has no null cycle), 1 ns ramps, buffer load: every output wire at
/// every valid and inactive sample within 3% of its level and within 10% of
/// its expected waveform over the whole run. Observed 2026-11-06: the
/// buffer at LVT 0.7 V within 0.004% at the samples, 0.37% over the run.
fn functional(flavor: Flavor, vdd: f64) {
    let b = bench(flavor, Family::Lal2);
    for cell in Cell::ALL {
        let t = Timing::new(vdd, 1e-9);
        let o = b.run(cell, &t, Fanout::Buffer, false, false).expect("run");
        let tr = o.track.clone().expect("tracking");
        println!(
            "2LAL {} {vdd} V {}: samples {:.4}%, track {:.3}% ({}), {:.3} aJ/op, {} transistors",
            flavor.lib(),
            cell.name(),
            100.0 * o.swing_error,
            100.0 * tr.0,
            tr.1,
            o.per_op() * 1e18,
            o.transistors
        );
        assert!(
            o.functional() && o.tracks(),
            "{} {vdd}: {} / {}",
            cell.name(),
            o.worst,
            tr.1
        );
        assert!(o.per_op() > 0.0 && o.clamps.delivered > 0.0);
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn lal2_functional_lvt_0v5() {
    functional(Flavor::Lvt, 0.5);
    budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn lal2_functional_lvt_0v7() {
    functional(Flavor::Lvt, 0.7);
    budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn lal2_functional_slvt_0v7() {
    functional(Flavor::Slvt, 0.7);
    budget_kept();
}

/// (b) The harness with the harmonic clocks reproduces the closed-form
/// steady-state loss of an RC (τ = 10 ps) driven by the bank, from a ramp
/// of τ to 10⁴ τ, at N = 5 and 11 and with phase and amplitude errors,
/// within 5e-4 of the energy the clock circulates per cycle (`C V²`, the
/// unit of the waveform-loss fraction this slice measures). The closed form
/// sums the bank's harmonics separately from the waveform, so a harmonic
/// missing from the synthesized clock fails here.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn harmonic_harness_matches_the_rc_closed_form() {
    let b = bench(Flavor::Lvt, Family::S2lal);
    let (r, c, v) = (10e3, 1e-15, 0.7);
    let banks = [
        Bank::ideal(5),
        Bank::ideal(11),
        Bank::ideal(11).with_phase(3, 10.0).with_amplitude(5, 5.0),
    ];
    for bank in banks {
        for ramp in [1e-11, 1e-10, 1e-9, 1e-8, 1e-7] {
            let (f, want) =
                s2lal_reference::rc_harmonic(b.tools(), v, r, c, ramp, &bank).expect("rc");
            let err = (f.net() - want) / (c * v * v);
            println!(
                "N={} {:?} ramp {ramp:e}: net {:e} J, closed form {want:e} J ({:+.2}% of the loss, {err:+.2e} of C V²)",
                bank.n,
                bank.phase_deg,
                f.net(),
                100.0 * (f.net() / want - 1.0)
            );
            assert!(err.abs() < 5e-4, "{err}");
        }
    }
    budget_kept();
}

/// (c) Energy conservation under the harmonic clocks (N = 7), for both
/// families: the sources' net energy (the 8 clocks, the 2LAL helper
/// clamps, the data drivers and the supply) equals the energy into every
/// transistor terminal and load within 1e-6 of the net. The S2LAL crowbar
/// runs from the supply through a hold PMOS and a T-gate into a clock, and
/// the 2LAL one from a clock through a clamp to ground: an account that
/// left a source out would not balance. The outputs stay within the swing
/// tolerance, and the clock rails pass the bench's independent check (each
/// clock at `Vdd/2` at its ramp midpoints), which a skewed phase fails.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn energy_is_conserved_with_harmonic_clocks() {
    for fam in Family::ALL {
        let b = bench(Flavor::Lvt, fam);
        for ramp in [2e-10, 2e-9] {
            let t = Timing::new(0.7, ramp).with_shape(Shape::Harmonic(Bank::ideal(7)));
            let o = b
                .run(Cell::Buffer, &t, Fanout::Buffer, true, false)
                .expect("run");
            let dev = o.devices.expect("metered") + o.loads;
            let res = (o.net() - dev) / o.net();
            println!(
                "{} {ramp:e}: sources {:e} J (supply {:e}, clamps {:e}), devices {dev:e} J ({res:+.2e})",
                fam.name(),
                o.net(),
                o.supply.net(),
                o.clamps.net()
            );
            assert!(res.abs() < 1e-6);
            // function under the bank too (and the bench's clock check:
            // every clock crosses Vdd/2 at its ramp midpoints)
            assert!(o.functional(), "{}", o.worst);
        }
    }
    budget_kept();
}

/// (d) The 2LAL pass PMOS (gated by the other symbol's wire) is what lifts
/// the output to the full rail: with every pass PMOS removed from the
/// buffer (NMOS-only pass gates with unboosted gate drive), the active
/// output stops about a threshold below `Vdd` and the functional check
/// fails; with it, it passes.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn lal2_pass_pmos_gives_the_full_swing() {
    let b = bench(Flavor::Lvt, Family::Lal2);
    let t = Timing::new(0.7, 1e-9);
    let s = b.setup.clone();
    let d = s2lal_bench::deck(&s, Cell::Buffer, &t, false, false);
    let full = s2lal_bench::run_deck(b.tools(), &s, Cell::Buffer, &t, &d).expect("run");
    assert!(full.functional(), "{}", full.worst);
    // the pass PMOSes are the PMOS lines on a clock (ph1) terminal
    let kept: Vec<&str> = d
        .text
        .lines()
        .filter(|l| !(l.contains(" pmos_") && l.starts_with('N') && l.contains(" ph1 ")))
        .collect();
    assert_eq!(kept.len() + 2, d.text.lines().count());
    // the static check runs on the netlist, which keeps the PMOSes: only
    // the simulated circuit loses them
    let cut = Deck {
        text: kept.join("\n") + "\n",
        ..d
    };
    let o = s2lal_bench::run_deck(b.tools(), &s, Cell::Buffer, &t, &cut).expect("run");
    println!(
        "with pass PMOS: swing {:.4}; NMOS-only: swing {:.4} ({})",
        full.swing_error, o.swing_error, o.worst
    );
    assert!(!o.functional() && o.swing_error > 0.1);
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issue #330).
fn budget_kept() {
    let (made, bad) = recant_spice::ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
