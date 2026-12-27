#![doc = "RV32IM kernels for the DAG reports, also run natively by the integration tests."]
#![cfg_attr(target_os = "none", no_std)]

#[doc = "Advance a streaming word."]
#[inline(never)]
pub fn advance(x: u32) -> u32 {
    x.wrapping_add(0x9e37_79b9).rotate_left(7)
}

#[doc = "Fold two halves of the input."]
#[inline(never)]
pub fn fold(x: u32) -> u32 {
    x ^ x.rotate_right(16)
}

#[doc = "Invert the sign bit."]
#[inline(never)]
pub fn center(x: u32) -> u32 {
    x ^ 0x8000_0000
}

#[doc = "Merge two words."]
#[inline(never)]
pub fn join(a: u32, b: u32) -> u32 {
    a ^ b.rotate_left(11)
}

#[doc = "Merge three branches."]
#[inline(never)]
pub fn merge(a: u32, b: u32, c: u32) -> u32 {
    a ^ b.rotate_left(11) ^ c.rotate_right(7)
}

#[doc = "Emit four ordered samples from one seed."]
#[inline(never)]
pub fn burst(x: u32) -> (u32, u32, u32, u32) {
    (x, x.rotate_left(3), x ^ 0x1357_9bdf, !x)
}

#[doc = "Reduce four consecutive samples to one word."]
#[inline(never)]
pub fn decimate(a: u32, b: u32, c: u32, d: u32) -> u32 {
    a ^ b.rotate_left(5) ^ c.rotate_left(9) ^ d.rotate_left(13)
}

#[doc = "Accumulate two blocks modulo 2^32."]
#[inline(never)]
pub fn accumulate(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

#[doc = "Expand a seed into three distinct lanes."]
#[inline(never)]
pub fn expand(x: u32) -> (u32, u32, u32) {
    (x, x.rotate_right(5), x ^ 0x2468_ace0)
}

#[doc = "Combine two independent bursts without reordering the lanes."]
#[inline(never)]
pub fn collect(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32) -> (u32, u32, u32) {
    (a ^ d, b ^ e, c ^ f)
}
