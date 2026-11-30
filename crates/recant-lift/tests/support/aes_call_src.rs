//! Callers of `aes128::sbox` (#1026), compiled with the real
//! `recant-workloads/src/aes128.rs` as module `calls` of the `no_std`
//! crate `aes_call` (`aes_call_ir.rs`): each call of a never-inlined pure
//! scalar function stays a `call` in the RV32IM IR.

use crate::aes128::{gmul, sbox};

/// FIPS-197 §5.2's `SubWord(RotWord(t)) ^ Rcon` on a word: the step
/// `aes128::expand_key` takes every fourth word, four calls of `sbox`.
pub fn sub_word(t: u32, rcon: u8) -> u32 {
    let b = t.to_le_bytes();
    u32::from_le_bytes([sbox(b[1]) ^ rcon, sbox(b[2]), sbox(b[3]), sbox(b[0])])
}

/// Ten rounds of [`sub_word`] on a key column with the round constant
/// doubled in GF(2^8) after each, as `aes128::expand_key` does: a counted
/// loop of one block that calls `sbox` four times a pass.
pub fn rcon_chain(x: u32) -> u32 {
    let mut w = x;
    let mut rcon = 1u8;
    for _ in 0..10 {
        let b = w.to_le_bytes();
        w ^= u32::from_le_bytes([sbox(b[1]) ^ rcon, sbox(b[2]), sbox(b[3]), sbox(b[0])]);
        rcon = (rcon << 1) ^ (if rcon & 0x80 != 0 { 0x1b } else { 0 });
    }
    w
}

/// `aes128::gmul` behind a call: a pure scalar function of two arguments.
#[inline(never)]
pub fn mul(a: u8, b: u8) -> u8 {
    gmul(a, b)
}

/// MixColumns' first row on one column's bytes: two calls of [`mul`].
pub fn mix_row(a: u8, b: u8, c: u8, d: u8) -> u8 {
    mul(a, 2) ^ mul(b, 3) ^ c ^ d
}

/// A byte substituted, then doubled: a callee that calls `sbox` and
/// [`mul`] itself.
#[inline(never)]
pub fn sub_double(a: u8) -> u8 {
    mul(sbox(a), 2)
}

/// Two calls of [`sub_double`] and one of `sbox`: callees two calls deep,
/// each lifted once.
pub fn sub_mix(a: u8, b: u8) -> u8 {
    sub_double(a) ^ sub_double(b) ^ sbox(a ^ b)
}

/// A call on one arm of a branch (#1026's first review): `sbox(a)` when
/// `c`, else `a`.
pub fn cond_call(a: u8, c: bool) -> u8 {
    if c { sbox(a) } else { a }
}

/// One value for both of [`mul`]'s parameters: `a` squared in GF(2^8).
pub fn alias_mul(a: u8) -> u8 {
    mul(a, a)
}

/// A call's result the next call's argument.
pub fn sbox_twice(a: u8) -> u8 {
    sbox(sbox(a))
}
