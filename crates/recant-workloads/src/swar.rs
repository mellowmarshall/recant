#![doc = r"Reversible integer pairs packed into a single u128, lane zero first
in the least significant bits. Only input and output conversion visit
individual lanes.

The sign bits serve as carry guards. Addition clears both signs before
adding and restores their XOR. Subtraction sets each minuend sign and
clears each subtrahend sign to stop borrows, then corrects the signs.
Halving restores each lane's sign after the logical shift.

The DSP transform is the modular form of [`crate::wavelet::haar_step_int`].
The ML block couples two residual channels with ReLU. Each step preserves
the activation input, allowing exact reversal even when ReLU discarded
negative values or a residual wrapped."]

use crate::qgemm::Lcg;

macro_rules! packed {
    ($name:ident, $lane:ty, $lanes:literal, $format:literal) => {
        #[doc = $format]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name(#[doc = "Packed lane bits."] pub u128);

        impl $name {
            const WIDTH: u32 = <$lane>::BITS;
            const MASK: u128 = (1 << Self::WIDTH) - 1;
            const SIGNS: u128 = (u128::MAX / Self::MASK) << (Self::WIDTH - 1);

            #[doc = "Pack signed lanes, lane zero in the least significant bits."]
            pub fn from_lanes(lanes: [$lane; $lanes]) -> Self {
                Self(lanes.into_iter().rev().fold(0, |bits, lane| {
                    (bits << Self::WIDTH) | (lane as u128 & Self::MASK)
                }))
            }

            #[doc = "Unpack signed lanes in input order."]
            pub fn to_lanes(self) -> [$lane; $lanes] {
                core::array::from_fn(|i| (self.0 >> (i as u32 * Self::WIDTH)) as $lane)
            }

            #[doc = "Add independently modulo each lane width."]
            pub fn wrapping_add(self, rhs: Self) -> Self {
                let sum = (self.0 & !Self::SIGNS) + (rhs.0 & !Self::SIGNS);
                Self(sum ^ ((self.0 ^ rhs.0) & Self::SIGNS))
            }

            #[doc = "Subtract independently modulo each lane width."]
            pub fn wrapping_sub(self, rhs: Self) -> Self {
                let diff = (self.0 | Self::SIGNS) - (rhs.0 & !Self::SIGNS);
                Self(diff ^ (!(self.0 ^ rhs.0) & Self::SIGNS))
            }

            fn half(self) -> Self {
                Self(((self.0 >> 1) & !Self::SIGNS) | (self.0 & Self::SIGNS))
            }

            fn relu(self) -> Self {
                let signs = self.0 & Self::SIGNS;
                let lower = signs - (signs >> (Self::WIDTH - 1));
                Self(self.0 & !(signs | lower))
            }

            #[doc = "Return (odd + floor(detail / 2), detail) where detail = even − odd."]
            pub fn haar(self, odd: Self) -> (Self, Self) {
                let detail = self.wrapping_sub(odd);
                (odd.wrapping_add(detail.half()), detail)
            }

            #[doc = "Restore the even and odd channels from the Haar coefficients."]
            pub fn inverse_haar(self, detail: Self) -> (Self, Self) {
                let odd = self.wrapping_sub(detail.half());
                (detail.wrapping_add(odd), odd)
            }

            #[doc = "Return (u, v) where u = x + ReLU(y) and v = y + ReLU(u)."]
            pub fn residual(self, y: Self) -> (Self, Self) {
                let u = self.wrapping_add(y.relu());
                (u, y.wrapping_add(u.relu()))
            }

            #[doc = "Undo both residual updates in reverse order."]
            pub fn inverse_residual(self, v: Self) -> (Self, Self) {
                let y = v.wrapping_sub(self.relu());
                (self.wrapping_sub(y.relu()), y)
            }

            #[doc = "Stream reproducible pairs, four successive LCG words per packed value."]
            pub fn vectors(seed: u32) -> impl Iterator<Item = (Self, Self)> {
                let mut rng = Lcg(seed);
                let mut draw =
                    move || Self((0..4).fold(0, |v, _| (v << 32) | u128::from(rng.next_u32())));
                core::iter::from_fn(move || Some((draw(), draw())))
            }
        }
    };
}

packed!(I32x4, i32, 4, "Four signed 32-bit lanes.");
packed!(I16x8, i16, 8, "Eight signed 16-bit lanes.");
