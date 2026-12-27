//! Scalar streaming functions compiled both natively and for RV32IM.
#![cfg_attr(target_os = "none", no_std)]

/// Add a Weyl increment and rotate the word.
#[inline(never)]
pub fn advance(x: u32) -> u32 {
    x.wrapping_add(0x9e37_79b9).rotate_left(7)
}

/// Fold the high and low halves of a word.
#[inline(never)]
pub fn mix(x: u32) -> u32 {
    x ^ x.rotate_right(16)
}

/// Offset binary to two's complement.
#[inline(never)]
pub fn center(x: u32) -> u32 {
    x ^ 0x8000_0000
}

/// Keep the top eight bits of a sample.
#[inline(never)]
pub fn quantize(x: u32) -> u8 {
    (x >> 24) as u8
}

/// Convert an eight-bit code to a left-aligned sample.
#[inline(never)]
pub fn expand(x: u8) -> u32 {
    u32::from(x) << 24
}

/// Merge two branch results.
#[inline(never)]
pub fn join(a: u32, b: u32) -> u32 {
    a ^ b.rotate_left(11)
}

/// Flip the sign bit of a 16-bit sample.
#[inline(never)]
pub fn offset(x: u16) -> u16 {
    x ^ 0x8000
}

/// Combine two successive samples in one 32-bit word.
#[inline(never)]
pub fn pair(a: u16, b: u16) -> u32 {
    u32::from(a).rotate_left(7) ^ u32::from(b)
}
