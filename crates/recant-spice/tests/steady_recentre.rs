//! #510's single-error and mixed-wave figures on steady cycles (issue
//! #517, item 4): the old-window tests (`tests/bank_recentre.rs`) named a
//! conclusion that the steady window contradicts. Here the same errors
//! (`LOWERING`, #510's 4 "energy-lowering" single errors) on the steady
//! window at `tick/3200` ([`recant_spice::cell_steady`]) on the picks'
//! own `SRAM` device: their rise over nominal, and which wave (the rail or
//! the gate drives) carries it. Run with
//! `cargo test --release -p recant-spice --test steady_recentre -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_step::{Step, pick_bench};
use recant_spice::cell_steady;
use recant_spice::clocks::Timing;
use recant_spice::lal2_sweep::CELL;
use recant_spice::steady_margins::{self as sm, points, timing};
use std::path::Path;

const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const FINE: Step = Step::trap(3200);

/// #510's 4 single errors that lowered the old window's energy.
const LOWERING: [Error; 4] = [
    Error::Phase(7, 20.0),
    Error::Amp(3, 5.0),
    Error::Phase(5, -5.0),
    Error::Amp(9, 50.0),
];

const PICKS: [(&str, f64, f64); 2] = [
    ("10 MHz, SRAM 0.70 V", 0.70, RAMPS[0]),
    ("1 MHz, SRAM 0.60 V", 0.60, RAMPS[1]),
];

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn single_errors_and_their_wave_on_steady_cycles() {
    let b = pick_bench(&asap7::tools_dir(), Path::new(COSIM)).unwrap();
    for (label, vdd, ramp) in PICKS {
        let mut jobs = vec![(ramp, None), (ramp, Some(Error::None))];
        jobs.extend(LOWERING.map(|e| (ramp, Some(e))));
        let pts = points(&sm::measure(&b, (vdd, true), Path::new(STORE), &jobs, FINE).unwrap());
        let base = &pts[0].outcome;
        let d = base.power_clock().delivered / base.ops as f64;
        eprintln!("### {label}, steady window, tick/3200 (pt of D over nominal)");
        // the mixed decks: (rail, gates) = (error, nominal), (nominal, error)
        let nom = timing(vdd, (ramp, Some(Error::None)));
        let net = |r: &Timing, g: &Timing| {
            let s = cell_steady::measure(&b, (CELL, true), Path::new(STORE), (r, g), FINE).unwrap();
            assert!(s.conserved(1e-6), "not conserved");
            s.per_op()
        };
        let n0 = net(&nom, &nom);
        let pick = usize::from(vdd < 0.65);
        for (n, e) in LOWERING.into_iter().enumerate() {
            let t = timing(vdd, (ramp, Some(e)));
            let rise = bm::rise(&pts, ramp, e).unwrap();
            let (rail, gates) = (net(&t, &nom) - n0, net(&nom, &t) - n0);
            eprintln!(
                "  {e:?}: rise {:+.4} pt; rail alone {:+.4} pt; gate drives alone {:+.4} pt",
                100.0 * rise,
                100.0 * rail / d,
                100.0 * gates / d
            );
            let got = [100.0 * rise, 100.0 * rail / d, 100.0 * gates / d];
            let want = sm::SINGLE[pick][n];
            assert!(
                got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 6e-5),
                "{label} {e:?}: {got:?}"
            );
        }
    }
}
