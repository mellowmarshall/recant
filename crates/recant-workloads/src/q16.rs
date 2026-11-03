//! Q16.16 and Q32.32 fixed-point scalars for the integer EKF
//! ([`ekf_q16`](crate::ekf_q16)): the one rounding rule, the overflow
//! policy, the integer square root and the angle wrap.
//!
//! # Formats
//!
//! A Q16.16 value is an `i32` v that stands for v / 2^16: the range is
//! [−32768, 32768) with resolution 2^−16 ≈ 1.53·10⁻⁵. One unit of the last
//! place (LSB) is 2^−16. The state, the measurements and the angles are
//! Q16.16.
//!
//! A Q32.32 value is an `i64` v (two 32-bit words on the core) that stands
//! for v / 2^32: the range is about ±2.1·10⁹ with resolution
//! 2^−32 ≈ 2.3·10⁻¹⁰. The covariance path of the EKF is Q32.32.
//!
//! # Rounding: one rule
//!
//! Every operation computes its exact rational result in a wide integer
//! (`i128`) and rounds it **once** to the nearest multiple of 2^−16, with
//! ties toward +∞ ("round half up"): the result is ⌊r + ½⌋ in LSB for the
//! exact r. [`round_shift`] does this for a division by a power of two
//! (by arithmetic shifts), [`round_div`] for any divisor.
//! A product a·b of two Q16.16 values is exact in units of 2^−32 and is
//! rounded by a 16-bit [`round_shift`]; a quotient a/b is
//! [`round_div`]`(a·2^16, b)`.
//!
//! # Overflow policy
//!
//! Nothing wraps and nothing saturates. A result outside the range of its
//! format (`i32` or `i64`) is an error, [`Q16Error::Overflow`], which every
//! caller passes up. A division by zero is [`Q16Error::DivisionByZero`].
//! Wide intermediates that could leave `i128` (sums of Q32.32 products)
//! use checked arithmetic and are [`Q16Error::Overflow`] too.
//!
//! # Square root
//!
//! [`isqrt`] is the exact floor ⌊√v⌋ of a `u128`, by the bit-by-bit
//! (digit-by-digit, base 4) method: integer shifts, adds and compares only.
//! [`sqrt_round`] is the square root rounded to the nearest integer by the
//! same one rule: with r = ⌊√v⌋, the result is r + 1 if v − r² > r, else
//! r (√v ≥ r + ½ ⇔ v ≥ r² + r + ¼ ⇔ v > r² + r for integer v, so a tie
//! cannot occur). The Q16.16 root [`sqrt`] of a is `sqrt_round(a·2^16)`.
//!
//! # Angles
//!
//! Angles are Q16.16 radians. [`PI`] = round(π·2^16) = 205 887, which is
//! 0.416 LSB (6.4·10⁻⁶ rad) below π. [`wrap_angle`] maps a into
//! [−[`PI`], [`PI`]) by exact integer arithmetic,
//! a − 2·PI·⌊(a + PI) / (2·PI)⌋. Its circle, 2·PI = 411 774 LSB, is
//! 0.833 LSB (1.27·10⁻⁵ rad) shorter than 2π; that is the only error the
//! wrap adds, and only when it moves the angle.
//!
//! # Conversions
//!
//! [`from_f64`] and [`from_f64_q32`] convert a model constant once, before
//! the filter runs: x·2^f rounded half up, then range-checked (computed
//! exactly: s = x·2^f is exact in f64, and so is s − ⌊s⌋, which is 0 for
//! |s| ≥ 2^52). [`to_f64`] is exact; [`to_f64_q32`] rounds to nearest above
//! 2^53 LSB. The filter itself never uses floating point.

use core::fmt;

/// Number of fractional bits.
pub const FRAC_BITS: u32 = 16;

/// 1.0 in Q16.16.
pub const ONE: i32 = 1 << FRAC_BITS;

/// round(π·2^16) = 205 887 (module docs).
pub const PI: i32 = 205_887;

/// A Q16.16 operation that has no representable result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Q16Error {
    /// The rounded result is outside the `i32` range.
    Overflow,
    /// A division by zero.
    DivisionByZero,
    /// A Cholesky pivot that is not strictly positive.
    NotPositiveDefinite,
}

impl fmt::Display for Q16Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Overflow => "Q16.16 overflow",
            Self::DivisionByZero => "Q16.16 division by zero",
            Self::NotPositiveDefinite => "matrix not positive definite",
        })
    }
}

impl core::error::Error for Q16Error {}

/// ⌊v / 2^s + ½⌋ for 0 ≤ s ≤ 127: round half up of a shift (v itself
/// for s = 0), computed as ⌊v / 2^s⌋ plus bit s − 1 of v (two's
/// complement) so that no value can overflow.
pub fn round_shift(v: i128, s: u32) -> i128 {
    if s == 0 {
        v
    } else {
        (v >> s) + ((v >> (s - 1)) & 1)
    }
}

/// ⌊n / d + ½⌋: round half up of an exact quotient, computed without
/// overflow as q + [r ≥ d − r] with q = ⌊n/d⌋, r = n − q·d (for d < 0, of
/// −n / −d; −`i128::MIN` is an overflow).
pub fn round_div(n: i128, d: i128) -> Result<i128, Q16Error> {
    if d == 0 {
        return Err(Q16Error::DivisionByZero);
    }
    let (n, d) = if d < 0 {
        (n.checked_neg(), d.checked_neg())
    } else {
        (Some(n), Some(d))
    };
    let (n, d) = n.zip(d).ok_or(Q16Error::Overflow)?;
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    Ok(if r >= d - r { q + 1 } else { q })
}

/// v as an `i32`, or [`Q16Error::Overflow`].
pub fn narrow(v: i128) -> Result<i32, Q16Error> {
    i32::try_from(v).map_err(|_| Q16Error::Overflow)
}

/// a + b (exact), or overflow.
pub fn add(a: i32, b: i32) -> Result<i32, Q16Error> {
    a.checked_add(b).ok_or(Q16Error::Overflow)
}

/// a − b (exact), or overflow.
pub fn sub(a: i32, b: i32) -> Result<i32, Q16Error> {
    a.checked_sub(b).ok_or(Q16Error::Overflow)
}

/// a·b rounded half up, or overflow.
pub fn mul(a: i32, b: i32) -> Result<i32, Q16Error> {
    narrow(round_shift(i128::from(a) * i128::from(b), FRAC_BITS))
}

/// a / b rounded half up, or overflow or division by zero.
pub fn div(a: i32, b: i32) -> Result<i32, Q16Error> {
    narrow(round_div(i128::from(a) << FRAC_BITS, i128::from(b))?)
}

/// ⌊√v⌋, exactly, by the bit-by-bit method (module docs).
pub fn isqrt(v: u128) -> u128 {
    let (mut rem, mut root) = (v, 0u128);
    let mut bit = 1u128 << 126;
    while bit > rem {
        bit >>= 2;
    }
    while bit != 0 {
        if rem >= root + bit {
            rem -= root + bit;
            root = (root >> 1) + bit;
        } else {
            root >>= 1;
        }
        bit >>= 2;
    }
    root
}

/// √v rounded to the nearest integer (never a tie; module docs).
pub fn sqrt_round(v: u128) -> u128 {
    let r = isqrt(v);
    if v - r * r > r { r + 1 } else { r }
}

/// The Q16.16 square root of a ≥ 0, rounded to nearest; a negative a is
/// [`Q16Error::NotPositiveDefinite`].
pub fn sqrt(a: i32) -> Result<i32, Q16Error> {
    let v = u128::try_from(a).map_err(|_| Q16Error::NotPositiveDefinite)?;
    narrow(sqrt_round(v << FRAC_BITS) as i128)
}

/// a wrapped into [−PI, PI) (module docs).
pub fn wrap_angle(a: i32) -> i32 {
    let (a, pi) = (i64::from(a), i64::from(PI));
    let r = a - 2 * pi * (a + pi).div_euclid(2 * pi);
    r as i32
}

#[cfg(feature = "std")]
/// x·2^frac rounded half up, as an exact integer; overflow if it is not
/// finite or beyond 2^100.
fn quantize(x: f64, frac: u32) -> Result<i128, Q16Error> {
    let s = x * 2f64.powi(frac as i32);
    if !s.is_finite() || s.abs() >= 2f64.powi(100) {
        return Err(Q16Error::Overflow);
    }
    let f = s.floor();
    Ok((if s - f >= 0.5 { f + 1.0 } else { f }) as i128)
}

#[cfg(feature = "std")]
/// The Q16.16 value nearest x, ties up; overflow if out of range after
/// rounding or not finite (module docs).
pub fn from_f64(x: f64) -> Result<i32, Q16Error> {
    narrow(quantize(x, FRAC_BITS)?)
}

#[cfg(feature = "std")]
/// The Q32.32 value nearest x, ties up; overflow if out of range after
/// rounding or not finite (module docs).
pub fn from_f64_q32(x: f64) -> Result<i64, Q16Error> {
    i64::try_from(quantize(x, 32)?).map_err(|_| Q16Error::Overflow)
}

#[cfg(feature = "std")]
/// v / 2^32, rounded to nearest f64.
pub fn to_f64_q32(v: i64) -> f64 {
    v as f64 / 2f64.powi(32)
}

/// v / 2^16 (exact).
pub fn to_f64(v: i32) -> f64 {
    f64::from(v) / f64::from(ONE)
}
