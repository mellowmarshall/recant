use crate::const_builtins_catalog::{Kind, Method};

pub(crate) const SIGNED: [Method; 11] = [
    (
        "is_positive",
        "fn is_positive(self) -> bool",
        "True when a signed integer is greater than 0; `0` is not positive.",
        Kind::Signed,
    ),
    (
        "is_negative",
        "fn is_negative(self) -> bool",
        "True when a signed integer is less than 0; `0` is not negative.",
        Kind::Signed,
    ),
    (
        "saturating_abs",
        "fn saturating_abs(self) -> Self",
        "Absolute value of a signed integer; `MIN` gives `MAX`, so the result never overflows.",
        Kind::Signed,
    ),
    (
        "saturating_neg",
        "fn saturating_neg(self) -> Self",
        "Negation of a signed integer; `MIN` gives `MAX`, so the result never overflows.",
        Kind::Signed,
    ),
    (
        "unsigned_abs",
        "fn unsigned_abs(self) -> Unsigned",
        "Absolute value of a signed integer as the unsigned type of the same width (`i8` gives `u8`); `MIN` is exact.",
        Kind::Signed,
    ),
    (
        "div_euclid",
        "fn div_euclid(self, rhs: Self) -> Self",
        "Euclidean quotient, which pairs with a remainder that is never negative; a zero divisor or `MIN.div_euclid(-1)` is an error.",
        Kind::Int,
    ),
    (
        "rem_euclid",
        "fn rem_euclid(self, rhs: Self) -> Self",
        "Euclidean remainder in `0..rhs.abs()`; a zero divisor or `MIN.rem_euclid(-1)` is an error.",
        Kind::Int,
    ),
    (
        "wrapping_abs",
        "fn wrapping_abs(self) -> Self",
        "Absolute value of a signed integer; `MIN` wraps and stays `MIN`.",
        Kind::Signed,
    ),
    (
        "overflowing_abs",
        "fn overflowing_abs(self) -> (Self, bool)",
        "The tuple of `wrapping_abs()` and a flag that is `true` only for `MIN`.",
        Kind::Signed,
    ),
    (
        "widening_mul",
        "fn widening_mul(self, rhs: Self) -> (Self, Self)",
        "The full unsigned product `self * rhs` as the tuple `(low, high)` of two halves at the receiver width.",
        Kind::UnsignedOrWord,
    ),
    (
        "carrying_mul",
        "fn carrying_mul(self, rhs: Self, carry: Self) -> (Self, Self)",
        "The full unsigned `self * rhs + carry` as the tuple `(low, high)`; the result never overflows.",
        Kind::UnsignedOrWord,
    ),
];
