use crate::const_builtins_catalog::{Kind, Method};

pub(crate) const SHIFTS: [Method; 6] = [
    (
        "wrapping_shl",
        "fn wrapping_shl(self, n: u32) -> Self",
        "Shift left by `n % BITS` bits; the shift count wraps and the result never fails.",
        Kind::Int,
    ),
    (
        "wrapping_shr",
        "fn wrapping_shr(self, n: u32) -> Self",
        "Shift right by `n % BITS` bits; a signed receiver keeps its sign bit.",
        Kind::Int,
    ),
    (
        "overflowing_shl",
        "fn overflowing_shl(self, n: u32) -> (Self, bool)",
        "The tuple of `wrapping_shl(n)` and a flag that is `true` when `n >= BITS`.",
        Kind::Int,
    ),
    (
        "overflowing_shr",
        "fn overflowing_shr(self, n: u32) -> (Self, bool)",
        "The tuple of `wrapping_shr(n)` and a flag that is `true` when `n >= BITS`.",
        Kind::Int,
    ),
    (
        "unbounded_shl",
        "fn unbounded_shl(self, n: u32) -> Self",
        "Shift left by `n` bits; `n >= BITS` shifts out all bits and gives `0`.",
        Kind::Int,
    ),
    (
        "unbounded_shr",
        "fn unbounded_shr(self, n: u32) -> Self",
        "Shift right by `n` bits; `n >= BITS` gives `0`, or `-1` for a negative signed receiver.",
        Kind::Int,
    ),
];
