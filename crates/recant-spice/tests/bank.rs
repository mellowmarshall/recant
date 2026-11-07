//! The bank's exact time steps against ngspice (issue #18, slice 3;
//! src/bank_spice.rs): both picks, a constant data load, from the same
//! steady-state start. Run with
//! `cargo test --release -p recant-spice --test bank -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Design, Load, PICKS, QModel};
use recant_spice::bank_lock::SUSTAINER;
use recant_spice::bank_sim::{Plan, run};
use recant_spice::bank_spice::{POINTS, deck, read};
use recant_spice::bank_trace::Stage;
use recant_spice::ngspice;
use std::f64::consts::PI;

const CYCLES: usize = 20;
const WINDOW: usize = 10;
/// Our steps per cycle, and ngspice's (finer: its trapezoidal steps warp
/// a resonator's frequency by about (ωh)²/12, which at 512 steps detunes
/// the 9th harmonic by many bandwidths).
const STEPS: usize = 640;
const SPICE_STEPS: usize = 8192;

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn bank_steps_match_ngspice() {
    let t = asap7::tools_dir();
    let (bin, lib) = (
        t.join("prefix/usr/bin/ngspice"),
        t.join("prefix/usr/share/ngspice"),
    );
    let stage = Stage::of_data().expect("stage");
    let load = Load {
        c: C_REF,
        tau: stage.tau,
    };
    let none = Load {
        c: 0.0,
        tau: stage.tau,
    };
    for pick in PICKS {
        let d = Design::new(pick, (load, none), QModel::Equal);
        let out = ngspice::run(&bin, &lib, &deck(&d, load, CYCLES, WINDOW, SPICE_STEPS))
            .expect("ngspice");
        let (res, pts) = read(&ngspice::values(&out), &d).expect("measures");
        let loads = vec![(C_REF, 0.0); CYCLES];
        let r = run(&Plan {
            design: &d,
            tau: stage.tau,
            cycles: &loads,
            sustainer: &SUSTAINER,
            steps: STEPS,
            drift_ppm: 0.0,
        });
        let ours: f64 = r[CYCLES - WINDOW..].iter().map(|c| c.res).sum();
        let last = &r[CYCLES - 1];
        let mine: Vec<f64> = (0..POINTS)
            .map(|j| {
                let th = 2.0 * PI * j as f64 / POINTS as f64;
                let mut v = last.mean;
                for (p, k) in last.v.iter().zip(d.bank.harmonics()) {
                    v += p.re * (k as f64 * th).cos() - p.im * (k as f64 * th).sin();
                }
                v
            })
            .collect();
        let worst = pts
            .iter()
            .zip(&mine)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        println!(
            "{}: motional loss ngspice {res:.6e} J, exact steps {ours:.6e} J ({:+.4}%); node worst {:.3} mV",
            pick.name,
            100.0 * (ours / res - 1.0),
            1e3 * worst
        );
        assert!((ours / res - 1.0).abs() < 0.01, "{}", pick.name);
        assert!(worst < 1e-3 * pick.vdd, "{}: {worst}", pick.name);
    }
}
