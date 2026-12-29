//! Normalized exact dyadic rationals (`num / 2^shift`) and reduced rational formatting.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Mul, Sub};

pub use crate::int256::I256;

/// Normalized exact dyadic rational `num / 2^shift`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Dyadic {
    num: I256,
    shift: u32,
}

impl Dyadic {
    /// Exact zero.
    pub const ZERO: Self = Self {
        num: I256::ZERO,
        shift: 0,
    };

    /// Exact one.
    pub const ONE: Self = Self {
        num: I256::ONE,
        shift: 0,
    };

    /// Construct and normalize `num / 2^shift`.
    #[must_use]
    pub fn new(num: I256, shift: u32) -> Self {
        if num.is_zero() {
            return Self::ZERO;
        }
        let tz = num.trailing_zeros().min(shift);
        if tz == 0 {
            return Self { num, shift };
        }
        let neg = num.is_negative();
        let reduced = num.abs().shr_unsigned(tz);
        Self {
            num: if neg { -reduced } else { reduced },
            shift: shift - tz,
        }
    }

    /// Construct from signed `num` and power-of-two denominator `den`.
    pub fn from_i128_pow2(num: i128, den: u128) -> Result<Self, String> {
        if den == 0 || (den & (den - 1)) != 0 {
            return Err("expected a positive power of two".to_string());
        }
        Ok(Self::new(I256::from_i128(num), den.trailing_zeros()))
    }

    /// Reduced numerator.
    #[must_use]
    pub const fn numerator(self) -> I256 {
        self.num
    }

    /// Exponent `k` of the reduced denominator `2^k`.
    #[must_use]
    pub const fn shift(self) -> u32 {
        self.shift
    }

    /// Reduced denominator as `u128` (exact whenever `shift < 128`).
    #[must_use]
    pub fn denominator_u128(self) -> u128 {
        1u128 << self.shift
    }

    /// True if equal to zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.num.is_zero()
    }

    /// Absolute value.
    #[must_use]
    pub fn abs(self) -> Self {
        Self {
            num: self.num.abs(),
            shift: self.shift,
        }
    }

    /// Convert to `f64`.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        self.num.to_f64() * 2.0f64.powi(-(self.shift as i32))
    }
}

impl Add for Dyadic {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        if self.is_zero() {
            return rhs;
        }
        if rhs.is_zero() {
            return self;
        }
        if self.shift >= rhs.shift {
            Self::new(self.num + (rhs.num << (self.shift - rhs.shift)), self.shift)
        } else {
            Self::new((self.num << (rhs.shift - self.shift)) + rhs.num, rhs.shift)
        }
    }
}

impl Sub for Dyadic {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        self + Self {
            num: -rhs.num,
            shift: rhs.shift,
        }
    }
}

impl Mul for Dyadic {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        if self.is_zero() || rhs.is_zero() {
            return Self::ZERO;
        }
        Self::new(self.num * rhs.num, self.shift + rhs.shift)
    }
}

impl Ord for Dyadic {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.shift >= other.shift {
            self.num.cmp(&(other.num << (self.shift - other.shift)))
        } else {
            (self.num << (other.shift - self.shift)).cmp(&other.num)
        }
    }
}

impl PartialOrd for Dyadic {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Dyadic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.shift == 0 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, I256::pow2(self.shift))
        }
    }
}

/// Format a reduced rational `num / den` (`den != 0`) identically to Python `fractions.Fraction`.
#[must_use]
pub fn format_reduced_fraction(mut num: i128, mut den: i128) -> String {
    assert!(den != 0, "zero denominator");
    if den < 0 {
        num = -num;
        den = -den;
    }
    let g = gcd_u128(num.unsigned_abs(), den.unsigned_abs()) as i128;
    num /= g;
    den /= g;
    if den == 1 {
        num.to_string()
    } else {
        format!("{num}/{den}")
    }
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}
