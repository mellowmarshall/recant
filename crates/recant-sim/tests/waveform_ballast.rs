//! Checks the waveform, ballast and piezo-loading model against closed forms,
//! asymptotics and numerical integration that do not share code with it.

use recant_sim::ballast::{ballast_trace, stays_locked, tank_for};
use recant_sim::tank::{delivery_path_q_limit, piezo_loaded_q};
use recant_sim::waveform::{
    FLAT_TOP_SLOPE_RATIO, droop_window, flat_top, flat_top_droop, sine_droop,
};
use std::f64::consts::PI;

fn assert_close(actual: f64, expected: f64, rel: f64) {
    let err = ((actual - expected) / expected).abs();
    assert!(
        err <= rel,
        "actual {actual} expected {expected} (relative error {err} > {rel})"
    );
}

/// The sine window has a closed form: δ = acos(1 − limit). At 0.1% of the AC
/// amplitude that is ±2.563° (the #2 §5 value).
#[test]
fn sine_window_matches_closed_form() {
    for limit in [1e-2, 1e-3, 1e-6] {
        // both sides lose digits to cancellation near the peak, so agree to ~1e-11
        assert_close(
            droop_window(sine_droop, limit).expect("in range"),
            (1.0 - limit).acos(),
            1e-9,
        );
    }
    assert_close(
        droop_window(sine_droop, 1e-3)
            .expect("in range")
            .to_degrees(),
        2.563,
        1e-3,
    );
}

/// The flat-top window follows the asymptote δ ≈ (8·limit/3)^(1/4) for small
/// droop, and at 0.1% of the AC amplitude it is ±13.08°, 5.10 times the sine
/// window. (#2 §5 stated ±11.0° and 4.3×; corrected on #2.)
#[test]
fn flat_top_window() {
    let small = droop_window(flat_top_droop, 1e-8).expect("in range");
    assert_close(small, (8.0 * 1e-8 / 3.0_f64).powf(0.25), 1e-3);
    let d = droop_window(flat_top_droop, 1e-3).expect("in range");
    assert!((flat_top_droop(d) - 1e-3).abs() < 1e-12);
    assert_close(d.to_degrees(), 13.077, 1e-4);
    assert_close(
        d / droop_window(sine_droop, 1e-3).expect("in range"),
        5.103,
        1e-3,
    );
}

/// V(π/2) = Vdd with zero first and second derivative; V(3π/2) = 0.
#[test]
fn flat_top_shape() {
    let h = 1e-3;
    let p = PI / 2.0;
    assert_close(flat_top(p), 1.0, 1e-15);
    assert!(flat_top(3.0 * p).abs() < 1e-15);
    let d1 = (flat_top(p + h) - flat_top(p - h)) / (2.0 * h);
    let d2 = (flat_top(p + h) - 2.0 * flat_top(p) + flat_top(p - h)) / (h * h);
    assert!(d1.abs() < 1e-12, "first derivative {d1}");
    assert!(d2.abs() < 1e-6, "second derivative {d2}");
}

/// Mean-square slope of the flat-top wave over the sinusoid with the same
/// swing, by numerical integration: 45/32 = 1.40625. (#2 §5 wrote "99/64";
/// corrected on #2.)
#[test]
fn flat_top_slope_ratio_by_integration() {
    let n = 100_000;
    let mean_square = |f: &dyn Fn(f64) -> f64| {
        (0..n)
            .map(|k| f(2.0 * PI * (k as f64 + 0.5) / n as f64).powi(2))
            .sum::<f64>()
            / n as f64
    };
    let sine = mean_square(&|t: f64| 0.5 * t.cos());
    let flat = mean_square(&|t: f64| 0.5 * 9.0 / 8.0 * (t.cos() + (3.0 * t).cos() / 3.0));
    assert_close(flat / sine, FLAT_TOP_SLOPE_RATIO, 1e-12);
}

/// #2 §4.1: a 30% capacitance drop (50 pF → 35 pF) breaks a lock window of
/// ±0.2% (Q = 100, I_inj/I_osc = 0.2); ballast sized to the peak active set
/// holds the total constant and keeps lock.
#[test]
fn ballast_keeps_lock() {
    let active = [50e-12, 35e-12, 50e-12, 42e-12];
    let tank = tank_for(&active).expect("valid trace");
    assert_eq!(tank, 50e-12);
    assert!(!stays_locked(&active, tank, 100.0, 0.2));
    let ballast = ballast_trace(&active, tank).expect("tank sized to the peak");
    let total: Vec<f64> = active.iter().zip(&ballast).map(|(a, b)| a + b).collect();
    assert!(total.iter().all(|&t| (t - tank).abs() < 1e-24));
    assert!(stays_locked(&total, tank, 100.0, 0.2));
    assert!(
        ballast_trace(&active, 40e-12).is_none(),
        "an undersized tank is refused"
    );
}

/// #2 §4.5: a quartz crystal (C_m = 15 fF, assumed C_0 = 5 pF, Q_m = 10^5)
/// used directly as the tank for a 100 pF load collapses to Q ≈ 14.3. With an
/// ideal resonator the loaded Q tends to the delivery-path limit.
#[test]
fn piezo_loading() {
    assert_close(
        piezo_loaded_q(1e5, 15e-15, 5e-12, 100e-12, 1e6, 0.0),
        14.28,
        1e-3,
    );
    let ideal = piezo_loaded_q(1e18, 1.0, 0.0, 10e-12, 1e6, 500.0);
    assert_close(ideal, delivery_path_q_limit(1e6, 500.0, 10e-12), 1e-9);
}

/// Invalid inputs are refused instead of giving a number: an empty or NaN
/// trace, a non-positive nominal capacitance, and a droop limit that is NaN,
/// negative, or not reached inside [0, π/2].
#[test]
fn invalid_inputs_are_refused() {
    assert_eq!(tank_for(&[]), None);
    assert_eq!(tank_for(&[50e-12, f64::NAN]), None);
    assert_eq!(tank_for(&[-1e-12]), None);
    assert!(!stays_locked(&[0.0], 0.0, 100.0, 0.2));
    assert!(!stays_locked(&[1e-12], f64::NAN, 100.0, 0.2));
    assert_eq!(droop_window(sine_droop, f64::NAN), None);
    assert_eq!(droop_window(sine_droop, -1e-3), None);
    assert_eq!(droop_window(sine_droop, 1.0), None);
    assert_eq!(droop_window(flat_top_droop, 1.5), None);
}
