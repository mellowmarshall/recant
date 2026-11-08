//! The harmonic margins derived again by #269's method (issue #370, item
//! 1; src/bank_margin.rs): `ΔE/D` of the 2LAL buffer on #18's bank (the
//! plain series to the 9th harmonic) against one resonator's phase or
//! amplitude error (3rd, 5th, 7th, 9th; both signs), against the even
//! harmonics a real block puts on a rail, and against two errors at once,
//! at the 10 and 1 MHz picks' cycles, TT 25 °C, LVT, 0.7 V (#269's bench).
//! Run with
//! `cargo test --release -p recant-spice --test bank_margin -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_margin::{self as bm, AMP_ERRORS, BOTH, Error, PHASE_ERRORS, Point, RAMPS};
use recant_spice::clocks::Timing;
use recant_spice::lal2_sweep::VDD;

/// The run store (the cell runs' cache).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

/// The rise of `ΔE/D` of `e` at `ramp`: unbounded if the cell fails.
fn rise(pts: &[Point], ramp: f64, e: Error) -> f64 {
    let p = pts
        .iter()
        .find(|p| p.ramp == ramp && p.error == Some(e))
        .unwrap();
    if p.outcome.functional() {
        bm::rise(pts, ramp, e).unwrap()
    } else {
        f64::INFINITY
    }
}

/// The curve of errors `errs` with sign `sign` (by |error|, ascending).
fn curve(errs: &[f64], sign: f64, f: &dyn Fn(f64) -> f64) -> Vec<(f64, f64)> {
    let mut c: Vec<(f64, f64)> = errs
        .iter()
        .filter(|e| **e * sign > 0.0)
        .map(|&e| (e.abs(), f(e)))
        .collect();
    c.sort_by(|a, b| a.0.total_cmp(&b.0));
    c
}

fn show(c: &[(f64, f64)]) -> String {
    c.iter()
        .map(|(e, x)| format!("{e}: {:+.4}", 100.0 * x))
        .collect::<Vec<_>>()
        .join(", ")
}

fn margin(c: &[(f64, f64)], cost: f64) -> String {
    bm::margin(c, cost).map_or(format!("> {}", c[c.len() - 1].0), |x| format!("{x:.1}"))
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_harmonic_margins_from_the_measured_loss() {
    let pts = bm::measure(&asap7::tools_dir(), STORE.as_ref(), &RAMPS).unwrap();
    // a run that breaks the cell's function is past every margin (its
    // rise counts as unbounded); the plain bank and the trapezoid hold it
    for p in &pts {
        if !p.outcome.functional() {
            eprintln!(
                "not functional: {:.0} MHz {:?} (swing error {:.4})",
                1e-6 / Timing::new(VDD, p.ramp).cycle(),
                p.error,
                p.outcome.swing_error
            );
        }
        if matches!(p.error, None | Some(Error::None)) {
            assert!(p.outcome.functional(), "{:e} {:?}", p.ramp, p.error);
        }
    }
    for ramp in RAMPS {
        let t = Timing::new(VDD, ramp);
        let rc = t.ramp / t.cycle();
        let plain = pts
            .iter()
            .find(|p| p.ramp == ramp && p.error == Some(Error::None))
            .and_then(|p| bm::loss(&pts, p))
            .unwrap();
        let r = |e: Error| rise(&pts, ramp, e);
        let cost = r(Error::Phase(3, 2.0));
        eprintln!(
            "### {:.0} MHz: ΔE/D of the plain bank {:.4}%; the 3rd harmonic's +2° raises it {:+.4} points (the cost), −2° {:+.4}, +2% {:+.4}, −2% {:+.4} (harness ±0.05)",
            1e-6 / t.cycle(),
            100.0 * plain,
            100.0 * cost,
            100.0 * r(Error::Phase(3, -2.0)),
            100.0 * r(Error::Amp(3, 2.0)),
            100.0 * r(Error::Amp(3, -2.0))
        );
        for k in bm::HARMONICS {
            let ph = |s: f64| curve(&PHASE_ERRORS, s, &|e| r(Error::Phase(k, e)));
            let am = |s: f64| curve(&AMP_ERRORS, s, &|e| r(Error::Amp(k, e)));
            let (wp, wa) = bm::wave_bound(k, rc, WAVE_MARGIN);
            eprintln!(
                "    k={k}: rise (points) phase +° {{{}}}; −° {{{}}}; amplitude +% {{{}}}; −% {{{}}}",
                show(&ph(1.0)),
                show(&ph(-1.0)),
                show(&am(1.0)),
                show(&am(-1.0))
            );
            eprintln!(
                "    k={k}: margin at the cost: phase +{}° / −{}°, amplitude +{}% / −{}%; the wave margin alone: phase {}°, amplitude {:.0}%",
                margin(&ph(1.0), cost),
                margin(&ph(-1.0), cost),
                margin(&am(1.0), cost),
                margin(&am(-1.0), cost),
                wp.map_or("none".into(), |x| format!("{x:.1}")),
                wa
            );
        }
        // the even harmonics a real block puts on a rail
        for e in bm::evens() {
            let amp: Vec<String> = e
                .amp
                .iter()
                .map(|a| format!("{:.2}", a * VDD * 1e3))
                .collect();
            eprintln!(
                "    even harmonics 2/4/6 at {} mV, phases {:.0}/{:.0}/{:.0}°: rise {:+.4} points ({:.2} of the cost)",
                amp.join("/"),
                e.phase[0].to_degrees(),
                e.phase[1].to_degrees(),
                e.phase[2].to_degrees(),
                100.0 * r(Error::Even(e)),
                r(Error::Even(e)) / cost
            );
        }
        // two errors at once against their single costs
        let one = |k: usize, e: f64| {
            let c = curve(&PHASE_ERRORS, 1.0, &|x| r(Error::Phase(k, x)));
            let (lo, hi) = c
                .windows(2)
                .find(|w| w[0].0 <= e && e <= w[1].0)
                .map(|w| (w[0], w[1]))
                .unwrap();
            lo.1 + (e - lo.0) / (hi.0 - lo.0) * (hi.1 - lo.1)
        };
        let sum: f64 = BOTH.iter().map(|&(k, e)| one(k, e)).sum();
        eprintln!(
            "    7th at +11° and 9th at +36° at once: rise {:+.4} points; the single rises (interpolated) add to {:+.4}",
            100.0 * r(Error::Phases(&BOTH)),
            100.0 * sum
        );
    }
}
