//! Q15 PID checks: bit-exact against an `i128` reference written from the
//! module-doc formula (with floor division by `div_euclid`), on random and
//! saturating inputs; closed-form P, PI and PD step responses with exact
//! integer values; the rounding at ties, saturation, clamping anti-windup,
//! offset output ranges and derivative-on-measurement cases worked by hand;
//! and the f64 PID within ½ unit on the same inputs.
//!
//! Pseudo-random inputs come from the Numerical Recipes LCG
//! s ← 1664525·s + 1013904223 (mod 2^32), sample = top 16 bits as `i16`.

use recant_workloads::pid::{GainsQ16, Pid64, PidQ15};

struct Lcg(u32);

impl Lcg {
    fn next_i16(&mut self) -> i16 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as u16 as i16
    }
}

/// The controller from its definition, in `i128`: u[n] = clamp(⌊(Kp·e +
/// I − Kd·(y[n] − y[n−1]) + 2^15) / 2^16⌋) to [u_min, u_max], I ← clamp(I +
/// Ki·e) to [min(u_min, 0)·2^16, max(u_max, 0)·2^16], starting from I = 0
/// and y[−1] = y[0].
fn reference(g: GainsQ16, lo: i16, hi: i16, r: &[i16], y: &[i16]) -> Vec<i16> {
    let (kp, ki, kd) = (i128::from(g.kp), i128::from(g.ki), i128::from(g.kd));
    let ilo = i128::from(lo).min(0) * 65536;
    let ihi = i128::from(hi).max(0) * 65536;
    let mut integ = 0i128;
    let mut prev = y.first().map_or(0, |&v| i128::from(v));
    r.iter()
        .zip(y)
        .map(|(&r, &y)| {
            let (r, y) = (i128::from(r), i128::from(y));
            let e = r - y;
            let acc = kp * e + integ - kd * (y - prev);
            let u = (acc + 32768).div_euclid(65536).clamp(lo.into(), hi.into());
            integ = (integ + ki * e).clamp(ilo, ihi);
            prev = y;
            u as i16
        })
        .collect()
}

/// Run the Q15 controller over the sequences.
fn run(g: GainsQ16, lo: i16, hi: i16, r: &[i16], y: &[i16]) -> Vec<i16> {
    let mut pid = PidQ15::new(g, lo, hi);
    r.iter().zip(y).map(|(&r, &y)| pid.step(r, y)).collect()
}

/// The test cases: (name, gains, u_min, u_max, r, y).
type Case = (&'static str, GainsQ16, i16, i16, Vec<i16>, Vec<i16>);

fn cases() -> Vec<Case> {
    let mut g = Lcg(82);
    let mut noise = |n: usize| -> Vec<i16> { (0..n).map(|_| g.next_i16()).collect() };
    let (r1, y1, r2, y2) = (noise(400), noise(400), noise(400), noise(400));
    let gains = |kp, ki, kd| GainsQ16 { kp, ki, kd };
    let step: Vec<i16> = (0..300)
        .map(|n| if n < 150 { 20_000 } else { -20_000 })
        .collect();
    let (r3, y3) = (noise(400), noise(400));
    vec![
        (
            "servo range [1000, 3000]",
            gains(30_000, 2_000, 50_000),
            1000,
            3000,
            r3.clone(),
            y3.clone(),
        ),
        (
            "negative range [-3000, -1000]",
            gains(30_000, 2_000, 50_000),
            -3000,
            -1000,
            r3,
            y3,
        ),
        (
            "moderate gains",
            gains(52_000, 3_000, 9_000),
            -32768,
            32767,
            r1.clone(),
            y1.clone(),
        ),
        (
            "negative gains",
            gains(-70_000, -1_234, -40_001),
            -32768,
            32767,
            r1.clone(),
            y1.clone(),
        ),
        (
            "huge gains (saturate)",
            gains(i32::MAX, i32::MIN, i32::MAX),
            -32768,
            32767,
            r2.clone(),
            y2.clone(),
        ),
        (
            "narrow range",
            gains(65_536, 6_553, 32_768),
            -1000,
            3000,
            r2,
            y2,
        ),
        (
            "integrator winds up",
            gains(16_384, 20_000, 0),
            -16_384,
            16_384,
            step.clone(),
            vec![0; 300],
        ),
        (
            "measurement steps",
            gains(40_000, 500, 200_000),
            -32768,
            32767,
            vec![0; 300],
            step,
        ),
        (
            "half gains (ties)",
            gains(32_768, 32_768, 32_768),
            -32768,
            32767,
            r1,
            y1,
        ),
    ]
}

/// The Q15 controller equals the `i128` reference bit for bit.
#[test]
fn matches_i128_reference() {
    for (what, g, lo, hi, r, y) in cases() {
        assert_eq!(
            run(g, lo, hi, &r, &y),
            reference(g, lo, hi, &r, &y),
            "{what}"
        );
    }
}

/// Ties round half up: Kp = 0.5 (32768) and errors e = 1, −1, 3, −3, −2 give
/// acc = e·2^15, so u = ⌊(e·2^15 + 2^15)/2^16⌋ = 1, 0, 2, −1, −1 (0.5 → 1,
/// −0.5 → 0, 1.5 → 2, −1.5 → −1, −1 exact). The setpoint changes, the
/// measurement stays 0, so there is no derivative term.
#[test]
fn rounding_ties() {
    let g = GainsQ16 {
        kp: 32_768,
        ki: 0,
        kd: 0,
    };
    let r = [1, -1, 3, -3, -2];
    assert_eq!(run(g, i16::MIN, i16::MAX, &r, &[0; 5]), [1, 0, 2, -1, -1]);
}

/// Clamping anti-windup, worked by hand: Ki = 1.0, Kp = Kd = 0, range
/// [−16384, 16384], error 1000 for 40 samples then −1000. The integrator
/// (forward Euler) gives u[n] = min(1000·n, 16384) and holds at 16384·2^16;
/// after the reversal the output falls by 1000 per sample at once, where an
/// unclamped integrator (40000) would hold the output at the limit for 24
/// more samples.
#[test]
fn anti_windup_clamp() {
    let g = GainsQ16 {
        kp: 0,
        ki: 65_536,
        kd: 0,
    };
    let mut pid = PidQ15::new(g, -16_384, 16_384);
    for n in 0..40 {
        let want = (1000 * n).min(16_384);
        assert_eq!(i32::from(pid.step(1000, 0)), want, "n = {n}");
    }
    assert_eq!(pid.integrator(), 16_384 << 16);
    for k in 0..10 {
        assert_eq!(pid.step(-1000, 0), 16_384 - 1000 * k, "k = {k}");
    }
    for _ in 0..100 {
        pid.step(-1000, 0);
    }
    assert_eq!(pid.integrator(), -16_384 << 16);
}

/// Output saturation: Kp = 4.0 with error ±10000 asks for ±40000, which
/// saturates at the limits; inside a narrow range [−100, 200] small errors
/// pass and large ones clamp.
#[test]
fn output_saturation() {
    let g = GainsQ16 {
        kp: 4 << 16,
        ki: 0,
        kd: 0,
    };
    let full = run(g, i16::MIN, i16::MAX, &[10_000, -10_000, 1000], &[0; 3]);
    assert_eq!(full, [32_767, -32_768, 4000]);
    let narrow = run(g, -100, 200, &[10, 60, -20, -30], &[0; 4]);
    assert_eq!(narrow, [40, 200, -80, -100]);
}

/// Derivative on measurement: a setpoint step gives no kick; the first
/// measurement gives none either (y[−1] = y[0]); a measurement step of 1000
/// at n = 1 gives u = 0, −Kd·1000 = −2000 (Kd = 2.0), 0, 0.
#[test]
fn derivative_on_measurement() {
    let g = GainsQ16 {
        kp: 0,
        ki: 0,
        kd: 2 << 16,
    };
    let full = |r: &[i16], y: &[i16]| run(g, i16::MIN, i16::MAX, r, y);
    assert_eq!(full(&[1000; 4], &[0; 4]), [0; 4]);
    assert_eq!(full(&[0; 4], &[1000; 4]), [0; 4]);
    assert_eq!(full(&[0; 4], &[0, 1000, 1000, 1000]), [0, -2000, 0, 0][..]);
}

/// Closed-form step responses on the fixed-point controller. Setpoint 0;
/// the measurement is 0 for n < 3 and −1000 from n = 3, so e[n] = 1000 and
/// the only measurement change is at n = 3. With Kp = 2.0, Ki = 0.25,
/// Kd = 1.5 (Q16.16 131072, 16384, 98304) every term is an exact integer,
/// so for n ≥ 3:
///
/// - P: u[n] = Kp·1000 = 2000;
/// - PI: u[n] = 2000 + 0.25·1000·(n − 3) = 2000 + 250·(n − 3) (forward
///   Euler: the error at n enters the integrator after u[n]);
/// - PD: u[3] = 2000 + 1.5·1000 = 3500 (the impulse at the step), then 2000;
///
/// and u[n] = 0 for n < 3. Nothing saturates in 40 samples.
#[test]
fn closed_form_step_responses() {
    let y: Vec<i16> = (0..40).map(|n| if n < 3 { 0 } else { -1000 }).collect();
    let r = [0i16; 40];
    let gains = |kp, ki, kd| GainsQ16 { kp, ki, kd };
    let p = run(gains(131_072, 0, 0), i16::MIN, i16::MAX, &r, &y);
    let pi = run(gains(131_072, 16_384, 0), i16::MIN, i16::MAX, &r, &y);
    let pd = run(gains(131_072, 0, 98_304), i16::MIN, i16::MAX, &r, &y);
    for n in 0..40 {
        let k = n as i32 - 3;
        let (wp, wpi, wpd) = if k < 0 {
            (0, 0, 0)
        } else {
            (2000, 2000 + 250 * k, if k == 0 { 3500 } else { 2000 })
        };
        assert_eq!(i32::from(p[n]), wp, "P n = {n}");
        assert_eq!(i32::from(pi[n]), wpi, "PI n = {n}");
        assert_eq!(i32::from(pd[n]), wpd, "PD n = {n}");
    }
}

/// An output range that excludes 0 (a servo's [1000, 3000]): the integrator
/// range is [min(1000, 0), max(3000, 0)] = [0, 3000], so with Ki = 0 it
/// stays 0, and P alone with Kp = 1.0, r = 1500, y = 0 gives 1500 every
/// sample. With Kp = 0, Ki = 0.5 and e = 1000 the integrator is 500·n until
/// it clamps at 3000 (n = 6), so u = 1000 (saturated), 1000, 1000, 1500,
/// 2000, 2500, 3000, 3000, …; with e = −1000 it falls by 500 a sample to
/// its lower limit 0, so u = 3000, 2500, 2000, 1500, 1000, 1000, 1000, ….
/// The mirror range [−3000, −1000] gives −1500 for r = −1500.
#[test]
fn offset_output_range() {
    let g = GainsQ16 {
        kp: 65_536,
        ki: 0,
        kd: 0,
    };
    assert_eq!(run(g, 1000, 3000, &[1500; 4], &[0; 4]), [1500; 4]);
    assert_eq!(run(g, -3000, -1000, &[-1500; 4], &[0; 4]), [-1500; 4]);
    let g = GainsQ16 {
        kp: 0,
        ki: 32_768,
        kd: 0,
    };
    let mut pid = PidQ15::new(g, 1000, 3000);
    let up: Vec<i16> = (0..9).map(|_| pid.step(1000, 0)).collect();
    assert_eq!(up, [1000, 1000, 1000, 1500, 2000, 2500, 3000, 3000, 3000]);
    assert_eq!(pid.integrator(), 3000 << 16);
    let down: Vec<i16> = (0..9).map(|_| pid.step(-1000, 0)).collect();
    assert_eq!(down, [3000, 2500, 2000, 1500, 1000, 1000, 1000, 1000, 1000]);
    assert_eq!(pid.integrator(), 0);
}

/// After `reset` the controller behaves as new.
#[test]
fn reset_returns_to_rest() {
    let (_, g, lo, hi, r, y) = cases().remove(0);
    let mut pid = PidQ15::new(g, lo, hi);
    let first: Vec<i16> = r.iter().zip(&y).map(|(&a, &b)| pid.step(a, b)).collect();
    pid.reset();
    let again: Vec<i16> = r.iter().zip(&y).map(|(&a, &b)| pid.step(a, b)).collect();
    assert_eq!(first, again);
}

/// The f64 controller on the same inputs, with gains v/2^16, signals and
/// limits v/2^15: 2^15·u_f64 is within ½ of the Q15 output, or beyond the
/// limit the Q15 output saturated at (the f64 arithmetic is exact here, so
/// the bound is the one rounding).
#[test]
fn q15_within_half_unit_of_f64() {
    for (what, g, lo, hi, r, y) in cases() {
        let q = |v: i16| f64::from(v) / 32768.0;
        let mut f = Pid64::new(g.to_f64(), q(lo), q(hi));
        for (n, ((&rq, &yq), &u)) in r.iter().zip(&y).zip(&run(g, lo, hi, &r, &y)).enumerate() {
            let uf = f.step(q(rq), q(yq)) * 32768.0;
            assert!(
                (f64::from(u) - uf).abs() <= 0.5,
                "{what} n = {n}: {u} vs {uf}"
            );
        }
    }
}
