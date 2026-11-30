//! A call that passes `-1` and `42` to parameters `%x` and `%x1`, one
//! name the start of the other (#970): compiled natively by the lifter's
//! tests and for RV32IM by `key_gen_ir::edge_ir`.

/// Four words of `x` and `x1`.
#[inline(never)]
pub fn mix(x: u32, x1: u32) -> [u32; 4] {
    [
        x.wrapping_add(x1),
        x ^ x1.rotate_left(3),
        x1.wrapping_sub(x),
        x.wrapping_mul(x1),
    ]
}

/// [`mix`] of `-1` and `42`, folded to two words.
pub fn caller() -> [u32; 2] {
    let m = mix(u32::MAX, 42);
    [m[0] ^ m[2], m[1].wrapping_add(m[3])]
}
