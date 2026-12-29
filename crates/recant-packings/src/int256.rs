//! Exact 256-bit two's-complement signed integer arithmetic for exact dyadic proofs
//! and overflow-free 64-bit fixed-point interval bounds.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Mul, Neg, Shl, Sub};

/// Exact 256-bit two's-complement signed integer stored in little-endian `u64` limbs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct I256(pub [u64; 4]);

impl I256 {
    /// Additive identity `0`.
    pub const ZERO: Self = Self([0, 0, 0, 0]);
    /// Multiplicative identity `1`.
    pub const ONE: Self = Self([1, 0, 0, 0]);

    /// Construct from a signed 128-bit integer with sign extension.
    #[must_use]
    pub const fn from_i128(v: i128) -> Self {
        let bits = v as u128;
        let ext = if v < 0 { u64::MAX } else { 0 };
        Self([bits as u64, (bits >> 64) as u64, ext, ext])
    }

    /// Construct from an unsigned 128-bit integer.
    #[must_use]
    pub const fn from_u128(v: u128) -> Self {
        Self([v as u64, (v >> 64) as u64, 0, 0])
    }

    /// Construct `1 << shift` for `shift < 255`.
    #[must_use]
    pub fn pow2(shift: u32) -> Self {
        assert!(shift < 255, "I256::pow2 shift {shift} exceeds 254");
        let mut limbs = [0u64; 4];
        limbs[(shift / 64) as usize] = 1u64 << (shift % 64);
        Self(limbs)
    }

    /// True if equal to zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        (self.0[0] | self.0[1] | self.0[2] | self.0[3]) == 0
    }

    /// True if strictly negative.
    #[must_use]
    pub const fn is_negative(self) -> bool {
        (self.0[3] >> 63) != 0
    }

    /// Bitwise NOT (`~x == -x - 1`).
    #[must_use]
    pub const fn bitnot(self) -> Self {
        Self([!self.0[0], !self.0[1], !self.0[2], !self.0[3]])
    }

    /// Magnitude as a non-negative `I256`.
    #[must_use]
    pub fn abs(self) -> Self {
        if self.is_negative() { -self } else { self }
    }

    /// Logical right shift for non-negative values (`shift < 256`).
    #[must_use]
    pub fn shr_unsigned(self, shift: u32) -> Self {
        if shift == 0 {
            return self;
        }
        if shift >= 256 {
            return Self::ZERO;
        }
        let word = (shift / 64) as usize;
        let bits = shift % 64;
        let mut out = [0u64; 4];
        for i in 0..(4 - word) {
            let mut v = self.0[i + word] >> bits;
            if bits > 0 && i + word + 1 < 4 {
                v |= self.0[i + word + 1] << (64 - bits);
            }
            out[i] = v;
        }
        Self(out)
    }

    /// Count of trailing zero bits in the magnitude (`256` if zero).
    #[must_use]
    pub fn trailing_zeros(self) -> u32 {
        let a = self.abs().0;
        for (idx, &limb) in a.iter().enumerate() {
            if limb != 0 {
                return (idx as u32) * 64 + limb.trailing_zeros();
            }
        }
        256
    }

    /// Bit length of a non-negative integer (`0` for zero, matching Python `int.bit_length()`).
    #[must_use]
    pub fn bit_length(self) -> usize {
        for idx in (0..4).rev() {
            let limb = self.0[idx];
            if limb != 0 {
                return idx * 64 + (64 - limb.leading_zeros() as usize);
            }
        }
        0
    }

    /// Minimum two's-complement bit width needed to represent `self`.
    #[must_use]
    pub fn signed_bits(self) -> usize {
        let folded = if self.is_negative() {
            self.bitnot()
        } else {
            self
        };
        1 + folded.bit_length()
    }

    /// Convert to `f64` (exact up to 53 bits of significand).
    #[must_use]
    pub fn to_f64(self) -> f64 {
        let neg = self.is_negative();
        let a = self.abs().0;
        let mut val = 0.0f64;
        for &limb in a.iter().rev() {
            val = val * 18_446_744_073_709_551_616.0 + (limb as f64);
        }
        if neg { -val } else { val }
    }

    /// Convert to `u128` if non-negative and within `u128::MAX`.
    #[must_use]
    pub const fn to_u128(self) -> Option<u128> {
        if self.0[2] != 0 || self.0[3] != 0 {
            return None;
        }
        Some(self.0[0] as u128 | ((self.0[1] as u128) << 64))
    }

    fn fmt_magnitude(mut limbs: [u64; 4]) -> String {
        if limbs == [0; 4] {
            return "0".to_string();
        }
        let mut chunks = Vec::new();
        while limbs != [0; 4] {
            let mut rem = 0u128;
            for limb in limbs.iter_mut().rev() {
                let cur = (rem << 64) | u128::from(*limb);
                *limb = (cur / 1_000_000_000) as u64;
                rem = cur % 1_000_000_000;
            }
            chunks.push(rem as u32);
        }
        let mut out = String::new();
        if let Some(top) = chunks.pop() {
            out.push_str(&top.to_string());
            while let Some(c) = chunks.pop() {
                out.push_str(&format!("{c:09}"));
            }
        }
        out
    }
}

impl Neg for I256 {
    type Output = Self;

    fn neg(self) -> Self {
        let mut out = [!self.0[0], !self.0[1], !self.0[2], !self.0[3]];
        let mut carry = 1u64;
        for limb in &mut out {
            let (sum, overflow) = limb.overflowing_add(carry);
            *limb = sum;
            carry = u64::from(overflow);
        }
        Self(out)
    }
}

impl Add for I256 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for i in 0..4 {
            let sum = u128::from(self.0[i]) + u128::from(rhs.0[i]) + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        Self(out)
    }
}

impl Sub for I256 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        self + (-rhs)
    }
}

impl Mul for I256 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let neg = self.is_negative() ^ rhs.is_negative();
        let a = self.abs().0;
        let b = rhs.abs().0;
        let mut out = [0u64; 4];
        for i in 0..4 {
            let mut carry = 0u128;
            for j in 0..(4 - i) {
                let prod = u128::from(a[i]) * u128::from(b[j]) + u128::from(out[i + j]) + carry;
                out[i + j] = prod as u64;
                carry = prod >> 64;
            }
        }
        let mag = Self(out);
        if neg && !mag.is_zero() { -mag } else { mag }
    }
}

impl Shl<u32> for I256 {
    type Output = Self;

    fn shl(self, shift: u32) -> Self {
        if shift == 0 {
            return self;
        }
        if shift >= 256 {
            return Self::ZERO;
        }
        let word = (shift / 64) as usize;
        let bits = shift % 64;
        let mut out = [0u64; 4];
        for i in (word..4).rev() {
            let mut v = self.0[i - word] << bits;
            if bits > 0 && i > word {
                v |= self.0[i - word - 1] >> (64 - bits);
            }
            out[i] = v;
        }
        Self(out)
    }
}

impl Ord for I256 {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_negative(), other.is_negative()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => {
                for i in (0..4).rev() {
                    let c = self.0[i].cmp(&other.0[i]);
                    if c != Ordering::Equal {
                        return c;
                    }
                }
                Ordering::Equal
            }
        }
    }
}

impl PartialOrd for I256 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for I256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_negative() {
            write!(f, "-{}", Self::fmt_magnitude((-*self).0))
        } else {
            write!(f, "{}", Self::fmt_magnitude(self.0))
        }
    }
}
