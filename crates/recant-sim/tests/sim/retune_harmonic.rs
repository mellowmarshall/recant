//! Checks the slice-3 model (ω + 3ω behind an RC clock network, the
//! diplexer Q, epoch retuning, the park range and the delivery path) against
//! closed forms, series expansions, direct numerical integration and circuit
//! calculations that do not share code with it.

use recant_sim::delivery::{Segment, loaded_q, series_resistance_ohm};
use recant_sim::harmonic::{
    Reference, filtered_wave, park_window, participation_q, shaped_wave, third_harmonic_phase_error,
};
use recant_sim::park::{leakage_droop_v, park_pays_cycles, reconnection_spark_j};
use recant_sim::retune::{
    lock_bandwidth_rad_s, relock_time_s, retune_break_even_cycles, retune_energy_j,
};
use recant_sim::tank::tank_loss_per_cycle_j;
use recant_sim::waveform::{FLAT_TOP_SLOPE_RATIO, droop_window, flat_top, flat_top_droop};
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
/// flat-top PARK window unchanged: ±13.08° at 0.1% of the AC amplitude.
#[test]
fn pure_delay_keeps_the_window() {
    let half = droop_window(flat_top_droop, 1e-3).expect("in range");
    assert_close(half.to_degrees(), 13.08, 5e-4);
    for d in [0.3, 1.1, 2.0] {
        let (l, r) = park_window(|th| flat_top(th - d), 1e-3, Reference::OwnPeak).expect("limit");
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

fn width_deg(v: impl Fn(f64) -> f64, reference: Reference) -> Option<f64> {
    park_window(v, 1e-3, reference).map(|(l, r)| (l + r).to_degrees())
}

/// Window widths at 0.1% droop from the node's own peak, pinned to an
/// independent RK4 integration of the RC node (the reviewer's script, not
/// this crate's code): 25.729° at x = 0.024, 24.556° at 0.047, 19.577° at 0.1
/// and 8.629° at 0.3 (to the 0.01° of that script). The unfiltered flat top
/// gives 26.16°.
#[test]
fn own_peak_windows_match_independent_integration() {
    for (x, deg) in [
        (0.024, 25.729),
        (0.047, 24.556),
        (0.1, 19.577),
        (0.3, 8.629),
    ] {
        let w = width_deg(|th| filtered_wave(th, x, true), Reference::OwnPeak).expect("window");
        println!("x = {x}: {w:.4}°");
        assert!((w - deg).abs() < 0.01, "x = {x}: {w}° against {deg}°");
    }
}

/// At 250 MHz (x ≈ 0.024–0.047) the narrowing comes from the third
/// harmonic's extra attenuation, not from its phase error: with the
/// attenuation alone the width is within 0.04° of the full model; with the
/// phase error alone it is within 0.1° of the unfiltered 26.15°. A drive
/// whose third harmonic is pre-emphasized to cancel the extra attenuation is
/// the `attenuate = false` case, and keeps nearly the whole window.
#[test]
fn narrowing_is_attenuation_not_skew() {
    let unfiltered = 2.0
        * droop_window(flat_top_droop, 1e-3)
            .expect("in range")
            .to_degrees();
    for (x, att_only, skew_only) in [(0.024, 25.731, 26.147), (0.047, 24.592, 26.067)] {
        let full = width_deg(|th| filtered_wave(th, x, true), Reference::OwnPeak).expect("full");
        let att = width_deg(
            |th| shaped_wave(th, x, true, true, false),
            Reference::OwnPeak,
        )
        .expect("attenuation only");
        let skew = width_deg(
            |th| shaped_wave(th, x, true, false, true),
            Reference::OwnPeak,
        )
        .expect("skew only");
        println!("x = {x}: full {full:.4}°, attenuation only {att:.4}°, skew only {skew:.4}°");
        assert!(
            (att - att_only).abs() < 0.01,
            "x = {x}: {att}° against {att_only}°"
        );
        assert!(
            (skew - skew_only).abs() < 0.01,
            "x = {x}: {skew}° against {skew_only}°"
        );
        assert!(
            (full - att).abs() < 0.04,
            "x = {x}: full {full}, attenuation only {att}"
        );
        assert!((unfiltered - skew).abs() < 0.1, "x = {x}: skew only {skew}");
    }
}

/// Against the rail the attenuated peak itself uses up part of the budget:
/// 25.722° at x = 0.024, 24.473° at 0.047, 17.609° at 0.1, and no window at
/// 0.3. The sinusoid's peak drops below the rail by `1 − 1/√(1 + x²) ≈ x²/2`
/// of the amplitude, so it has no rail window from x ≈ 0.045 up.
#[test]
fn rail_windows() {
    for (x, deg) in [(0.024, 25.722), (0.047, 24.473), (0.1, 17.609)] {
        let w = width_deg(|th| filtered_wave(th, x, true), Reference::Rail).expect("window");
        println!("x = {x}: rail {w:.4}°");
        assert!((w - deg).abs() < 0.01, "x = {x}: {w}° against {deg}°");
    }
    assert!(width_deg(|th| filtered_wave(th, 0.3, true), Reference::Rail).is_none());
    assert!(width_deg(|th| filtered_wave(th, 0.024, false), Reference::Rail).is_some());
    assert!(width_deg(|th| filtered_wave(th, 0.047, false), Reference::Rail).is_none());
}

/// Behind the RC network the sinusoid only scales by `A1 = 1/√(1 + x²)`, so its
/// own-peak window is `acos(1 − limit/A1)` on each side.
#[test]
fn sinusoid_own_peak_window() {
    let limit = 1e-3;
    for x in [0.1_f64, 0.4] {
        let a1 = 1.0 / (1.0 + x * x).sqrt();
        let (l, r) = park_window(|th| filtered_wave(th, x, false), limit, Reference::OwnPeak)
            .expect("limit");
        let closed = (1.0 - limit / a1).acos();
        assert_close(l, closed, 1e-6);
        assert_close(r, closed, 1e-6);
    }
}

/// Edge cases: a zero limit gives a zero window (to rounding: the flat top's
/// fourth-order peak turns the 1e-16 rounding of its droop into about 3e-4
/// rad); a negative or NaN limit and a window that would reach ±π/2 give
/// `None`.
#[test]
fn park_window_edges() {
    let sine = |th: f64| 0.5 * (1.0 + th.sin());
    let (l, r) = park_window(sine, 0.0, Reference::OwnPeak).expect("zero limit");
    assert!(l + r < 1e-6, "zero limit: {l} + {r}");
    let (l, r) = park_window(flat_top, 0.0, Reference::OwnPeak).expect("zero limit");
    assert!(l + r < 1e-3, "zero limit: {l} + {r}");
    assert!(park_window(flat_top, -1e-3, Reference::OwnPeak).is_none());
    assert!(park_window(flat_top, f64::NAN, Reference::OwnPeak).is_none());
    assert!(park_window(flat_top, 1.5, Reference::OwnPeak).is_none());
}

/// The flat-top wave's mean-square slope, integrated numerically, is 45/32 of
/// the same-swing sinusoid's: this is its extra tank loss when the tank's Q
/// comes from series resistance.
#[test]
fn flat_top_tank_loss_ratio() {
    let n = 100_000;
    let h = 1e-5;
    let ms = |v: &dyn Fn(f64) -> f64| {
        (0..n)
            .map(|k| {
                let th = 2.0 * PI * k as f64 / n as f64;
                let d = (v(th + h) - v(th - h)) / (2.0 * h);
                d * d
            })
            .sum::<f64>()
            / n as f64
    };
    let ratio = ms(&flat_top) / ms(&|th: f64| 0.5 * (1.0 + th.sin()));
    assert_close(ratio, FLAT_TOP_SLOPE_RATIO, 1e-8);
}

/// Complex numbers for the phasor check, as (re, im).
type Cx = (f64, f64);
fn cadd(a: Cx, b: Cx) -> Cx {
    (a.0 + b.0, a.1 + b.1)
}
fn cinv(a: Cx) -> Cx {
    let m = a.0 * a.0 + a.1 * a.1;
    (a.0 / m, -a.1 / m)
}

/// The participation Q agrees with the Q measured from the 3 dB bandwidth of
/// the circuit's impedance: a parallel tank (C1 ∥ L1 with series ESR R1) and
/// a series-LC trap tuned to 3ω (L2, C2, R2) across it, driven by a current.
/// The inputs to the formula come from lossless energy bookkeeping at the
/// resonance; the bandwidth does not use the formula.
#[test]
fn participation_q_matches_circuit_bandwidth() {
    let w0 = 2.0 * PI * 250e6;
    let (c1, c2) = (50e-12, 2e-12);
    let l2 = 1.0 / (9.0 * w0 * w0 * c2);
    // the trap is capacitive at ω: its reactance X2 = ωL2 − 1/(ωC2) < 0
    let x2 = w0 * l2 - 1.0 / (w0 * c2);
    // L1 such that the network resonates at w0: ωC1 − 1/(ωL1) − 1/X2 = 0
    let l1 = 1.0 / (w0 * (w0 * c1 - 1.0 / x2));
    let (r1, r2) = (w0 * l1 / 200.0, w0 * l2 / 40.0);
    let zmag = |w: f64| {
        let y = cadd(
            cadd((0.0, w * c1), cinv((r1, w * l1))),
            cinv((r2, w * l2 - 1.0 / (w * c2))),
        );
        let z = cinv(y);
        (z.0 * z.0 + z.1 * z.1).sqrt()
    };
    // resonance: the |Z| maximum, by golden section
    let (mut a, mut b) = (0.95 * w0, 1.05 * w0);
    let g = (5.0_f64.sqrt() - 1.0) / 2.0;
    for _ in 0..200 {
        let c = b - g * (b - a);
        let d = a + g * (b - a);
        if zmag(c) > zmag(d) {
            b = d;
        } else {
            a = c;
        }
    }
    let wr = 0.5 * (a + b);
    let half = zmag(wr) / 2.0_f64.sqrt();
    // bisect for |Z| = half between `inside` (above) and `outside` (below)
    let edge = |mut inside: f64, mut outside: f64| {
        for _ in 0..200 {
            let m = 0.5 * (inside + outside);
            if zmag(m) > half {
                inside = m;
            } else {
                outside = m;
            }
        }
        0.5 * (inside + outside)
    };
    let q_bw = wr / (edge(wr, 1.2 * wr) - edge(wr, 0.8 * wr));
    // lossless energy bookkeeping at w0 with |V| = 1 (time-averaged energies)
    let i1 = 1.0 / (w0 * l1);
    let i2 = 1.0 / x2.abs();
    let w_tank = c1 / 4.0 + l1 * i1 * i1 / 4.0;
    let w_trap = c2 * (i2 / (w0 * c2)).powi(2) / 4.0 + l2 * i2 * i2 / 4.0;
    let q_tank = w0 * w_tank / (i1 * i1 * r1 / 2.0);
    let q_trap = w0 * w_trap / (i2 * i2 * r2 / 2.0);
    let p = w_trap / (w_tank + w_trap);
    let q = participation_q(q_tank, q_trap, p);
    println!(
        "p = {p:.4}, Q_tank = {q_tank:.1}, Q_trap = {q_trap:.1}, Q = {q:.2}, bandwidth Q = {q_bw:.2}"
    );
    assert!(p > 0.01, "the trap must hold a real share: p = {p}");
    assert_close(q, q_bw, 2e-3);
}

/// The closed-form re-lock time agrees with RK4 integration of Adler's
/// equation `dφ/dt = Δω − ω_L·sin φ`, with and without residual detuning.
#[test]
fn relock_time_matches_adler_integration() {
    let wl = lock_bandwidth_rad_s(250e6, 100.0, 0.2);
    assert_close(wl, 2.0 * PI * 250e6 * 0.001, 1e-15);
    let eps = 1e-3_f64;
    // from above, from below, and through φ = π (where tan(φ/2) is infinite)
    for (dw, phi0) in [
        (0.0, 1.0),
        (0.3 * wl, 2.0),
        (-0.5 * wl, 1.0),
        (0.9 * wl, 1.5),
        (0.0, -2.0),
        (0.3 * wl, -3.0),
        (0.5 * wl, 0.1),
        (-0.5 * wl, 3.3),
        (-0.9 * wl, 4.0),
        (1e-9 * wl, 1.0),
    ] {
        let t = relock_time_s(wl, dw, phi0, eps).expect("reachable");
        let n = 2_000_000;
        let h = t / n as f64;
        let f = |p: f64| dw - wl * p.sin();
        let mut p = phi0;
        for _ in 0..n {
            let k1 = f(p);
            let k2 = f(p + h / 2.0 * k1);
            let k3 = f(p + h / 2.0 * k2);
            let k4 = f(p + h * k3);
            p += h / 6.0 * (k1 + 2.0 * k2 + 2.0 * k3 + k4);
        }
        let star = (dw / wl).asin();
        let target = if phi0 > star { star + eps } else { star - eps };
        assert!(
            (p - target).abs() < 1e-9,
            "Δω = {dw}, φ0 = {phi0}: {p} against {target}"
        );
    }
    // lock lost; already within ε (either side); beyond the unstable point
    // (either side); ε = 0
    assert!(relock_time_s(wl, wl, 1.0, eps).is_none());
    assert!(relock_time_s(wl, 0.0, 1e-4, eps).is_none());
    assert!(relock_time_s(wl, 0.0, -1e-4, eps).is_none());
    assert!(relock_time_s(wl, 0.5 * wl, PI - 0.4, eps).is_none());
    assert!(relock_time_s(wl, 0.5 * wl, -PI - 0.6, eps).is_none());
    assert!(relock_time_s(wl, 0.0, 1.0, 0.0).is_none());
}

/// The park range agrees with a brute-force scan of the net energy built from
/// the separate tank-loss, leakage and spark helpers.
#[test]
fn park_range_matches_scan() {
    let (ctrl, c, vdd, q, resid, leak, f) = (1e-15, 1e-13, 0.5, 100.0, 0.005, 1e-9, 250e6);
    let net = |n: f64| {
        let dv = resid + leakage_droop_v(leak, n / f, c);
        ctrl + reconnection_spark_j(c, dv) - n * tank_loss_per_cycle_j(c, vdd, q)
    };
    let (lo, hi) = park_pays_cycles(ctrl, c, vdd, q, resid, leak, f).expect("pays somewhere");
    println!("parking pays for {lo:.1} < N < {hi:.1} cycles");
    let scale = ctrl * 1e-6;
    assert!(net(lo).abs() < scale && net(hi).abs() < scale);
    let mut n = 1.0;
    while n < 1e9 {
        assert_eq!(net(n) < 0.0, n > lo && n < hi, "N = {n}");
        n *= 1.01;
    }
    // without leakage it pays from the lower root on
    let (lo0, hi0) = park_pays_cycles(ctrl, c, vdd, q, resid, 0.0, f).expect("pays");
    assert!(hi0.is_infinite());
    assert_close(
        lo0 * tank_loss_per_cycle_j(c, vdd, q),
        ctrl + reconnection_spark_j(c, resid),
        1e-12,
    );
    // heavy leakage: it never pays
    assert!(park_pays_cycles(ctrl, c, vdd, q, resid, 1e-3, f).is_none());
}

/// The retune ledger charges its re-lock cycles at the tank module's loss per
/// cycle, and a parked epoch at the break-even length saves exactly the two
/// retune events.
#[test]
fn retune_ledger_consistency() {
    let (tank, removed, vdd, q) = (40e-12, 10e-12, 0.5, 100.0);
    let only_relock = retune_energy_j(0.0, 1000.0, tank, removed, vdd, q, 1.0);
    assert_close(
        only_relock,
        1000.0 * tank_loss_per_cycle_j(tank, vdd, q),
        1e-12,
    );
    let remove = retune_energy_j(2e-12, 1000.0, tank, removed, vdd, q, 0.5);
    let restore = retune_energy_j(2e-12, 1000.0, tank + removed, removed, vdd, q, 0.5);
    let n = retune_break_even_cycles(remove, restore, removed, vdd, q);
    assert_close(
        n * tank_loss_per_cycle_j(removed, vdd, q),
        remove + restore,
        1e-12,
    );
}

/// The delivery path's resistances add as series and parallel elements, and a
/// tank behind it decays as a series RLC: the Q measured from the energy
/// decay of an RK4 integration matches the loaded Q. The setup carries the
/// formula's assumption, that the tank's own loss is a resistance in series
/// with the path's, carrying the same current; it checks the arithmetic of
/// the loss sum, not that topology.
#[test]
fn delivery_path_matches_rlc_decay() {
    let path = [
        Segment {
            ohm: 0.1,
            henry: 0.0,
            parallel: 1,
        },
        Segment {
            ohm: 0.02,
            henry: 0.0,
            parallel: 40,
        },
        Segment {
            ohm: 0.05,
            henry: 0.0,
            parallel: 400,
        },
    ];
    let rs = series_resistance_ohm(&path).expect("segments");
    assert_close(rs, 0.100625, 1e-12);
    assert!(
        series_resistance_ohm(&[Segment {
            ohm: 1.0,
            henry: 0.0,
            parallel: 0
        }])
        .is_none()
    );

    let (f, c, q_tank) = (250e6, 50e-12, 200.0);
    let w = 2.0 * PI * f;
    let l = 1.0 / (w * w * c);
    let r = 1.0 / (w * c * q_tank) + rs;
    // L·di/dt = −v − R·i, C·dv/dt = i
    let deriv = |(v, i): (f64, f64)| (i / c, (-v - r * i) / l);
    let energy = |(v, i): (f64, f64)| 0.5 * c * v * v + 0.5 * l * i * i;
    let steps = 4000;
    let h = 1.0 / f / steps as f64;
    let mut s = (1.0_f64, 0.0_f64);
    let e0 = energy(s);
    let cycles = 50;
    for _ in 0..cycles * steps {
        let k1 = deriv(s);
        let k2 = deriv((s.0 + h / 2.0 * k1.0, s.1 + h / 2.0 * k1.1));
        let k3 = deriv((s.0 + h / 2.0 * k2.0, s.1 + h / 2.0 * k2.1));
        let k4 = deriv((s.0 + h * k3.0, s.1 + h * k3.1));
        s.0 += h / 6.0 * (k1.0 + 2.0 * k2.0 + 2.0 * k3.0 + k4.0);
        s.1 += h / 6.0 * (k1.1 + 2.0 * k2.1 + 2.0 * k3.1 + k4.1);
    }
    // energy decays as exp(−ω·t/Q); over whole cycles the ripple nearly cancels
    let q_decay = w * cycles as f64 / f / (e0 / energy(s)).ln();
    assert_close(loaded_q(q_tank, f, rs, c), q_decay, 2e-3);
}
