//! S2LAL cells on the calibrated ASAP7 cards (issue #88): functional
//! transients, the energy harness against a closed form, energy
//! conservation, the adiabatic signature, the conventional reference and
//! the deck sanity checks.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test s2lal -- --ignored --nocapture`;
//! no test-thread flag is needed, because `ngspice::run` itself admits
//! each simulator process by the process's memory and thread budget
//! (`ngspice_budget`).

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_bench::{self, Deck, SWING_TOL};
use recant_spice::s2lal_load::Fanout;
use recant_spice::s2lal_sweep::{Bench, RAMPS};
use recant_spice::{s2lal_fit, s2lal_leakage, s2lal_reference};

fn bench(flavor: Flavor) -> Bench {
    Bench::load(&asap7::tools_dir(), flavor).expect("bench")
}

/// (a) Every cell, every input combination (one per cycle, twice), with and
/// without a null cycle after each combination, at every supply of the
/// sweep, LVT and SLVT, 1 ns ramps: every output rail at every valid and
/// inactive sample of every cycle within [`SWING_TOL`] (3%) of its level,
/// and within `TRACK_TOL` (10%) of its expected waveform sampled 8 times per
/// tick over the whole run (one test per flavor and supply, so each stays
/// short). Observed 2026-11-02: at most 0.04% at the samples and 3.7% over
/// the run (CSWAP, LVT 0.5 V).
fn functional(flavor: Flavor, vdd: f64) {
    let b = bench(flavor);
    for cell in Cell::ALL {
        for null in [false, true] {
            let t = Timing::new(vdd, 1e-9);
            let o = b.run(cell, &t, Fanout::Buffer, false, null).expect("run");
            let tr = o.track.clone().expect("tracking");
            println!(
                "{} {vdd} V {} null {null}: samples {:.4}%, track {:.3}% ({}), {:.3} aJ/op",
                flavor.lib(),
                cell.name(),
                100.0 * o.swing_error,
                100.0 * tr.0,
                tr.1,
                o.per_op() * 1e18
            );
            assert!(
                o.functional() && o.tracks(),
                "{} {vdd}: {} / {}",
                cell.name(),
                o.worst,
                tr.1
            );
            assert!(o.per_op() > 0.0);
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn functional_lvt_0v5() {
    functional(Flavor::Lvt, 0.5);
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn functional_lvt_0v6() {
    functional(Flavor::Lvt, 0.6);
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn functional_lvt_0v7() {
    functional(Flavor::Lvt, 0.7);
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn functional_slvt_0v5() {
    functional(Flavor::Slvt, 0.5);
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn functional_slvt_0v6() {
    functional(Flavor::Slvt, 0.6);
    recant_spice::ngspice::assert_budget_kept();
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn functional_slvt_0v7() {
    functional(Flavor::Slvt, 0.7);
    recant_spice::ngspice::assert_budget_kept();
}

/// (b) The harness reproduces the closed-form RC ramp loss `2E` per cycle
/// within 0.5% from `T = 0.1 τ` to `1000 τ` (observed 2026-11-02: within
/// 0.07%), and the delivered and returned energies `½CV² ± E` within 0.1%
/// where `½CV² − E` is at least 10% of `½CV²`.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn energy_harness_matches_the_rc_closed_form() {
    let b = bench(Flavor::Lvt);
    let (r, c, v) = (10e3, 1e-15, 0.7);
    let half = 0.5 * c * v * v;
    for ramp in [1e-12, 1e-11, 1e-10, 1e-9, 1e-8] {
        let (f, e) = s2lal_reference::rc(b.tools(), v, r, c, ramp).expect("rc");
        let err = f.net() / (2.0 * e) - 1.0;
        println!(
            "ramp {ramp:e}: net {:e} J, 2E {:e} J ({:+.4}%)",
            f.net(),
            2.0 * e,
            100.0 * err
        );
        assert!(err.abs() < 5e-3);
        assert!((f.delivered / (half + e) - 1.0).abs() < 1e-3);
        if half - e > 0.1 * half {
            assert!((f.returned / (half - e) - 1.0).abs() < 1e-3);
        }
    }
    recant_spice::ngspice::assert_budget_kept();
}

/// (c) Energy conservation: the sources' net energy over the window equals
/// the energy into every transistor terminal plus the (metered) load
/// capacitors, within 1e-6 of the net (observed 2026-11-02: under 1e-11), for
/// the buffer, the AND and the latch at short, middle and long ramps. Both
/// sides use the same rule on the same points, so this checks the
/// bookkeeping (every source and terminal, signs, window) and the
/// simulator's current balance, not the integration error (see (b)).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn energy_is_conserved() {
    let b = bench(Flavor::Lvt);
    for cell in [Cell::Buffer, Cell::And, Cell::Latch] {
        for ramp in [20e-12, 200e-12, 2e-9] {
            let o = b
                .run(cell, &Timing::new(0.7, ramp), Fanout::Buffer, true, false)
                .expect("run");
            let dev = o.devices.expect("metered") + o.loads;
            let res = (o.net() - dev) / o.net();
            println!(
                "{} {ramp:e}: sources {:e} J, devices {dev:e} J ({res:+.2e})",
                cell.name(),
                o.net()
            );
            assert!(res.abs() < 1e-6);
        }
    }
    recant_spice::ngspice::assert_budget_kept();
}

/// (d) The adiabatic signature on the buffer (LVT and SLVT, 0.7 V) over the
/// sweep's ramps, with the leakage measured at DC: the log-log slope of the
/// leakage-subtracted energy over the adiabatic range is within −1 ± 0.15;
/// the measured leakage explains the 5 ns energy within 15%; the measured
/// minimum is interior, with the energy falling to it and rising past it;
/// and at 10 ps the energy per operation is within a factor 3 of the
/// conventional inverter's at the same load (3 gates, α = 1).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn adiabatic_signature() {
    for flavor in [Flavor::Lvt, Flavor::Slvt] {
        let b = bench(flavor);
        let e: Vec<f64> = RAMPS
            .iter()
            .map(|&r| {
                b.run(
                    Cell::Buffer,
                    &Timing::new(0.7, r),
                    Fanout::Buffer,
                    false,
                    false,
                )
                .expect("run")
                .per_op()
            })
            .collect();
        let leak = s2lal_leakage::cell(b.tools(), &b.setup, Cell::Buffer, 0.7).expect("leak");
        let f = s2lal_fit::fit(&RAMPS, &e, leak.power).expect("fit");
        let cmos = b.cmos(0.7, RAMPS[0], 3).expect("cmos");
        let last = RAMPS.len() - 1;
        let share = leak.per_cycle(Timing::new(0.7, RAMPS[last]).cycle()) / e[last];
        println!(
            "{}: E/op {:?} aJ; P_leak {:.1} pW (share at 5 ns {share:.3}); slope {:?} over {}; \
A {:?}, C {:?}; model min {:?}, measured min {:?}; CMOS {:.2} aJ",
            flavor.lib(),
            e.iter()
                .map(|x| (x * 1e21).round() / 1e3)
                .collect::<Vec<_>>(),
            leak.power * 1e12,
            f.slope,
            f.slope_points,
            f.ac.map(|x| x.a),
            f.ac.map(|x| x.c),
            f.model_min,
            f.measured_min,
            cmos.per_cycle * 1e18
        );
        let slope = f.slope.expect("slope");
        println!("slope {slope:.3} over {} points", f.slope_points);
        assert!(
            f.slope_points >= 2 && (slope + 1.0).abs() < 0.15,
            "slope {slope}"
        );
        assert!((share - 1.0).abs() < 0.15, "leak share {share}");
        let min = (0..e.len()).min_by(|&i, &j| e[i].total_cmp(&e[j])).unwrap();
        assert!(min > 0 && min < e.len() - 1, "no interior minimum");
        assert!(
            e[min..].windows(2).all(|w| w[1] > w[0]),
            "not rising past the minimum"
        );
        assert!(
            e[..=min].windows(2).all(|w| w[1] < w[0]),
            "not falling to the minimum"
        );
        let ratio = e[0] / cmos.per_cycle;
        assert!(ratio > 1.0 / 3.0 && ratio < 3.0, "ratio {ratio}");
    }
    recant_spice::ngspice::assert_budget_kept();
}

/// (e) The conventional inverter switches full swing at fan-out 1 (2 gates)
/// and at the buffer load (3 gates), and its energy per cycle is at least
/// the analytic `C_L V²` and under twice it (the rest is its own drain
/// capacitance, short-circuit current and leakage).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn conventional_reference() {
    let b = bench(Flavor::Lvt);
    for (vdd, gates) in [(0.5, 2), (0.7, 2), (0.5, 3), (0.7, 3)] {
        let c = b.cmos(vdd, 100e-12, gates).expect("cmos");
        let analytic = gates as f64 * b.setup.gate_cap * vdd * vdd;
        println!(
            "{vdd} V: {:e} J/cycle, C_L V² {analytic:e} J, swing {:.4}",
            c.per_cycle, c.swing_error
        );
        assert!(c.swing_error < SWING_TOL);
        assert!(c.per_cycle > analytic && c.per_cycle < 2.0 * analytic);
    }
    recant_spice::ngspice::assert_budget_kept();
}

/// (f) The ω + 3ω sinusoidal clocks drive the buffer correctly at 1 ns.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn sinusoidal_clock_option() {
    let b = bench(Flavor::Lvt);
    let t = Timing::new(0.7, 1e-9).with_shape(Shape::FlatTopSine);
    let o = b
        .run(Cell::Buffer, &t, Fanout::Buffer, false, false)
        .expect("run");
    println!(
        "sine: {:e} J/op, swing {:.4} ({})",
        o.per_op(),
        o.swing_error,
        o.worst
    );
    assert!(o.functional() && o.per_op() > 0.0);
    recant_spice::ngspice::assert_budget_kept();
}

/// (g) The checks reject broken decks: a T-gate device removed (the output
/// stops following its clock), a PMOS replaced by an NMOS, a clock source
/// at the wrong level, a latch without its reverse stage, a glitch between
/// the sample times (seen only by the tracking check), and a waveform
/// missing a column. (Missing hold networks and internal-node ties are
/// caught before simulation by the switch-graph check, unit-tested in
/// `s2lal_static`.)
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn checks_reject_broken_decks() {
    let b = bench(Flavor::Lvt);
    let t = Timing::new(0.7, 1e-9);
    let (s, tools) = (&b.setup, b.tools());
    let good = s2lal_bench::deck(s, Cell::Buffer, &t, false, false);
    let run = |d: &Deck, text: String| {
        let d = Deck { text, ..d.clone() };
        s2lal_bench::run_deck(tools, s, Cell::Buffer, &t, &d)
    };
    let o = run(&good, good.text.clone()).expect("good deck");
    assert!(o.functional() && o.tracks());
    let edit = |from: &str, to: &str| {
        assert!(good.text.contains(from), "{from}");
        good.text.replacen(from, to, 1)
    };
    // N0/N1: the active-high T-gate of symbol 0 (ph1 to q0h on a0)
    let no_tg =
        edit("N0 ph1 a0h q0h 0 ", "* N0 ph1 a0h q0h 0 ").replacen("N1 ph1 a0c q0h vdd", "* N1", 1);
    let o = run(&good, no_tg).expect("runs");
    println!("no T-gate: {}", o.worst);
    assert!(!o.functional() && o.worst.starts_with("q0h"));
    match run(
        &good,
        edit("N3 vdd a0h q0c vdd pmos_lvt", "N3 vdd a0h q0c vdd nmos_lvt"),
    ) {
        Ok(o) => {
            println!("wrong device: {}", o.worst);
            assert!(!o.functional());
        }
        Err(e) => println!("wrong device: run rejected: {e}"),
    }
    // φ̂_2 at 90% of its level, through a controlled source
    let low_clock =
        edit("Vph2 ph2 0 PWL(", "Vph2 ph2x 0 PWL(") + "Ediv ph2 0 ph2x 0 0.9\nRdiv ph2x 0 1e9\n";
    let e = run(&good, low_clock).unwrap_err();
    println!("low clock: {e}");
    assert!(e.contains("clock ph2"));
    // q1h (inactive in cycle 2, A = 0) pulled towards 0.7 V through a 10 kΩ
    // switch closed only in ticks 1.5–1.95 of cycle 2, away from every
    // sample time
    let (tick, c0) = (t.tick(), 2.0 * t.cycle());
    let g = [(1.5, 0.0), (1.51, 1.0), (1.94, 1.0), (1.95, 0.0)];
    let pwl: Vec<String> = g
        .iter()
        .map(|(k, v)| format!("{:e} {v}", c0 + k * tick))
        .collect();
    let glitch = format!(
        "{}Vgc gc 0 PWL(0 0 {})\nVg g 0 0.7\nSg g q1h gc 0 swg\n.model swg sw vt=0.5 vh=0 ron=10k roff=1e15\n",
        good.text,
        pwl.join(" ")
    );
    let o = run(&good, glitch).expect("runs");
    let tr = o.track.clone().expect("tracking");
    println!(
        "glitch: samples {:.4}, track {:.4} ({})",
        o.swing_error, tr.0, tr.1
    );
    assert!(o.functional() && !o.tracks() && tr.1.starts_with("q1h"));
    // the latch without its reverse stage's enable on symbol 0 (devices
    // N16..N19): S_1 floats high after F's enable turns off, and the tick-7
    // sample (after R would have pulled it to 0) sees it
    let latch = s2lal_bench::deck(s, Cell::Latch, &t, false, false);
    let mut no_r = latch.text.clone();
    for k in 16..20 {
        let at = no_r.find(&format!("\nN{k} ")).expect("device line") + 1;
        no_r.insert_str(at, "* ");
    }
    let d = Deck {
        text: no_r,
        ..latch.clone()
    };
    let o = s2lal_bench::run_deck(tools, s, Cell::Latch, &t, &d).expect("runs");
    println!("latch without R: {}", o.worst);
    assert!(!o.functional() && o.worst.starts_with("q0"));
    let renamed = good
        .text
        .replace("Cq1c q1c 0", "Cq1c q1x 0")
        .replace(" q1c ", " q1x ");
    let e = run(&good, renamed).unwrap_err();
    println!("missing node: {e}");
    assert!(e.contains("q1c"));
    recant_spice::ngspice::assert_budget_kept();
}
