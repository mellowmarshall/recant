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
use recant_spice::bank_cosim_run::{COSIM_WAVES, Eta, measure};
use recant_spice::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
use recant_spice::bank_loop::GAINS;
use recant_spice::bank_loop_run::{self as lr, Looped, estimate_error};
use recant_spice::ngspice_budget as budget;

/// The run store (shared with tests/bank_cosim.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// Pattern waves of each closed-loop run (about 50 s of ngspice per
/// steered cycle).
const WAVES: usize = 20;

/// The window a steady state is judged on, cycles.
const WINDOW: usize = 8;

/// The largest distance of the controller's estimate from the cycle's own
/// harmonics, fraction of the target (the estimate is the cycle's exact
/// Fourier coefficient; six printed digits and the trapezoid sum stay far
/// below it).
const EST_TOL: f64 = 1e-3;

/// Per harmonic over the cycles `c`: the largest |amplitude| and |phase|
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

fn print(d: &Design, r: &Looped, open: Option<&Eta>) {
    let (eh, em) = estimate_error(d, &r.estimates, &r.cycles);
    let e = lr::eta(d, &r.cycles);
    eprintln!(
        "### {} closed loop, {} ({} cycles): functional {} (used {:.3}); estimate vs the cycle's own harmonics {:.2e} (mean {:.2e})",
        d.pick.name,
        r.pattern.name(),
        r.cycles.len(),
        r.outcome.functional(),
        r.outcome.used(),
        eh,
        em
    );
    eprintln!(
        "    η one-phase with #18's controller at one update per cycle ({:.1} pJ per cycle): {:.4}–{:.4}",
        lr::controller(d) * 1e12,
        e.eta[0],
        e.eta[1]
    );
    if let Some(o) = open {
        let b = lr::budget(d, &r.cycles, o);
        eprintln!(
            "    open loop, same pattern (6 cycles, #18's controller every 4096 cycles): η {:.5}–{:.5}; the per-update controller energy for the closed loop to reach it [arithmetic from the measured sums]: {:.4}–{:.4} pJ (driver efficiency 0.5–0.8)",
            o.eta[0],
            o.eta[1],
            b[0] * 1e12,
            b[1] * 1e12
        );
        eprintln!(
            "    #18's controller per update over that budget: {:.0}–{:.0} times",
            lr::controller(d) / b[1],
            lr::controller(d) / b[0]
        );
    }
    // the cycles out of each of #18's margins, and out of any
    let out = |f: &dyn Fn(&bc::CoCycle) -> bool| -> Vec<usize> {
        (0..r.cycles.len())
            .filter(|&n| f(&r.cycles[n]))
            .map(|n| n + 1)
            .collect()
    };
    let band = out(&|y| y.band > WAVE_MARGIN);
    let any = out(&|y| {
        y.band > WAVE_MARGIN
            || bc::errors(d, &y.v)
                .iter()
                .any(|x| x.1.abs() > AMP_MARGIN || x.2.abs() > PHASE_MARGIN_DEG)
    });
    let per: Vec<String> = d
        .bank
        .harmonics()
        .map(|k| {
            let c = out(&|y| {
                bc::errors(d, &y.v)
                    .iter()
                    .any(|x| x.0 == k && (x.1.abs() > AMP_MARGIN || x.2.abs() > PHASE_MARGIN_DEG))
            });
            format!("k={k} {:?}", c)
        })
        .collect();
    eprintln!(
        "    cycles out of #18's margins: any {} of {} {:?}; in-band wave {:?}; {}",
        any.len(),
        r.cycles.len(),
        any,
        band,
        per.join("; ")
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
    // the open-loop one-phase co-sims of tests/bank_cosim.rs, for the
    // controller budget, run with the closed loop (the runs share the
    // co-simulation's ngspice pool)
    let opened = [Pattern::Zeros, Pattern::Random];
    let cosims: Vec<(Pattern, bool)> = opened.iter().map(|&p| (p, false)).collect();
    // the runs this test makes (the other test in this process makes its own)
    let ledger = budget::Ledger::default();
    let (looped, open) = std::thread::scope(|s| {
        let open = s.spawn(recant_meter::carry(|| {
            budget::recording(&ledger, || {
                measure(&asap7::tools_dir(), STORE.as_ref(), 0, &cosims, COSIM_WAVES)
            })
        }));
        let (blocks, looped) = budget::recording(&ledger, || {
            let blocks = cx.blocks(STORE.as_ref()).unwrap();
            let looped = lr::measure(&cx, STORE.as_ref(), &blocks, runs, GAINS);
            (blocks, looped)
        });
        drop(blocks);
        (
            looped.unwrap(),
            open.join().expect("the open loop").unwrap(),
        )
    });
    let d = cx.design;
    for r in &looped {
        let o = open.cosims.iter().find(|c| c.pattern == r.pattern);
        print(&d, r, o.map(|c| Eta::of_cosim(&d, &c.cycles)).as_ref());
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
    // every run this test made stays within the peak memory it was
    // admitted by, and above half of it (else the measurement, or the
    // estimate, is off)
    let (peaks, bad) = budget::check(&ledger);
    for p in peaks {
        let mib = |b: u64| b as f64 / (1 << 20) as f64;
        eprintln!(
            "    peak {}: {:.0} MiB of {:.0} MiB",
            p.key,
            mib(p.measured),
            mib(p.estimate)
        );
    }
    assert!(bad.is_empty(), "{bad:?}");
    (d, looped)
}

/// #18's margins on every cycle of `r`: the in-band wave error and every
/// harmonic's amplitude and phase.
fn assert_margins(d: &Design, r: &Looped) {
    let name = r.pattern.name();
    let band = r.cycles.iter().map(|y| y.band).fold(0.0, f64::max);
    assert!(band <= WAVE_MARGIN, "{name}: in-band wave {band}");
    for (k, a, p) in worst(d, &r.cycles) {
        assert!(
            a <= AMP_MARGIN && p <= PHASE_MARGIN_DEG,
            "{name} k={k}: {a} {p}"
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_closed_loop_holds_constant_data() {
    let (d, looped) = run(&[(Pattern::Zeros, WAVES)]);
    let z = &looped[0];
    assert_margins(&d, z);
    // the error does not grow: the in-band wave error at the last cycle is
    // not above the first measured cycle's (the uncorrected drive's grows)
    let (first, last) = (z.cycles[0].band, z.cycles[z.cycles.len() - 1].band);
    assert!(last <= first, "in-band wave grows: {first} -> {last}");
    // stability is not shown: 20 cycles are less than one period of the
    // integral term's slow ring; the change is reported
    let moved: Vec<String> = drift(&d, &z.cycles)
        .iter()
        .map(|x| format!("{}:{:+.4}/{:+.3}°", x.0, x.1, x.2))
        .collect();
    eprintln!(
        "    in-band wave first {first:.5}, last {last:.5}; change over the last {WINDOW} cycles: {}",
        moved.join(" ")
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_closed_loop_measures_changing_data_without_aliasing() {
    // alternating data holds #18's margins; correlated random data is
    // reported (it does not)
    let (d, looped) = run(&[(Pattern::Alternating, WAVES), (Pattern::Random, WAVES)]);
    assert_margins(&d, &looped[0]);
}
