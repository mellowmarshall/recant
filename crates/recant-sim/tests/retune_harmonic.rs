//! Checks the slice-3 model (ω + 3ω behind an RC clock network, the
//! diplexer Q, epoch retuning, the park break-even and the delivery path)
//! against closed forms, series expansions and direct numerical integration
//! that do not share code with it.

use recant_sim::delivery::{Segment, loaded_q, series_resistance_ohm};
use recant_sim::harmonic::{
    filtered_wave, park_window, participation_q, third_harmonic_phase_error,
};
use recant_sim::park::park_break_even_cycles;
use recant_sim::retune::{
    lock_bandwidth_rad_s, relock_time_s, retune_break_even_cycles, retune_energy_j,
};
use recant_sim::waveform::{droop_window, flat_top, flat_top_droop};
use std::f64::consts::PI;

fn assert_close(actual: f64, expected: f64, rel: f64) {
    let err = ((actual - expected) / expected).abs();
    assert!(
        err <= rel,
        "actual {actual} expected {expected} (relative error {err} > {rel})"
    );
}

/// The steady-state phasor formula agrees with a direct RK4 integration of the
/// RC node `τ·dV/dt = V_drive(t) − V` (ω = 1) after 40 cycles.
#[test]
fn filtered_wave_matches_rc_integration() {
    for (x, harmonic) in [(0.2, true), (0.5, true), (0.3, false)] {
        let drive = |t: f64| {
            if harmonic {
                flat_top(t)
            } else {
                0.5 * (1.0 + t.sin())
            }
        };
        let steps_per_cycle = 20_000;
        let h = 2.0 * PI / steps_per_cycle as f64;
        let f = |t: f64, v: f64| (drive(t) - v) / x;
        let (mut t, mut v) = (0.0_f64, 0.5_f64);
        for _ in 0..40 * steps_per_cycle {
            let k1 = f(t, v);
            let k2 = f(t + h / 2.0, v + h / 2.0 * k1);
            let k3 = f(t + h / 2.0, v + h / 2.0 * k2);
            let k4 = f(t + h, v + h * k3);
            v += h / 6.0 * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
            t += h;
        }
        // compare over the next cycle
        let mut worst = 0.0_f64;
        for k in 0..steps_per_cycle {
            if k % 500 == 0 {
                worst = worst.max((v - filtered_wave(t, x, harmonic)).abs());
            }
            let k1 = f(t, v);
            let k2 = f(t + h / 2.0, v + h / 2.0 * k1);
            let k3 = f(t + h / 2.0, v + h / 2.0 * k2);
            let k4 = f(t + h, v + h * k3);
            v += h / 6.0 * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
            t += h;
        }
        assert!(worst < 1e-9, "x = {x}: max deviation {worst}");
    }
}

/// A pure time delay (both harmonics shifted by the same time) leaves the
/// flat-top PARK window unchanged: ±13.08° at 0.1% of the AC amplitude. This
/// is why a third harmonic lagging by 3× the fundamental's phase does not by
/// itself tilt the flat top (#2 §5 correction).
#[test]
fn pure_delay_keeps_the_window() {
    let half = droop_window(flat_top_droop, 1e-3).expect("in range");
    assert_close(half.to_degrees(), 13.08, 5e-4);
    for d in [0.3, 1.1, 2.0] {
        let (l, r) = park_window(|th| flat_top(th - d), 1e-3).expect("limit");
        assert_close(l + r, 2.0 * half, 1e-6);
    }
}

/// The non-delay part of the third harmonic's lag is `atan(3x) − 3·atan(x)`,
/// which is `−8x³ + O(x⁵)`.
#[test]
fn phase_error_series() {
    for x in [1e-3, 1e-2] {
        assert_close(
            third_harmonic_phase_error(x),
            -8.0 * x * x * x,
            30.0 * x * x,
        );
    }
}

/// Behind the RC network the sinusoid only scales by `A1 = 1/√(1 + x²)`, so its
/// window is `acos(1 − limit/A1)` on each side. The flat top's window starts
/// at the unfiltered ±13.08° and narrows (and turns asymmetric) as x grows.
#[test]
fn filtered_windows() {
    let limit = 1e-3;
    for x in [0.1_f64, 0.4] {
        let a1 = 1.0 / (1.0 + x * x).sqrt();
        let (l, r) = park_window(|th| filtered_wave(th, x, false), limit).expect("limit");
        let closed = (1.0 - limit / a1).acos();
        assert_close(l, closed, 1e-6);
        assert_close(r, closed, 1e-6);
    }
    let half = droop_window(flat_top_droop, limit).expect("in range");
    let (l0, r0) = park_window(|th| filtered_wave(th, 1e-4, true), limit).expect("limit");
    assert_close(l0 + r0, 2.0 * half, 1e-3);
    let mut last = l0 + r0;
    for x in [0.024, 0.047, 0.05, 0.1, 0.2, 0.3, 0.5] {
        let (l, r) = park_window(|th| filtered_wave(th, x, true), limit).expect("limit");
        println!(
            "x = {x}: window {:.3}° (left {:.3}°, right {:.3}°)",
            (l + r).to_degrees(),
            l.to_degrees(),
            r.to_degrees()
        );
        assert!(l + r < last, "window must narrow: x = {x}");
        last = l + r;
    }
}

/// Energy participation: the trap's share `p` mixes the two Qs harmonically.
#[test]
fn diplexer_participation_q() {
    assert_close(participation_q(200.0, 40.0, 0.0), 200.0, 1e-15);
    assert_close(participation_q(200.0, 40.0, 1.0), 40.0, 1e-15);
    // hand calculation: 1/Q = 0.9/200 + 0.1/40 = 0.0045 + 0.0025 = 0.007
    assert_close(participation_q(200.0, 40.0, 0.1), 1.0 / 0.007, 1e-12);
}

/// The closed-form re-lock time agrees with RK4 integration of Adler's
/// equation `dφ/dt = −ω_L·sin φ` from φ0 to ε.
#[test]
fn relock_time_matches_adler_integration() {
    let (f0, q, inj) = (250e6, 100.0, 0.2);
    let wl = lock_bandwidth_rad_s(f0, q, inj);
    assert_close(wl, 2.0 * PI * 250e6 * 0.001, 1e-15);
    let (phi0, eps) = (1.0_f64, 1e-3_f64);
    let closed = relock_time_s(f0, q, inj, phi0, eps);
    let n = 2_000_000;
    let h = closed / n as f64;
    let f = |p: f64| -wl * p.sin();
    let mut p = phi0;
    for _ in 0..n {
        let k1 = f(p);
        let k2 = f(p + h / 2.0 * k1);
        let k3 = f(p + h / 2.0 * k2);
        let k4 = f(p + h * k3);
        p += h / 6.0 * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
    }
    assert_close(p, eps, 1e-8);
}

/// Hand calculations of the retune and park ledgers and the delivery path.
#[test]
fn ledgers_hand_calculations() {
    // retune: 2 pJ switch + 1000 re-lock cycles of a 50 pF tank at 0.5 V, Q = 100
    // (π/400·50e-12·0.25 = 9.817e-14 J per cycle) + (1 − 0.5)·10 pF·0.25/8
    let tank_cycle = PI / 400.0 * 50e-12 * 0.25;
    let e = retune_energy_j(2e-12, 1000.0, 50e-12, 10e-12, 0.5, 100.0, 0.5);
    assert_close(
        e,
        2e-12 + 1000.0 * tank_cycle + 0.5 * 10e-12 * 0.25 / 8.0,
        1e-12,
    );
    // break-even: e / (π/400·10 pF·0.25)
    assert_close(
        retune_break_even_cycles(e, 10e-12, 0.5, 100.0),
        e / (PI / 400.0 * 10e-12 * 0.25),
        1e-12,
    );
    // park: E_ctrl 1 fJ, bank 100 fF at 0.5 V, Q = 100, residual 5 mV, 1 nA for 10 µs
    // ΔV = 5 mV + 1e-9·1e-5/1e-13 = 5 mV + 0.1 V = 0.105 V
    let dv = 0.005 + 1e-9 * 1e-5 / 1e-13;
    let n = park_break_even_cycles(1e-15, 1e-13, 0.5, 100.0, 0.005, 1e-9, 1e-5);
    assert_close(
        n,
        (1e-15 + 0.5 * 1e-13 * dv * dv) / (PI / 400.0 * 1e-13 * 0.25),
        1e-12,
    );
    // delivery: 0.1 Ω package + 40 bumps of 20 mΩ + 400 TSVs of 50 mΩ = 0.1005 + ...
    let path = [
        Segment {
            ohm: 0.1,
            parallel: 1,
        },
        Segment {
            ohm: 0.02,
            parallel: 40,
        },
        Segment {
            ohm: 0.05,
            parallel: 400,
        },
    ];
    let rs = series_resistance_ohm(&path).expect("segments");
    assert_close(rs, 0.1 + 0.0005 + 0.000125, 1e-12);
    assert!(
        series_resistance_ohm(&[Segment {
            ohm: 1.0,
            parallel: 0
        }])
        .is_none()
    );
    // 1/Q = 1/200 + 2π·250 MHz·0.100625 Ω·50 pF
    assert_close(
        loaded_q(200.0, 250e6, rs, 50e-12),
        1.0 / (1.0 / 200.0 + 2.0 * PI * 250e6 * rs * 50e-12),
        1e-12,
    );
}
