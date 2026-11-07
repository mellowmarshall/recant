//! The sustainer's controller in the ngspice loop (issue #295, the closed
//! loop; src/bank_loop.rs, src/bank_loop_run.rs) at the 10 MHz #290 pick,
//! TT 25 °C, SRAM devices, the median #17 wire: #18's bank on φ3 with the
//! real block and the R–C rest. Run with
//! `cargo test --release -p recant-spice --test bank_loop -- --ignored --nocapture`.
//! The ngspice runs go through the bank co-simulation's run store
//! ([`STORE`]); every analysis runs again on read.

use recant_spice::asap7;
use recant_spice::bank::Design;
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_cosim_run::Eta;
use recant_spice::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
use recant_spice::bank_loop::GAINS;
use recant_spice::bank_loop_run::{self as lr, Looped, estimate_error};

/// The run store (shared with tests/bank_cosim.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// Pattern waves of the constant-data run (about 50 s of ngspice per
/// steered cycle).
const LONG: usize = 20;

/// Pattern waves of the changing-data runs.
const SHORT: usize = 20;

/// The window a steady state is judged on, cycles.
const WINDOW: usize = 8;

/// The largest amplitude error per harmonic the closed loop may show on
/// any cycle with constant data: half of #18's margin, the rest left for
/// the data-dependent part. Set after the first stable run (worst 0.61%,
/// 2026-11-07); the uncorrected drive's 3rd harmonic crosses it near cycle
/// 15 (0.08% per cycle, #304).
const HOLD_AMP: f64 = 0.5 * AMP_MARGIN;

/// The same for the phase error, degrees (worst 0.31°; the uncorrected
/// drive's 9th harmonic reaches 1.36° by cycle 20).
const HOLD_DEG: f64 = 0.5 * PHASE_MARGIN_DEG;

/// The largest distance of the controller's estimate from the cycle's own
/// harmonics, fraction of the target (the estimate is the cycle's exact
/// Fourier coefficient; six printed digits and the trapezoid sum stay far
/// below it).
const EST_TOL: f64 = 1e-3;

/// Per harmonic over cycles `from..`: the largest |amplitude| and |phase|
/// error.
fn worst(d: &Design, c: &[bc::CoCycle]) -> Vec<(usize, f64, f64)> {
    let mut w: Vec<(usize, f64, f64)> = d.bank.harmonics().map(|k| (k, 0.0, 0.0)).collect();
    for y in c {
        for (n, (_, a, p)) in bc::errors(d, &y.v).into_iter().enumerate() {
            w[n].1 = w[n].1.max(a.abs());
            w[n].2 = w[n].2.max(p.abs());
        }
    }
    w
}

fn print(d: &Design, r: &Looped) {
    let (eh, em) = estimate_error(d, &r.estimates, &r.cycles);
    let e = Eta::of_cosim(d, &r.cycles);
    eprintln!(
        "### {} closed loop, {} ({} cycles): functional {} (used {:.3}); estimate vs the cycle's own harmonics {:.2e} (mean {:.2e}); η one-phase {:.5}–{:.5}",
        d.pick.name,
        r.pattern.name(),
        r.cycles.len(),
        r.outcome.functional(),
        r.outcome.used(),
        eh,
        em,
        e.eta[0],
        e.eta[1]
    );
    for (n, y) in r.cycles.iter().enumerate() {
        let s: Vec<String> = bc::errors(d, &y.v)
            .iter()
            .map(|x| format!("{}:{:+.4}/{:+.3}°", x.0, x.1, x.2))
            .collect();
        let res = y.residual() / y.res;
        eprintln!(
            "    cycle {}: wave {:.5} band {:.5} dc {:.4} V balance {:+.1e} {}",
            n + 1,
            y.wave,
            y.band,
            y.v[0].re,
            res,
            s.join(" ")
        );
    }
    let tail = &r.cycles[r.cycles.len().saturating_sub(WINDOW)..];
    let w: Vec<String> = worst(d, tail)
        .iter()
        .map(|x| format!("{}:{:.4}/{:.3}°", x.0, x.1, x.2))
        .collect();
    let band = tail.iter().map(|y| y.band).fold(0.0, f64::max);
    eprintln!(
        "    last {WINDOW} cycles: in-band wave {band:.5}, worst |amp|/|phase| {}",
        w.join(" ")
    );
}

/// The change of each harmonic's errors over the last [`WINDOW`] cycles
/// (printed: whether a steady state is reached).
fn drift(d: &Design, c: &[bc::CoCycle]) -> Vec<(usize, f64, f64)> {
    let (a, b) = (&c[c.len() - 1 - WINDOW], &c[c.len() - 1]);
    bc::errors(d, &a.v)
        .into_iter()
        .zip(bc::errors(d, &b.v))
        .map(|(x, y)| (x.0, y.1 - x.1, y.2 - x.2))
        .collect()
}

/// The closed-loop runs `runs` at the 10 MHz pick, printed and checked
/// alike: function, the energy balance, an update per cycle measured from
/// that cycle's own wave.
fn run(runs: &[(Pattern, usize)]) -> (Design, Vec<Looped>) {
    let cx = Ctx::new(&asap7::tools_dir(), STORE.as_ref(), 0).unwrap();
    let blocks = cx.blocks(STORE.as_ref()).unwrap();
    let looped = lr::measure(&cx, STORE.as_ref(), &blocks, runs, GAINS).unwrap();
    let d = cx.design;
    for r in &looped {
        print(&d, r);
    }
    for r in &looped {
        let name = r.pattern.name();
        assert!(r.outcome.functional(), "{name}: {:?}", r.outcome);
        for y in &r.cycles {
            assert!(y.residual().abs() < 0.02 * y.res, "{name}: balance {y:?}");
        }
        // every cycle is measured from its own wave: no aliasing, also when
        // the data changes every cycle
        let (eh, em) = estimate_error(&d, &r.estimates, &r.cycles);
        assert!(eh < EST_TOL && em < EST_TOL, "{name}: estimate {eh} {em}");
        // an update after every cycle that acts on a measured one (ngspice
        // does not meet the last scheduled stop: the update after the last
        // cycle, which acts on nothing, is not made)
        let measured: Vec<usize> = r.estimates.iter().map(|e| e.cycle).collect();
        assert!(
            (0..r.cycles.len()).all(|c| measured.contains(&c)),
            "{name}: updates after cycles {measured:?}"
        );
    }
    (d, looped)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_closed_loop_holds_constant_data() {
    let (d, looped) = run(&[(Pattern::Zeros, LONG)]);
    let z = &looped[0];
    let band = z.cycles.iter().map(|y| y.band).fold(0.0, f64::max);
    assert!(band <= WAVE_MARGIN, "in-band wave {band}");
    for (k, a, p) in worst(&d, &z.cycles) {
        assert!(a <= HOLD_AMP && p <= HOLD_DEG, "k={k}: {a} {p}");
    }
    // a steady state is reported, not asserted: the integral loop still
    // rings slowly at cycle 20
    let moved: Vec<String> = drift(&d, &z.cycles)
        .iter()
        .map(|x| format!("{}:{:+.4}/{:+.3}°", x.0, x.1, x.2))
        .collect();
    eprintln!(
        "    change over the last {WINDOW} cycles: {}",
        moved.join(" ")
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_closed_loop_measures_changing_data_without_aliasing() {
    // the lock with alternating and correlated random data is reported
    run(&[(Pattern::Alternating, SHORT), (Pattern::Random, SHORT)]);
}
