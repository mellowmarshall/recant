//! The lifter's third fixture (#263): real Rust that returns several
//! words, for the consuming contract (`recant_lift::consume`) and its
//! near misses. The tests compile this file alone, as the crate
//! `outputs` (it is no module of the fixture crate, so the fixture's
//! functions and counts stay as they are), and call the same functions
//! natively through `#[path]`.
#![cfg_attr(target_os = "none", no_std)]
/// A bijection of two words in registers (`{ i32, i32 }`): `a` updated
/// in place by `b`, the words returned swapped (output map `[1, 0]`).
#[inline(never)]
pub fn swap_add(a: u32, b: u32) -> (u32, u32) {
    let a = a.wrapping_add(b).rotate_left(5);
    (b, a)
}

/// Near miss: it looks like a bijection, but one word is a truncation
/// (16 bits of `b` dropped): it keeps the copy contract.
#[inline(never)]
pub fn drop_bits(a: u32, b: u32) -> (u32, u32) {
    (a ^ b, u32::from(b as u16))
}

/// Near miss: three words to two (the results are not a permutation of
/// the inputs' width), every update in place: the copy contract.
#[inline(never)]
pub fn three_to_two(a: u32, b: u32, c: u32) -> (u32, u32) {
    (a.wrapping_add(c), b ^ c)
}

/// Near miss: an input returned unchanged twice (`c`), through a return
/// slot, and `b` returned nowhere: the copy contract.
#[inline(never)]
pub fn twice(a: u32, b: u32, c: u32) -> (u32, u32, u32) {
    (a.wrapping_add(b), c, c)
}
