//! Step 3 of issue #520: the other harmonic cell-bench callers, old window
//! against steady (run notes R12–R13), like for like through
//! `cell_steady::measure_after` (`after 0`: the old window, which ends with
//! the run; `after 1`: steady) at `tick/3200`, metered (every run
//! conserves; every steady run is settled). Run with
//! `cargo test --release -p recant-spice --test steady_callers -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank_step::Step;
use recant_spice::cell_steady::{self, Steady};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::lal2_sweep::{CELL, FLAVOR, SENS, VDD};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::steady_callers as sc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The store of these runs.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-callers");
const FINE: Step = Step::trap(3200);

/// `jobs` (cell, timing, after) on `b`, 2 at once, metered; every run
/// conserves within `1e-6` of its net per cycle, every steady one settles.
fn run(b: &Bench, jobs: &[(Cell, Timing, usize)]) -> Vec<Steady> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some((c, t, a)) = jobs.get(i) else {
                        break;
                    };
                    let r = cell_steady::measure_after(
                        b,
                        (*c, true),
                        STORE.as_ref(),
                        (t, t),
                        (FINE, *a),
                    );
                    out.lock().expect("the runs")[i] = Some(r);
                }
            }));
        }
    });
    let v: Vec<Steady> = out
        .into_inner()
        .expect("the runs")
        .into_iter()
        .map(|r| r.expect("every job").unwrap())
        .collect();
    for (s, (_, t, a)) in v.iter().zip(jobs) {
        assert!(s.conserved(1e-6), "{:?}: not conserved", t.shape);
        if *a == 1 {
            assert!(s.drift().unwrap() < 1e-4, "{:?}: not settled", t.shape);
        }
    }
    v
}

fn lvt(f: Family) -> Bench {
    Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(f)
}

/// `ΔE/D` of `s` over the trapezoid run `trap` (#269's loss: the shape's
/// energy per op less the trapezoid's, over the trapezoid's delivered).
fn loss(s: &Steady, trap: &Steady) -> f64 {
    (s.per_op() - trap.per_op()) / trap.delivered()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn lal2_sweep_on_steady_cycles() {
    // #269's table: the plain banks at the two picks' ramps, and its
    // sensitivity (N = 7, the 3rd, 10 ns), old window and steady
    let b = lvt(Family::Lal2);
    let mut jobs = Vec::new();
    for &ramp in &sc::RAMPS {
        let t = Timing::new(VDD, ramp);
        for a in [0, 1] {
            jobs.push((CELL, t, a));
            for n in sc::ORDERS {
                jobs.push((CELL, t.with_shape(Shape::Harmonic(Bank::ideal(n))), a));
            }
        }
    }
    let (n, k, ramp) = SENS;
    let t = Timing::new(VDD, ramp);
    for a in [0, 1] {
        for e in sc::SENS_ERRORS {
            let bank = match e {
                sc::Sens::Phase(x) => Bank::ideal(n).with_phase(k, x),
                sc::Sens::Amp(x) => Bank::ideal(n).with_amplitude(k, x),
            };
            jobs.push((CELL, t.with_shape(Shape::Harmonic(bank)), a));
        }
    }
    let r = run(&b, &jobs);
    let at = |t: &Timing, a: usize| -> &Steady {
        let i = jobs
            .iter()
            .position(|j| j.1 == *t && j.2 == a)
            .expect("a job");
        &r[i]
    };
    let mut table = Vec::new();
    eprintln!(
        "### #269's plain banks, LVT 0.70 V buffer, ΔE/D over the trapezoid (points), tick/3200: old window → steady"
    );
    for &ramp in &sc::RAMPS {
        let t = Timing::new(VDD, ramp);
        for nn in sc::ORDERS {
            let s = t.with_shape(Shape::Harmonic(Bank::ideal(nn)));
            let (o, st) = (loss(at(&s, 0), at(&t, 0)), loss(at(&s, 1), at(&t, 1)));
            eprintln!(
                "  | ramp {ramp:e} s | N = {nn} | {:.4} → {:.4} | Δ {:+.4} |",
                100.0 * o,
                100.0 * st,
                100.0 * (st - o)
            );
            table.push([100.0 * o, 100.0 * st]);
        }
    }
    eprintln!(
        "### #269's sensitivity, N = {n}, the {k}rd, ramp {ramp:e} s: rise over N = {n} nominal (points): old → steady"
    );
    let nom = t.with_shape(Shape::Harmonic(Bank::ideal(n)));
    for e in sc::SENS_ERRORS {
        let bank = match e {
            sc::Sens::Phase(x) => Bank::ideal(n).with_phase(k, x),
            sc::Sens::Amp(x) => Bank::ideal(n).with_amplitude(k, x),
        };
        let s = t.with_shape(Shape::Harmonic(bank));
        let rise = |a: usize| loss(at(&s, a), at(&t, a)) - loss(at(&nom, a), at(&t, a));
        eprintln!(
            "  | {e:?} | {:+.4} → {:+.4} |",
            100.0 * rise(0),
            100.0 * rise(1)
        );
        table.push([100.0 * rise(0), 100.0 * rise(1)]);
    }
    let flat: Vec<[f64; 2]> = table;
    assert!(sc::near_rows(&flat, &sc::LAL2_SWEEP, 6e-5), "{flat:?}");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_flat_top_sine_bench_on_steady_cycles() {
    // #105's option (s2lal_sweep's sine rows: the S2LAL buffer, LVT 0.7 V)
    let b = lvt(Family::S2lal);
    let mut jobs = Vec::new();
    for &ramp in &sc::SINE_RAMPS {
        let t = Timing::new(0.7, ramp);
        for a in [0, 1] {
            jobs.push((Cell::Buffer, t, a));
            jobs.push((Cell::Buffer, t.with_shape(Shape::FlatTopSine), a));
        }
    }
    let r = run(&b, &jobs);
    eprintln!(
        "### #105's flat-top sine, S2LAL buffer, LVT 0.7 V, tick/3200: E/op (aJ) old window → steady, the trapezoid's"
    );
    let mut rows = Vec::new();
    for (i, &ramp) in sc::SINE_RAMPS.iter().enumerate() {
        let k = 4 * i;
        let (to, so, ts, ss) = (&r[k], &r[k + 1], &r[k + 2], &r[k + 3]);
        eprintln!(
            "  | ramp {ramp:e} s | sine {:.4} → {:.4} | trapezoid {:.4} → {:.4} | swing error sine {:.4} → {:.4} |",
            1e18 * so.per_op(),
            1e18 * ss.per_op(),
            1e18 * to.per_op(),
            1e18 * ts.per_op(),
            so.outcome.swing_error,
            ss.outcome.swing_error
        );
        rows.push([1e18 * so.per_op(), 1e18 * ss.per_op()]);
    }
    assert!(sc::near_rows(&rows, &sc::SINE, 6e-5), "{rows:?}");
}
