//! CORDIC atan2 and hypot of `cordic`:
//!
//! - the constants follow their documented rules: α_i = round(atan(2^−i)·2^32),
//!   π/2·2^32 and 2^40/K rounded half up, recomputed here from f64 with
//!   each f64 value at least 0.02 units from a tie (so f64 decides the
//!   rounding);
//! - the vectoring output is bit-exact against the independent complex-form
//!   reference in `q16_ref/cordic.rs` on every test vector;
//! - against f64 `atan2` and `hypot` of the same (exact) inputs, the angle
//!   error, taken modulo 2π, is within the bound derived in the module docs
//!   from N = 20 iterations,
//!   0.5 + 2^16·atan(2^−19) + 21·2^−17 + 30/|v|_raw LSB (+ 0.834 LSB where
//!   the wrap can move the angle), and the magnitude error within
//!   0.5 + 20·√2·2^−16 + 3·10⁻¹²·|v|_raw LSB, over the full circle at six
//!   radii from 10⁻³ m to 32767 m, on and next to all four axes, on both
//!   sides of the branch cut, every vector in [−16, 16]², the i32 corners
//!   and 10⁵ pseudo-random vectors;
//! - every angle is in [−π, π) (Q16.16 π); `hypot` is an overflow error
//!   exactly when the magnitude leaves the i32 range;
//! - the rotation mode (`rotate`, `cos_sin`) is bit-exact against the
//!   reference's `turned` and within the bound of the module docs of the
//!   exact turn by the wrapped angle, on test vectors turned by edge,
//!   grid and pseudo-random angles.

use crate::cordic_ref;

use cordic_ref::{cordic_constants, polar, quantize, turned};
use core::f64::consts::{FRAC_PI_2, PI as PI64};
use recant_workloads::cordic::{
    ATAN_TABLE, HALF_PI, INV_GAIN, ITERATIONS, atan2, cos_sin, hypot, rotate, vector,
};
use recant_workloads::ekf_nav::wrap_angle as wrap64;
use recant_workloads::q16::{PI, Q16Error, wrap_angle};

/// Distance of x·2^bits from the nearest rounding tie (k + ½).
fn tie_distance(x: f64, bits: i32) -> f64 {
    let s = x * 2f64.powi(bits);
    (s - s.floor() - 0.5).abs()
}

#[test]
fn constants_follow_their_rules() {
    let (table, half_pi, inv_k) = cordic_constants(ITERATIONS);
    for (i, (&lib, want)) in ATAN_TABLE.iter().zip(&table).enumerate() {
        assert_eq!(i128::from(lib), *want, "α_{i}");
        let a = (-(i as f64)).exp2().atan();
        assert!(tie_distance(a, 32) >= 0.02, "α_{i} is near a tie");
    }
    assert_eq!(i128::from(HALF_PI), half_pi);
    assert!(tie_distance(FRAC_PI_2, 32) >= 0.02);
    assert_eq!(i128::from(INV_GAIN), inv_k);
    let k: f64 = (0..ITERATIONS)
        .map(|i| (1.0 + (-2.0 * i as f64).exp2()).sqrt())
        .product();
    assert!(tie_distance(1.0 / k, 40) >= 0.02);
    assert_eq!(ITERATIONS, 20);
    assert!(65536.0 * 2f64.powi(-19).atan() < 0.126);
}

/// The test vectors (raw Q16.16), all nonzero.
fn vectors() -> Vec<(i32, i32)> {
    let mut v = Vec::new();
    let q = |m: f64| (m * 65536.0).round() as i32;
    for r in [1e-3, 0.01, 1.0, 37.5, 1000.0, 32767.0] {
        for k in 0..4096 {
            let t = -PI64 + 2.0 * PI64 * (f64::from(k) + 0.37) / 4096.0;
            v.push((q(r * t.cos()), q(r * t.sin())));
        }
    }
    for r in [1, 2, 3, 100, 65536, 1 << 30, i32::MAX] {
        for d in [-2, -1, 0, 1, 2] {
            v.extend([(r, d), (-r, d), (d, r), (d, -r)]);
        }
    }
    v.extend([(i32::MIN, 0), (0, i32::MIN), (i32::MIN, -1), (i32::MIN, 1)]);
    for x in [i32::MIN, i32::MAX] {
        for y in [i32::MIN, i32::MAX] {
            v.push((x, y));
        }
    }
    for x in -16..=16 {
        for y in -16..=16 {
            if (x, y) != (0, 0) {
                v.push((x, y));
            }
        }
    }
    let mut s = 96u32;
    let mut next = || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s as i32
    };
    for _ in 0..100_000 {
        let w = next().unsigned_abs() % 31;
        v.push((next() >> w, next() >> w));
    }
    v
}

#[test]
fn bit_exact_against_reference() {
    for (x, y) in vectors() {
        let p = vector(x, y);
        let (mag, ang) = polar(i128::from(x), i128::from(y));
        assert_eq!(
            (i128::from(p.magnitude), i128::from(p.angle)),
            (mag, ang),
            "({x}, {y})"
        );
    }
    assert_eq!(polar(0, 0), (0, 0));
    assert_eq!((vector(0, 0).magnitude, vector(0, 0).angle), (0, 0));
}

#[test]
fn within_derived_bounds_of_f64() {
    let n = ITERATIONS as f64;
    let base = 0.5 + 65536.0 * 2f64.powi(-19).atan() + (n + 1.0) * 2f64.powi(-17);
    let (mut worst_a, mut worst_m) = (0.0f64, 0.0f64);
    for (x, y) in vectors() {
        let (xf, yf) = (f64::from(x) / 65536.0, f64::from(y) / 65536.0);
        let len = f64::from(x).hypot(f64::from(y));
        let truth = yf.atan2(xf);
        let a = atan2(y, x);
        assert!((-PI..PI).contains(&a), "atan2 of ({x}, {y}) = {a}");
        let err = wrap64(f64::from(a) / 65536.0 - truth).abs() * 65536.0;
        let bound = base + 1.5 * n / len;
        let near_cut = truth.abs() * 65536.0 + bound >= f64::from(PI) - 0.5;
        let bound = bound + if near_cut { 0.834 } else { 0.0 } + 1e-6;
        assert!(err <= bound, "angle of ({x}, {y}): {err} LSB > {bound}");
        if len >= 65536.0 {
            worst_a = worst_a.max(err);
        }
        let m = vector(x, y).magnitude;
        let merr = (m as f64 - len).abs();
        let mbound = 0.5 + n * 2f64.sqrt() / 65536.0 + 3e-12 * len + 1e-6;
        assert!(merr <= mbound, "hypot of ({x}, {y}): {merr} LSB > {mbound}");
        worst_m = worst_m.max(merr);
        match i32::try_from(m) {
            Ok(v) => assert_eq!(hypot(x, y), Ok(v)),
            Err(_) => assert_eq!(hypot(x, y), Err(Q16Error::Overflow)),
        }
    }
    eprintln!("worst angle error (|v| ≥ 1 m) {worst_a:.4} LSB, magnitude {worst_m:.4} LSB");
    assert_eq!(hypot(i32::MAX, i32::MAX), Err(Q16Error::Overflow));
    assert_eq!(hypot(3 << 16, 4 << 16), Ok(5 << 16));
    assert_eq!(hypot(0, 0), Ok(0));
    assert_eq!(atan2(0, 0), 0);
}

#[test]
fn branch_cut_and_quadrants() {
    // 1 m above and below the negative x axis at 100 m: ±(π − 0.01 rad),
    // ±(PI − 655.36) LSB in the Q16.16 circle.
    let (r, m) = (100 << 16, 1 << 16);
    let (above, below) = (atan2(m, -r), atan2(-m, -r));
    assert!((PI - 656..=PI - 654).contains(&above), "{above}");
    assert!((-PI + 654..=-PI + 656).contains(&below), "{below}");
    // Within ½ LSB of ±π the angle rounds to PI and wraps to −PI.
    for y in [-1, 0, 1] {
        assert_eq!(atan2(y, -r), -PI, "atan2({y}, −100 m)");
    }
    for (y, x, want) in [
        (r, 0, FRAC_PI_2),
        (-r, 0, -FRAC_PI_2),
        (0, r, 0.0),
        (r, r, PI64 / 4.0),
        (r, -r, 3.0 * PI64 / 4.0),
        (-r, -r, -3.0 * PI64 / 4.0),
        (-r, r, -PI64 / 4.0),
    ] {
        let a = f64::from(atan2(y, x)) / 65536.0;
        assert!((a - want).abs() * 65536.0 <= 0.63, "atan2({y}, {x}) = {a}");
    }
    assert_eq!(quantize(PI64, 16), i128::from(PI));
}

/// The rotation test angles (raw Q16.16): the edges 0, ±π/2 and ±π with
/// their neighbours, a grid over [−2π, 2π] and the i32 extremes.
fn angles() -> Vec<i32> {
    let mut a = vec![0, 1, -1, i32::MAX, i32::MIN];
    for e in [102_944, 205_887, 411_774] {
        for d in [-1, 0, 1] {
            a.extend([e + d, -e + d]);
        }
    }
    a.extend((-512..=512).map(|k| k * 823));
    a
}

#[test]
fn rotation_bit_exact_and_within_derived_bounds_of_f64() {
    let n = ITERATIONS as f64;
    let mut s = 2131u32;
    let mut next = || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s as i32
    };
    let angles = angles();
    let mut cases: Vec<(i32, i32, i32)> = Vec::new();
    for &t in &angles {
        cases.extend([(65536, 0, t), (0, 65536, t), (i32::MAX, i32::MIN, t)]);
    }
    for (k, (x, y)) in vectors().into_iter().enumerate().step_by(7) {
        cases.push((x, y, angles[k % angles.len()]));
        cases.push((x, y, next()));
    }
    let mut worst = 0.0f64;
    for (x, y, t) in cases {
        let (rx, ry) = rotate(x, y, t);
        let want = turned(i128::from(x), i128::from(y), i128::from(t));
        assert_eq!((i128::from(rx), i128::from(ry)), want, "({x}, {y}) by {t}");
        let w = f64::from(wrap_angle(t)) / 65536.0;
        let (xf, yf) = (f64::from(x), f64::from(y));
        let (ex, ey) = (xf * w.cos() - yf * w.sin(), xf * w.sin() + yf * w.cos());
        let len = xf.hypot(yf);
        let bound = 0.5
            + len * (2f64.powi(-19) + 10.5 * 2f64.powi(-32) + 1e-12)
            + n * 2f64.sqrt() / 65536.0
            + 1e-6;
        let err = (rx as f64 - ex).abs().max((ry as f64 - ey).abs());
        assert!(err <= bound, "({x}, {y}) by {t}: {err} LSB > {bound}");
        if (x, y) == (65536, 0) {
            assert_eq!(cos_sin(t), (rx as i32, ry as i32));
            worst = worst.max(err);
        }
    }
    eprintln!("worst cos_sin error {worst:.4} LSB");
    assert!(worst <= 0.63, "{worst}");
    assert_eq!(cos_sin(0), (65536, 0));
    let last = ATAN_TABLE[ITERATIONS - 1];
    for i in 0..ITERATIONS {
        let rest: i64 = ATAN_TABLE[i + 1..].iter().sum();
        assert!(ATAN_TABLE[i] <= rest + last, "α_{i}");
    }
    assert!(HALF_PI <= ATAN_TABLE.iter().sum::<i64>() + last);
}
