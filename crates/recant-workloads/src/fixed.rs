#![doc = r"Signed fixed-point lifting with explicit overflow policies.

The raw integer represents units of 2^−16 or 2^−32. Products use
[`crate::q16::round_shift`] so both formats round to nearest, ties toward
positive infinity. The product and the aligned accumulator fit in i128
even for Q32.32 (their magnitudes are at most 2^126 and 2^95).
Saturation or wrapping applies only to the final result.

A lift maps (left, right) to (right, left + round(right × gain)).
The inverse recomputes the same increment from the preserved channel.
Only the modular update is reversible."]

use crate::q16::round_shift;
use crate::qgemm::Lcg;

macro_rules! fixed {
    ($name:ident, $raw:ty, $frac:expr, $draw:expr, $format:literal) => {
        #[doc = $format]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name(#[doc = "Raw signed bits."] pub $raw);

        impl $name {
            #[doc = "Number of fractional bits."]
            pub const FRAC_BITS: u32 = $frac;

            #[doc = "One in this format."]
            pub const ONE: Self = Self(1 << Self::FRAC_BITS);

            #[doc = "Add modulo the word size."]
            pub fn wrapping_add(self, rhs: Self) -> Self {
                Self(self.0.wrapping_add(rhs.0))
            }

            #[doc = "Subtract modulo the word size."]
            pub fn wrapping_sub(self, rhs: Self) -> Self {
                Self(self.0.wrapping_sub(rhs.0))
            }

            #[doc = "Clamp the sum to the representable range."]
            pub fn saturating_add(self, rhs: Self) -> Self {
                Self(self.0.saturating_add(rhs.0))
            }

            #[doc = "Clamp the difference to the representable range."]
            pub fn saturating_sub(self, rhs: Self) -> Self {
                Self(self.0.saturating_sub(rhs.0))
            }

            fn mac(self, x: Self, gain: Self) -> i128 {
                let product = i128::from(x.0) * i128::from(gain.0);
                round_shift(
                    (i128::from(self.0) << Self::FRAC_BITS) + product,
                    Self::FRAC_BITS,
                )
            }

            #[doc = "Round self + x × gain once, then wrap."]
            pub fn wrapping_mac(self, x: Self, gain: Self) -> Self {
                Self(self.mac(x, gain) as $raw)
            }

            #[doc = "Round self + x × gain once, then clamp."]
            pub fn saturating_mac(self, x: Self, gain: Self) -> Self {
                Self(
                    self.mac(x, gain)
                        .clamp(<$raw>::MIN.into(), <$raw>::MAX.into()) as $raw,
                )
            }

            #[doc = "One lifting step with a fixed gain."]
            pub fn lift(self, right: Self, gain: Self) -> (Self, Self) {
                (right, self.wrapping_mac(right, gain))
            }

            #[doc = "Recover both input words using the forward gain."]
            pub fn unlift(self, sum: Self, gain: Self) -> (Self, Self) {
                let increment = Self(0).wrapping_mac(self, gain);
                (sum.wrapping_sub(increment), self)
            }

            #[doc = "Stream reproducible full-width (left, right, gain) inputs from the suite LCG."]
            pub fn vectors(seed: u32) -> impl Iterator<Item = (Self, Self, Self)> {
                let mut rng = Lcg(seed);
                let mut draw = move || Self(($draw)(&mut rng));
                core::iter::from_fn(move || Some((draw(), draw(), draw())))
            }
        }
    };
}

fixed!(
    Q16,
    i32,
    crate::q16::FRAC_BITS,
    |g: &mut Lcg| g.next_u32() as i32,
    "Q16.16 scalar."
);
fixed!(
    Q32,
    i64,
    32,
    |g: &mut Lcg| (i64::from(g.next_u32()) << 32) | i64::from(g.next_u32()),
    "Q32.32 scalar."
);
