//! The 7th and 9th harmonics' margins, derived again by #269's method
//! (issue #370, item 1; src/bank_margin.rs): `ΔE/D` of the 2LAL buffer on
//! #18's bank (the plain series to the 9th harmonic) against one
//! resonator's phase and amplitude error, at the 10 and 1 MHz picks'
//! cycles, TT 25 °C, LVT, 0.7 V (#269's bench). Run with
//! `cargo test --release -p recant-spice --test bank_margin -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_margin::{self as bm, AMP_ERRORS, Error, PHASE_ERRORS, RAMPS};
use recant_spice::clocks::Timing;
use recant_spice::lal2_sweep::VDD;

/// The run store (the cell runs' cache).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_seventh_and_ninth_margins_from_the_measured_loss() {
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
        let r = |e: Error| {
            let p = pts
                .iter()
                .find(|p| p.ramp == ramp && p.error == Some(e))
                .unwrap();
            if p.outcome.functional() {
                bm::rise(&pts, ramp, e).unwrap()
            } else {
                f64::INFINITY
            }
        };
        let (cp, ca) = (r(Error::Phase(3, 2.0)), r(Error::Amp(3, 2.0)));
        eprintln!(
            "### {:.0} MHz: ΔE/D of the plain bank {:.4}%; the 3rd harmonic's 2° raises it {:+.4} points, its +2% {:+.4} points (harness ±0.05)",
            1e-6 / t.cycle(),
            100.0 * plain,
            100.0 * cp,
            100.0 * ca
        );
        for k in bm::HARMONICS {
            let ph: Vec<(f64, f64)> = PHASE_ERRORS
                .iter()
                .map(|&e| (e, r(Error::Phase(k, e))))
                .collect();
            let up: Vec<(f64, f64)> = AMP_ERRORS
                .iter()
                .filter(|e| **e > 0.0)
                .map(|&e| (e, r(Error::Amp(k, e))))
                .collect();
            let down: Vec<(f64, f64)> = AMP_ERRORS
                .iter()
                .rev()
                .filter(|e| **e < 0.0)
                .map(|&e| (-e, r(Error::Amp(k, e))))
                .collect();
            let show = |c: &[(f64, f64)]| {
                c.iter()
                    .map(|(e, x)| format!("{e}: {:+.4}", 100.0 * x))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let m = |c: &[(f64, f64)], cost: f64| {
                bm::margin(c, cost).map_or(format!("> {}", c[c.len() - 1].0), |x| format!("{x:.1}"))
            };
            let (wp, wa) = bm::wave_bound(k, rc, WAVE_MARGIN);
            eprintln!(
                "    k={k}: rise (points) phase° {{{}}}; amplitude +% {{{}}}; −% {{{}}}",
                show(&ph),
                show(&up),
                show(&down)
            );
            eprintln!(
                "    k={k}: margin at the cost of the 3rd's 2°: phase {}°, amplitude +{}% / −{}%; the wave margin alone: phase {}°, amplitude {:.0}%",
                m(&ph, cp),
                m(&up, cp),
                m(&down, cp),
                wp.map_or("none".into(), |x| format!("{x:.1}")),
                wa
            );
        }
    }
}
