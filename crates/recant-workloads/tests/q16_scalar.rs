//! The Q16.16 scalar rules of `q16` against the independent reference in
//! `q16_ref`:
//!
//! - round half up: products and quotients equal ⌊r + ½⌋ of the exact
//!   rational r (quotient-and-remainder reference), with the ties of both
//!   signs checked by hand (+½ LSB → 1, −½ LSB → 0, −1½ → −1);
//! - overflow is an error, never a wrap or a clamp, at every operation;
//! - `isqrt` equals `u128::isqrt` for every v < 2^20, at k² − 1, k², k² + 1
//!   and 2^b ± 1 for every bit size, at 0 and `u128::MAX`, and on 10⁵
//!   pseudo-random values of every width; `sqrt_round` equals the nearest
//!   root by 4v ≥ (2r + 1)²;
//! - `wrap_angle` equals repeated ±2·PI into [−PI, PI) over a sweep and at
//!   the extremes;
//! - `from_f64` and `from_f64_q32` round half up exactly and refuse values
//!   that are out of range after rounding.

#[path = "q16_ref/round.rs"]
mod round;

#[path = "q16_ref/scalar.rs"]
mod scalar;

use recant_workloads::q16::{
    ONE, PI, Q16Error, add, div, from_f64, from_f64_q32, isqrt, mul, round_div, round_shift, sqrt,
    sqrt_round, sub, to_f64, to_f64_q32, wrap_angle,
};
use round::{rnd, wrap};
use scalar::{fit, sqrt_nearest};

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// An i32 of a random width, so small and large values both occur.
    fn i32(&mut self) -> i32 {
        let w = self.next() % 32;
        (self.next() as i32) >> w
    }
}

fn ref_mul(a: i32, b: i32) -> Result<i32, Q16Error> {
    let r = rnd(i128::from(a) * i128::from(b), 65536).unwrap();
    fit(r).map(|v| v as i32).ok_or(Q16Error::Overflow)
}

fn ref_div(a: i32, b: i32) -> Result<i32, Q16Error> {
    let r = rnd(i128::from(a) * 65536, i128::from(b)).ok_or(Q16Error::DivisionByZero)?;
    fit(r).map(|v| v as i32).ok_or(Q16Error::Overflow)
}

#[test]
fn ties_round_half_up() {
    // ±½ LSB, ±1½ LSB, ±2½ LSB as exact products and quotients.
    assert_eq!(mul(1, 32768), Ok(1));
    assert_eq!(mul(-1, 32768), Ok(0));
    assert_eq!(mul(3, 32768), Ok(2));
    assert_eq!(mul(-3, 32768), Ok(-1));
    assert_eq!(mul(-5, 32768), Ok(-2));
    assert_eq!(mul(1, 32767), Ok(0));
    assert_eq!(mul(-1, 32769), Ok(-1));
    assert_eq!(div(1, 2 * ONE), Ok(1));
    assert_eq!(div(-1, 2 * ONE), Ok(0));
    assert_eq!(div(1, -2 * ONE), Ok(0));
    assert_eq!(div(-3, 2 * ONE), Ok(-1));
    assert_eq!(round_shift(-3, 1), -1);
    assert_eq!(round_shift(3, 1), 2);
    assert_eq!(round_div(-5, 2), Ok(-2));
    assert_eq!(round_div(5, -2), Ok(-2));
    assert_eq!(round_div(7, 3), Ok(2));
    assert_eq!(round_div(8, 3), Ok(3));
    assert_eq!(round_div(-8, 3), Ok(-3));
    assert_eq!(round_div(-7, 3), Ok(-2));
    assert_eq!(mul(3 * ONE / 2, 3 * ONE / 2), Ok(9 * ONE / 4));
    assert_eq!(div(ONE, 3 * ONE), Ok(21845));
    assert_eq!(div(2 * ONE, 3 * ONE), Ok(43691));
    assert_eq!(div(-2 * ONE, 3 * ONE), Ok(-43691));
}

#[test]
fn products_and_quotients_match_reference() {
    let mut g = Rng(96);
    for _ in 0..200_000 {
        let (a, b) = (g.i32(), g.i32());
        assert_eq!(mul(a, b), ref_mul(a, b), "{a} · {b}");
        assert_eq!(div(a, b), ref_div(a, b), "{a} / {b}");
        assert_eq!(add(a, b).ok(), a.checked_add(b), "{a} + {b}");
        assert_eq!(sub(a, b).ok(), a.checked_sub(b), "{a} − {b}");
    }
}

#[test]
fn overflow_is_an_error() {
    assert_eq!(mul(182 * ONE, 182 * ONE), Err(Q16Error::Overflow));
    assert_eq!(mul(i32::MIN, i32::MIN), Err(Q16Error::Overflow));
    assert_eq!(mul(i32::MIN, -ONE), Err(Q16Error::Overflow));
    assert_eq!(mul(i32::MIN, ONE), Ok(i32::MIN));
    assert_eq!(mul(i32::MAX, ONE), Ok(i32::MAX));
    assert_eq!(div(ONE, 0), Err(Q16Error::DivisionByZero));
    assert_eq!(div(i32::MAX, 1), Err(Q16Error::Overflow));
    assert_eq!(div(i32::MIN, -ONE), Err(Q16Error::Overflow));
    assert_eq!(add(i32::MAX, 1), Err(Q16Error::Overflow));
    assert_eq!(sub(i32::MIN, 1), Err(Q16Error::Overflow));
    assert_eq!(round_div(1, 0), Err(Q16Error::DivisionByZero));
    // Extremes of the wide quotient: no intermediate overflows, and
    // −i128::MIN (from a negative divisor) is an overflow.
    assert_eq!(round_div(i128::MAX, 1), Ok(i128::MAX));
    assert_eq!(round_div(i128::MIN, 1), Ok(i128::MIN));
    assert_eq!(round_div(i128::MIN, -1), Err(Q16Error::Overflow));
    assert_eq!(round_div(1, i128::MIN), Err(Q16Error::Overflow));
    assert_eq!(round_div(i128::MAX, i128::MAX), Ok(1));
    assert_eq!(round_div(i128::MAX / 2 + 1, i128::MAX), Ok(1));
    assert_eq!(round_div(i128::MAX / 2, i128::MAX), Ok(0));
    assert_eq!(round_div(i128::MIN, 2), Ok(i128::MIN / 2));
    assert_eq!(round_shift(i128::MAX, 1), 1 << 126);
    assert_eq!(round_shift(i128::MIN, 127), -1);
    assert_eq!(round_shift(-7, 0), -7);
    assert_eq!(sqrt(-1), Err(Q16Error::NotPositiveDefinite));
}

#[test]
fn isqrt_is_exact_floor() {
    for v in 0..1u128 << 20 {
        assert_eq!(isqrt(v), v.isqrt(), "{v}");
    }
    let mut cases = vec![0, 1, 2, 3, 4, u128::MAX, u128::MAX - 1, 1 << 127];
    for b in 0..128 {
        let p = 1u128 << b;
        cases.extend([p - 1, p, p + 1]);
    }
    for b in 1..64 {
        let k = (1u128 << b) - 1;
        for k in [k, k + 1, k / 3 + 1] {
            cases.extend([k * k - 1, k * k, k * k + 1, k * k + k, k * k + k + 1]);
        }
    }
    let k = u128::from(u64::MAX);
    cases.extend([k * k - 1, k * k, k * k + 1, k * k + 2 * k]);
    let mut g = Rng(7);
    for _ in 0..100_000 {
        let v = (u128::from(g.next()) << 64 | u128::from(g.next())) >> (g.next() % 128);
        cases.push(v);
    }
    for v in cases {
        let r = isqrt(v);
        assert_eq!(r, v.isqrt(), "isqrt({v})");
        if v < 1 << 120 {
            assert_eq!(sqrt_round(v), sqrt_nearest(v), "sqrt_round({v})");
        }
    }
    assert_eq!(sqrt_round(u128::MAX), 1 << 64);
    assert_eq!(sqrt_round(2), 1);
    assert_eq!(sqrt_round(3), 2);
    assert_eq!(sqrt_round(6), 2);
    assert_eq!(sqrt_round(7), 3);
}

#[test]
fn q16_sqrt_rounds_to_nearest() {
    assert_eq!(sqrt(0), Ok(0));
    assert_eq!(sqrt(ONE), Ok(ONE));
    assert_eq!(sqrt(4 * ONE), Ok(2 * ONE));
    assert_eq!(sqrt(ONE / 4), Ok(ONE / 2));
    assert_eq!(sqrt(1), Ok(256));
    assert_eq!(sqrt(i32::MAX), Ok(11_863_283));
    let mut g = Rng(11);
    for _ in 0..100_000 {
        let a = g.i32().unsigned_abs() >> 1;
        let want = sqrt_nearest(u128::from(a) << 16) as i32;
        assert_eq!(sqrt(a as i32), Ok(want), "sqrt({a})");
        let exact = (f64::from(a) * 65536.0).sqrt();
        assert!((f64::from(want) - exact).abs() <= 0.5 + 1e-9, "sqrt({a})");
    }
}

#[test]
fn wrap_matches_whole_turns() {
    let mut cases: Vec<i32> = vec![i32::MIN, i32::MAX, 0, PI, -PI, PI - 1, -PI - 1, PI + 1];
    for k in -5000..=5000 {
        let c = 2 * i64::from(PI) * k;
        for d in [-PI - 1, -PI, -PI + 1, -1, 0, 1, PI - 1, PI, PI + 1] {
            if let Ok(v) = i32::try_from(c + i64::from(d)) {
                cases.push(v);
            }
        }
    }
    let mut a = -40 * ONE;
    while a < 40 * ONE {
        cases.push(a);
        a += 977;
    }
    for a in cases {
        let w = wrap_angle(a);
        assert_eq!(i128::from(w), wrap(i128::from(a)), "wrap({a})");
        assert!((-PI..PI).contains(&w), "wrap({a}) = {w}");
    }
    assert_eq!(wrap_angle(PI), -PI);
    assert_eq!(wrap_angle(-PI), -PI);
    assert_eq!(wrap_angle(PI - 1), PI - 1);
    assert_eq!(wrap_angle(3 * PI), -PI);
    assert_eq!(wrap_angle(-PI - 5), PI - 5);
    // π_q is round(π·2^16).
    assert_eq!(PI, (core::f64::consts::PI * 65536.0).round() as i32);
}

#[test]
fn from_f64_rounds_half_up_and_checks_range() {
    let lsb = 1.0 / 65536.0;
    assert_eq!(from_f64(0.5 * lsb), Ok(1));
    assert_eq!(from_f64(-0.5 * lsb), Ok(0));
    assert_eq!(from_f64(-1.5 * lsb), Ok(-1));
    assert_eq!(from_f64(0.49999 * lsb), Ok(0));
    assert_eq!(from_f64(-0.50001 * lsb), Ok(-1));
    assert_eq!(from_f64(1.0), Ok(ONE));
    assert_eq!(from_f64(-32768.0), Ok(i32::MIN));
    assert_eq!(from_f64(32768.0 - lsb), Ok(i32::MAX));
    assert_eq!(from_f64(32768.0 - 0.5 * lsb), Err(Q16Error::Overflow));
    assert_eq!(from_f64(32768.0), Err(Q16Error::Overflow));
    assert_eq!(from_f64(-32768.0 - lsb), Err(Q16Error::Overflow));
    // Rounds to i32::MIN: the range is checked after rounding.
    assert_eq!(from_f64(-32768.0 - 0.5 * lsb), Ok(i32::MIN));
    assert_eq!(from_f64(-32768.0 - 0.50001 * lsb), Err(Q16Error::Overflow));
    let lsb32 = 2f64.powi(-32);
    assert_eq!(from_f64_q32(0.5 * lsb32), Ok(1));
    assert_eq!(from_f64_q32(-0.5 * lsb32), Ok(0));
    assert_eq!(from_f64_q32(-1.5 * lsb32), Ok(-1));
    assert_eq!(from_f64_q32(1e-4), Ok(429_497));
    assert_eq!(from_f64_q32(-2f64.powi(31)), Ok(i64::MIN));
    assert_eq!(from_f64_q32(2f64.powi(31)), Err(Q16Error::Overflow));
    assert_eq!(from_f64_q32(f64::NAN), Err(Q16Error::Overflow));
    assert_eq!(from_f64_q32(1e40), Err(Q16Error::Overflow));
    assert_eq!(to_f64_q32(3 << 31), 1.5);
    assert_eq!(from_f64(f64::NAN), Err(Q16Error::Overflow));
    assert_eq!(from_f64(f64::INFINITY), Err(Q16Error::Overflow));
    let mut g = Rng(5);
    for _ in 0..10_000 {
        let v = g.i32();
        assert_eq!(from_f64(to_f64(v)), Ok(v));
    }
}
