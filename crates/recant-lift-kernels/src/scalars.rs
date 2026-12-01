//! The lifter's fixture for results written through `&mut` scalars
//! (#51): real Rust algorithm steps whose results leave through `&mut
//! u32`, `&mut u16`, `&mut i16` and `&mut u8` parameters, which rustc
//! emits as `ptr noalias ... captures(none) dereferenceable(N)` loads and
//! stores (`recant_lift::memory`). The tests compile this file alone, as
//! the crate `scalars` (it is no module of the fixture crate, so the
//! fixture's functions and counts stay as they are), and call the same
//! functions natively through `#[path]`.
#![cfg_attr(target_os = "none", no_std)]

/// Write-only out-parameters, `ret void`: one decimal digit split off
/// (`itoa`'s step), quotient and remainder through two `&mut u32`.
#[inline(never)]
pub fn divmod10(n: u32, q: &mut u32, r: &mut u32) {
    *q = n / 10;
    *r = n % 10;
}

/// A write-only out-parameter beside a returned word: one limb of a
/// multi-precision add (carry in `cin & 1`, carry out through `cout`).
#[inline(never)]
pub fn add_carry(a: u32, b: u32, cin: u32, cout: &mut u32) -> u32 {
    let (s, c1) = a.overflowing_add(b);
    let (s, c2) = s.overflowing_add(cin & 1);
    *cout = u32::from(c1 | c2);
    s
}

/// Read-modify-write with a returned word: Marsaglia's xorshift32
/// (13, 17, 5) state step, returning the new state.
#[inline(never)]
pub fn xorshift32(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

/// Two read-modify-write `&mut u16`, `ret void`: one byte of Fletcher-16
/// (RFC 1146), both sums modulo 255.
#[inline(never)]
pub fn fletcher16_byte(s1: &mut u16, s2: &mut u16, byte: u8) {
    let a = (u32::from(*s1) + u32::from(byte)) % 255;
    let b = (u32::from(*s2) + a) % 255;
    *s1 = a as u16;
    *s2 = b as u16;
}

/// Read-modify-write `&mut i16`: a Q15 exponential moving average with
/// weight 1/8 (`acc += (x - acc) >> 3`).
#[inline(never)]
pub fn ema_q15(acc: &mut i16, x: i16) {
    let d = (i32::from(x) - i32::from(*acc)) >> 3;
    *acc = (i32::from(*acc) + d) as i16;
}

/// Read-modify-write `&mut u8` with a returned bit: one step of the
/// 8-bit Galois LFSR with taps 0xB8 (x^8 + x^6 + x^5 + x^4 + 1),
/// returning the bit shifted out.
#[inline(never)]
pub fn lfsr8(state: &mut u8) -> u8 {
    let s = *state;
    let out = s & 1;
    *state = (s >> 1) ^ (0u8.wrapping_sub(out) & 0xb8);
    out
}
