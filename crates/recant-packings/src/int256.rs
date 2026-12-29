//! Exact fail-closed 256-bit two's-complement signed integer arithmetic.

use std::cmp::Ordering;
use std::fmt;

/// Exact 256-bit two's-complement signed integer stored in little-endian `u64` limbs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct I256(pub [u64; 4]);

impl I256 {
    /// Additive identity `0`.
    pub const ZERO: Self = Self([0, 0, 0, 0]);
    /// Multiplicative identity `1`.
    pub const ONE: Self = Self([1, 0, 0, 0]);
    /// Minimum representable signed value `-2^255`.
    pub const MIN: Self = Self([0, 0, 0, 1u64 << 63]);
    /// Maximum representable signed value `2^255 - 1`.
    pub const MAX: Self = Self([u64::MAX, u64::MAX, u64::MAX, u64::MAX >> 1]);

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

    /// Checked `1 << shift`, returning `None` if `shift >= 255`.
    #[must_use]
    pub fn checked_pow2(shift: u32) -> Option<Self> {
        if shift >= 255 {
            return None;
        }
        let mut limbs = [0u64; 4];
        limbs[(shift / 64) as usize] = 1u64 << (shift % 64);
        Some(Self(limbs))
    }

    /// Construct `1 << shift` for `shift < 255`.
    #[must_use]
    pub fn pow2(shift: u32) -> Self {
        Self::checked_pow2(shift).expect("I256::pow2 shift must be < 255")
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

    fn wrapping_neg(self) -> Self {
        let mut out = [!self.0[0], !self.0[1], !self.0[2], !self.0[3]];
        let mut carry = 1u64;
        for limb in &mut out {
            let (sum, overflow) = limb.overflowing_add(carry);
            *limb = sum;
            carry = u64::from(overflow);
        }
        Self(out)
    }

    /// Unsigned 256-bit magnitude limbs (exact even for `I256::MIN`).
    #[must_use]
    pub(crate) fn unsigned_abs_limbs(self) -> [u64; 4] {
        if self.is_negative() {
            self.wrapping_neg().0
        } else {
            self.0
        }
    }

    /// Checked negation, returning `None` on `I256::MIN`.
    #[must_use]
    pub fn checked_neg(self) -> Option<Self> {
        if self == Self::MIN {
            None
        } else {
            Some(self.wrapping_neg())
        }
    }

    /// Checked absolute value, returning `None` on `I256::MIN`.
    #[must_use]
    pub fn checked_abs(self) -> Option<Self> {
        if self.is_negative() {
            self.checked_neg()
        } else {
            Some(self)
        }
    }

    /// Checked signed addition, returning `None` on overflow.
    #[must_use]
    pub fn checked_add(self, rhs: Self) -> Option<Self> {
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for i in 0..4 {
            let sum = u128::from(self.0[i]) + u128::from(rhs.0[i]) + carry;
            out[i] = sum as u64;
            carry = sum >> 64;
        }
        let res = Self(out);
        if self.is_negative() == rhs.is_negative() && res.is_negative() != self.is_negative() {
            None
        } else {
            Some(res)
        }
    }

    /// Checked signed subtraction, returning `None` on overflow.
    #[must_use]
    pub fn checked_sub(self, rhs: Self) -> Option<Self> {
        let mut out = [0u64; 4];
        let mut borrow = 0u64;
        for i in 0..4 {
            let (d1, b1) = self.0[i].overflowing_sub(rhs.0[i]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            out[i] = d2;
            borrow = u64::from(b1 || b2);
        }
        let res = Self(out);
        if self.is_negative() != rhs.is_negative() && res.is_negative() != self.is_negative() {
            None
        } else {
            Some(res)
        }
    }

    /// Checked signed multiplication, returning `None` if the exact product exceeds `[MIN, MAX]`.
    #[must_use]
    pub fn checked_mul(self, rhs: Self) -> Option<Self> {
        if self.is_zero() || rhs.is_zero() {
            return Some(Self::ZERO);
        }
        let neg = self.is_negative() ^ rhs.is_negative();
        let a = self.unsigned_abs_limbs();
        let b = rhs.unsigned_abs_limbs();
        let mut prod = [0u64; 8];
        for i in 0..4 {
            let mut carry = 0u128;
            for j in 0..4 {
                let p = u128::from(a[i]) * u128::from(b[j]) + u128::from(prod[i + j]) + carry;
                prod[i + j] = p as u64;
                carry = p >> 64;
            }
            prod[i + 4] = carry as u64;
        }
        if (prod[4] | prod[5] | prod[6] | prod[7]) != 0 {
            return None;
        }
        let lo = [prod[0], prod[1], prod[2], prod[3]];
        if neg {
            if lo == Self::MIN.0 {
                Some(Self::MIN)
            } else if (lo[3] >> 63) != 0 {
                None
            } else {
                Some(Self(lo).wrapping_neg())
            }
        } else if (lo[3] >> 63) != 0 {
            None
        } else {
            Some(Self(lo))
        }
    }

    /// Checked signed left shift (`self * 2^shift`), returning `None` on overflow.
    #[must_use]
    pub fn checked_shl(self, shift: u32) -> Option<Self> {
        if self.is_zero() || shift == 0 {
            return Some(self);
        }
        if shift >= 256 {
            return None;
        }
        let mag = self.unsigned_abs_limbs();
        let bits = limbs_bit_length(mag);
        let shifted_bits = bits + shift as usize;
        if self.is_negative() {
            if shifted_bits > 256 {
                return None;
            }
            let shifted = shl_limbs(mag, shift);
            if shifted == Self::MIN.0 {
                return Some(Self::MIN);
            }
            if (shifted[3] >> 63) != 0 {
                return None;
            }
            Some(Self(shifted).wrapping_neg())
        } else {
            if shifted_bits > 255 {
                return None;
            }
            Some(Self(shl_limbs(mag, shift)))
        }
    }

    /// Logical right shift on unsigned magnitude limbs (`shift < 256`).
    #[must_use]
    pub(crate) fn shr_limbs(limbs: [u64; 4], shift: u32) -> [u64; 4] {
        if shift == 0 {
            return limbs;
        }
        if shift >= 256 {
            return [0; 4];
        }
        let word = (shift / 64) as usize;
        let bits = shift % 64;
        let mut out = [0u64; 4];
        for i in 0..(4 - word) {
            let mut v = limbs[i + word] >> bits;
            if bits > 0 && i + word + 1 < 4 {
                v |= limbs[i + word + 1] << (64 - bits);
            }
            out[i] = v;
        }
        out
    }

    /// Count of trailing zero bits in the magnitude (`256` if zero).
    #[must_use]
    pub fn trailing_zeros(self) -> u32 {
        let a = self.unsigned_abs_limbs();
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
        limbs_bit_length(self.0)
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
        let a = self.unsigned_abs_limbs();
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

pub(crate) fn limbs_bit_length(limbs: [u64; 4]) -> usize {
    for idx in (0..4).rev() {
        let limb = limbs[idx];
        if limb != 0 {
            return idx * 64 + (64 - limb.leading_zeros() as usize);
        }
    }
    0
}

pub(crate) fn shl_limbs(limbs: [u64; 4], shift: u32) -> [u64; 4] {
    if shift == 0 {
        return limbs;
    }
    if shift >= 256 {
        return [0; 4];
    }
    let word = (shift / 64) as usize;
    let bits = shift % 64;
    let mut out = [0u64; 4];
    for i in (word..4).rev() {
        let mut v = limbs[i - word] << bits;
        if bits > 0 && i > word {
            v |= limbs[i - word - 1] >> (64 - bits);
        }
        out[i] = v;
    }
    out
}

pub(crate) fn from_signed_limbs(limbs: [u64; 4], neg: bool) -> Option<I256> {
    if limbs == [0; 4] {
        return Some(I256::ZERO);
    }
    if neg {
        if limbs == I256::MIN.0 {
            Some(I256::MIN)
        } else if (limbs[3] >> 63) != 0 {
            None
        } else {
            Some(I256(limbs).wrapping_neg())
        }
    } else if (limbs[3] >> 63) != 0 {
        None
    } else {
        Some(I256(limbs))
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
            write!(f, "-{}", Self::fmt_magnitude(self.unsigned_abs_limbs()))
        } else {
            write!(f, "{}", Self::fmt_magnitude(self.0))
        }
    }
}
