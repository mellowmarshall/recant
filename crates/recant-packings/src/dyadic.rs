//! Normalized fail-closed exact dyadic rationals (`num / 2^shift`) and reduced rational formatting.

use std::cmp::Ordering;
use std::fmt;

pub use crate::int256::I256;
use crate::int256::{from_signed_limbs, limbs_bit_length, shl_limbs};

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
        let reduced = I256::shr_limbs(num.unsigned_abs_limbs(), tz);
        let signed = from_signed_limbs(reduced, neg).expect("right shift preserves signed range");
        Self {
            num: signed,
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

    /// Reduced denominator as `u128`, returning `None` if `shift >= 128`.
    #[must_use]
    pub const fn checked_denominator_u128(self) -> Option<u128> {
        if self.shift >= 128 {
            None
        } else {
            Some(1u128 << self.shift)
        }
    }

    /// True if equal to zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.num.is_zero()
    }

    /// Checked absolute value, returning `None` if numerator is `I256::MIN`.
    #[must_use]
    pub fn checked_abs(self) -> Option<Self> {
        self.num.checked_abs().map(|num| Self {
            num,
            shift: self.shift,
        })
    }

    /// Checked exact addition, failing closed on `I256` overflow.
    pub fn checked_add(self, rhs: Self) -> Result<Self, String> {
        if self.is_zero() {
            return Ok(rhs);
        }
        if rhs.is_zero() {
            return Ok(self);
        }
        let (sum, shift) = if self.shift >= rhs.shift {
            let scaled = rhs
                .num
                .checked_shl(self.shift - rhs.shift)
                .ok_or("exact dyadic addition shift overflow")?;
            let sum = self
                .num
                .checked_add(scaled)
                .ok_or("exact dyadic addition overflow")?;
            (sum, self.shift)
        } else {
            let scaled = self
                .num
                .checked_shl(rhs.shift - self.shift)
                .ok_or("exact dyadic addition shift overflow")?;
            let sum = scaled
                .checked_add(rhs.num)
                .ok_or("exact dyadic addition overflow")?;
            (sum, rhs.shift)
        };
        Ok(Self::new(sum, shift))
    }

    /// Checked exact subtraction, failing closed on `I256` overflow.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, String> {
        if rhs.is_zero() {
            return Ok(self);
        }
        let (diff, shift) = if self.shift >= rhs.shift {
            let scaled = rhs
                .num
                .checked_shl(self.shift - rhs.shift)
                .ok_or("exact dyadic subtraction shift overflow")?;
            let diff = self
                .num
                .checked_sub(scaled)
                .ok_or("exact dyadic subtraction overflow")?;
            (diff, self.shift)
        } else {
            let scaled = self
                .num
                .checked_shl(rhs.shift - self.shift)
                .ok_or("exact dyadic subtraction shift overflow")?;
            let diff = scaled
                .checked_sub(rhs.num)
                .ok_or("exact dyadic subtraction overflow")?;
            (diff, rhs.shift)
        };
        Ok(Self::new(diff, shift))
    }

    /// Checked exact multiplication, failing closed on `I256` or exponent overflow.
    pub fn checked_mul(self, rhs: Self) -> Result<Self, String> {
        if self.is_zero() || rhs.is_zero() {
            return Ok(Self::ZERO);
        }
        let prod = self
            .num
            .checked_mul(rhs.num)
            .ok_or("exact dyadic multiplication overflow")?;
        let shift = self
            .shift
            .checked_add(rhs.shift)
            .ok_or("exact dyadic shift overflow")?;
        Ok(Self::new(prod, shift))
    }

    /// Convert to `f64`.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        self.num.to_f64() * 2.0f64.powi(-(self.shift as i32))
    }
}

fn cmp_limbs(a: [u64; 4], b: [u64; 4]) -> Ordering {
    for i in (0..4).rev() {
        let c = a[i].cmp(&b[i]);
        if c != Ordering::Equal {
            return c;
        }
    }
    Ordering::Equal
}

impl Ord for Dyadic {
    fn cmp(&self, other: &Self) -> Ordering {
        let s_sign = if self.is_zero() {
            0i8
        } else if self.num.is_negative() {
            -1
        } else {
            1
        };
        let o_sign = if other.is_zero() {
            0i8
        } else if other.num.is_negative() {
            -1
        } else {
            1
        };
        if s_sign != o_sign {
            return s_sign.cmp(&o_sign);
        }
        if s_sign == 0 {
            return Ordering::Equal;
        }
        let a_mag = self.num.unsigned_abs_limbs();
        let b_mag = other.num.unsigned_abs_limbs();
        let a_exp = (limbs_bit_length(a_mag) as i64) - i64::from(self.shift);
        let b_exp = (limbs_bit_length(b_mag) as i64) - i64::from(other.shift);
        let mag_ord = if a_exp != b_exp {
            a_exp.cmp(&b_exp)
        } else if self.shift >= other.shift {
            cmp_limbs(a_mag, shl_limbs(b_mag, self.shift - other.shift))
        } else {
            cmp_limbs(shl_limbs(a_mag, other.shift - self.shift), b_mag)
        };
        if s_sign > 0 {
            mag_ord
        } else {
            mag_ord.reverse()
        }
    }
}

impl PartialOrd for Dyadic {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn format_pow2_decimal(shift: u32) -> String {
    if let Some(v) = I256::checked_pow2(shift) {
        return v.to_string();
    }
    let mut digits = vec![1u32];
    for _ in 0..shift {
        let mut carry = 0u64;
        for d in &mut digits {
            let v = u64::from(*d) * 2 + carry;
            *d = (v % 1_000_000_000) as u32;
            carry = v / 1_000_000_000;
        }
        if carry > 0 {
            digits.push(carry as u32);
        }
    }
    let mut out = digits.pop().unwrap_or(0).to_string();
    while let Some(d) = digits.pop() {
        out.push_str(&format!("{d:09}"));
    }
    out
}

impl fmt::Display for Dyadic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.shift == 0 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, format_pow2_decimal(self.shift))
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
