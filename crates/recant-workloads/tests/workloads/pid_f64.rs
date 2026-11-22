//! f64 PID checks against closed forms: plant-free step responses (P
//! constant, PI ramp, PD impulse at the step) and closed-loop P and PI
//! control of the first-order plant y[n+1] = a·y[n] + b·u[n].

use recant_workloads::pid::{Gains64, Pid64};

/// A controller with a range wide enough never to saturate.
fn unbounded(kp: f64, ki: f64, kd: f64) -> Pid64 {
    Pid64::new(Gains64 { kp, ki, kd }, -1e300, 1e300)
}

/// Step responses with no plant: setpoint 0 and the measurement 0 for n < 3,
/// then −s, so e[n] = s and y[n] − y[n−1] = −s at n = 3 only. Then u[n] = 0
/// for n < 3 and u[n] = Kp·s + Ki·s·(n − 3) + Kd·s·δ[n − 3] (forward-Euler
/// integrator): P alone is constant, PI a ramp of slope Ki·s, PD an impulse
/// Kd·s at the step on top of Kp·s. All values are small dyadic rationals,
/// so exact.
#[test]
fn plant_free_step_responses() {
    let s = 0.75;
    for (kp, ki, kd) in [
        (2.0, 0.0, 0.0),
        (0.5, 0.125, 0.0),
        (1.5, 0.0, 4.0),
        (1.0, 0.25, 2.0),
    ] {
        let mut pid = unbounded(kp, ki, kd);
        for n in 0..3 {
            assert_eq!(pid.step(0.0, 0.0), 0.0, "({kp}, {ki}, {kd}) n = {n}");
        }
        for k in 0..50 {
            let impulse = if k == 0 { kd * s } else { 0.0 };
            let want = kp * s + ki * s * f64::from(k) + impulse;
            assert_eq!(pid.step(0.0, -s), want, "({kp}, {ki}, {kd}) k = {k}");
        }
        assert_eq!(pid.integrator(), ki * s * 50.0);
    }
}

/// A setpoint step gives no derivative kick: PD with the measurement at 0 is
/// the constant Kp·s. The first measurement gives none either (y[−1] =
/// y[0]): PD with the measurement at −s from n = 0 is Kp·s throughout.
#[test]
fn setpoint_step_has_no_kick() {
    let mut pid = unbounded(1.5, 0.0, 4.0);
    for _ in 0..10 {
        assert_eq!(pid.step(0.75, 0.0), 1.125);
    }
    let mut pid = unbounded(1.5, 0.0, 4.0);
    for _ in 0..10 {
        assert_eq!(pid.step(0.0, -0.75), 1.125);
    }
}

/// An output range that excludes 0: the integrator range is [0, 0.75], so
/// with Ki = 0 it stays 0 and P alone (Kp = 1, r = 0.5, y = 0) gives 0.5
/// every sample; with Kp = 0, Ki = 0.25 and e = 1 the integrator climbs
/// 0.25 a sample to 0.75, and with e = −1 it falls back to 0, not below.
#[test]
fn offset_output_range() {
    let mut pid = Pid64::new(
        Gains64 {
            kp: 1.0,
            ki: 0.0,
            kd: 0.0,
        },
        0.25,
        0.75,
    );
    for _ in 0..5 {
        assert_eq!(pid.step(0.5, 0.0), 0.5);
    }
    assert_eq!(pid.integrator(), 0.0);
    let mut pid = Pid64::new(
        Gains64 {
            kp: 0.0,
            ki: 0.25,
            kd: 0.0,
        },
        0.25,
        0.75,
    );
    let up: Vec<f64> = (0..5).map(|_| pid.step(1.0, 0.0)).collect();
    assert_eq!(up, [0.25, 0.25, 0.5, 0.75, 0.75]);
    let down: Vec<f64> = (0..5).map(|_| pid.step(-1.0, 0.0)).collect();
    assert_eq!(down, [0.75, 0.5, 0.25, 0.25, 0.25]);
    assert_eq!(pid.integrator(), 0.0);
}

/// P control of y[n+1] = a·y[n] + b·u[n], u[n] = Kp·(r − y[n]), y[0] = 0:
/// y[n+1] = p·y[n] + b·Kp·r with pole p = a − b·Kp, so y[n] = y∞·(1 − p^n)
/// with y∞ = b·Kp·r / (1 − p). Cases: a slow pole, an oscillating one
/// (p < 0), and an unstable plant made stable by feedback.
#[test]
fn closed_loop_p_first_order() {
    let r = 0.6;
    for (a, b, kp) in [(0.9, 0.1, 2.0), (0.5, 1.0, 1.2), (1.05, 0.5, 1.0)] {
        let p: f64 = a - b * kp;
        assert!(p.abs() < 1.0);
        let y_inf = b * kp * r / (1.0 - p);
        let mut pid = unbounded(kp, 0.0, 0.0);
        let mut y = 0.0;
        for n in 0..200 {
            let want = y_inf * (1.0 - p.powi(n));
            assert!(
                (y - want).abs() <= 1e-12,
                "({a}, {b}, {kp}) n = {n}: {y} vs {want}"
            );
            let u = pid.step(r, y);
            y = a * y + b * u;
        }
    }
}

/// PI control of the same plant removes the steady-state error: with a = 0.9,
/// b = 0.1, Kp = 2, Ki = 0.2 the closed loop has the characteristic
/// polynomial z² − (a + 1 − b·Kp)·z + (a − b·Kp + b·Ki) = z² − 1.7z + 0.72,
/// roots 0.9 and 0.8, so y → r with error below 1e-9 after 300 samples; P
/// alone leaves r − y∞ = r·(1 − a)/(1 − a + b·Kp) = r/3.
#[test]
fn closed_loop_pi_removes_offset() {
    let (a, b, r) = (0.9, 0.1, 0.6);
    let run = |kp: f64, ki: f64| {
        let mut pid = unbounded(kp, ki, 0.0);
        let mut y = 0.0;
        for _ in 0..300 {
            let u = pid.step(r, y);
            y = a * y + b * u;
        }
        y
    };
    assert!((run(2.0, 0.2) - r).abs() < 1e-9);
    assert!((r - run(2.0, 0.0) - r / 3.0).abs() < 1e-12);
}

/// Saturation and the integrator clamp in f64: the output stays in range
/// and the integrator stops at the limit.
#[test]
fn saturation_and_clamp() {
    let mut pid = Pid64::new(
        Gains64 {
            kp: 1.0,
            ki: 0.5,
            kd: 0.0,
        },
        -1.0,
        1.0,
    );
    assert_eq!(pid.step(0.75, 0.0), 0.75);
    assert_eq!(pid.step(0.75, 0.0), 1.0);
    for _ in 0..10 {
        pid.step(0.75, 0.0);
    }
    assert_eq!(pid.integrator(), 1.0);
    assert_eq!(pid.step(-0.5, 0.0), 0.5);
}
