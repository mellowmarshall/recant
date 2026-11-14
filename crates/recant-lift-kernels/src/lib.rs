//! Fixture for the LLVM-IR lifter (`crates/recant-lift`, issue #132).
//!
//! The kernels come from the workload suite's own source files (included
//! with `#[path]`, so there is one source), wrapped as `pub fn`s on
//! scalars: no pointer, no memory. The ChaCha20 quarter round returns four
//! words: `qr` returns all four (one lift, #263), and `qr_a`..`qr_d` one
//! each (each a whole quarter round; LLVM drops what the word does not
//! need). The lifter's tests
//! compile this file with `rustc --emit=llvm-ir` and lift the wrappers by
//! their Rust paths (`kernels::qr_a`).
//!
//! The `ops_*` functions are real Rust written to reach every operator
//! family of the subset (wider coverage than the kernels need). The
//! `refused_*` functions are real Rust whose IR is outside the
//! lifter's subset (memory, a call, a float, a 64-bit word, loops whose
//! update is not reversible in place).
#![cfg_attr(target_os = "none", no_std)]
// the workloads' sources name `alloc::vec::Vec` (recant-workloads is
// `no_std` with `alloc`, #135)
extern crate alloc;

#[path = "../../recant-workloads/src/chacha20.rs"]
pub mod chacha20;
#[path = "../../recant-workloads/src/crc32.rs"]
pub mod crc32;
#[path = "../../recant-workloads/src/q16.rs"]
pub mod q16;
#[path = "../../recant-workloads/src/quant.rs"]
pub mod quant;

/// The whole ChaCha20 quarter round: four words in, four out (rustc
/// returns them through a return slot, #263).
#[inline(never)]
pub fn qr(a: u32, b: u32, c: u32, d: u32) -> (u32, u32, u32, u32) {
    chacha20::quarter_round(a, b, c, d)
}

/// Word `a` of the ChaCha20 quarter round.
#[inline(never)]
pub fn qr_a(a: u32, b: u32, c: u32, d: u32) -> u32 {
    chacha20::quarter_round(a, b, c, d).0
}

/// Word `b` of the ChaCha20 quarter round.
#[inline(never)]
pub fn qr_b(a: u32, b: u32, c: u32, d: u32) -> u32 {
    chacha20::quarter_round(a, b, c, d).1
}

/// Word `c` of the ChaCha20 quarter round.
#[inline(never)]
pub fn qr_c(a: u32, b: u32, c: u32, d: u32) -> u32 {
    chacha20::quarter_round(a, b, c, d).2
}

/// Word `d` of the ChaCha20 quarter round.
#[inline(never)]
pub fn qr_d(a: u32, b: u32, c: u32, d: u32) -> u32 {
    chacha20::quarter_round(a, b, c, d).3
}

/// The near misses of straight-line updates in place (#258), each a
/// value that keeps its own ancilla: a rotation whose amount reads the
/// rotated word (`fshl(a, a, a)`, `a`'s last use), an `and` and an even
/// multiplication (no reversible update), and an `add` whose operands are
/// both read again later. The last `xor`s are updates in place.
#[inline(never)]
pub fn ops_inplace(a: u32, b: u32) -> u32 {
    let s = a.wrapping_add(b);
    let m = b.wrapping_mul(6) & s;
    (s.wrapping_add(b) ^ m) ^ a.rotate_left(a)
}

/// Word `a` after `n` quarter rounds: a loop with a run-time trip count.
#[inline(never)]
pub fn qr_rounds_a(a: u32, b: u32, c: u32, d: u32, n: u32) -> u32 {
    let mut s = (a, b, c, d);
    for _ in 0..n {
        s = chacha20::quarter_round(s.0, s.1, s.2, s.3);
    }
    s.0
}

/// One CRC-32 bit step.
#[inline(never)]
pub fn crc32_step(crc: u32, bit: bool) -> u32 {
    crc32::step(crc, bit)
}

/// The CRC-32 register after one byte (eight bit steps).
#[inline(never)]
pub fn crc32_byte(crc: u32, byte: u8) -> u32 {
    crc32::update_byte(crc, byte)
}

/// Operator coverage, `i8` shifts by a run-time amount.
#[inline(never)]
pub fn ops_shift8(a: u8, n: u8) -> u8 {
    let n = u32::from(n);
    a.wrapping_shl(n) ^ a.wrapping_shr(n) ^ ((a as i8).wrapping_shr(n) as u8)
}

/// Operator coverage, a funnel shift of two different words.
#[inline(never)]
pub fn ops_funnel(a: u32, b: u32, n: u32) -> u32 {
    let n = n & 31;
    if n == 0 {
        a
    } else {
        (a << n) | (b >> (32 - n))
    }
}

/// Operator coverage, `sext` from `i1` and from `i8`.
#[inline(never)]
pub fn ops_sext(b: bool, c: i8, x: i32) -> i32 {
    (-i32::from(b)) ^ i32::from(c).wrapping_mul(x)
}

/// Operator coverage, `i8` signed and `i16` unsigned min and max.
#[inline(never)]
pub fn ops_minmax(a: i8, b: i8, c: u16, d: u16) -> u32 {
    let s = (a.min(b) ^ (a.max(b) << 1)) as u8;
    let u = c.min(d) ^ (c.max(d) >> 1);
    u32::from(s) | (u32::from(u) << 8)
}

/// Operator coverage, nested branches that meet in one phi.
#[inline(never)]
pub fn ops_branches(a: u32, b: u32, c: u32) -> u32 {
    let mut r = a;
    if a > b {
        r = r.wrapping_mul(b);
        if c & 1 == 0 {
            r ^= c;
        } else {
            r = r.rotate_left(3);
        }
    } else if b > c {
        r = r.wrapping_add(c);
    } else {
        r = r.wrapping_sub(7);
    }
    r ^ (if c > 100 { a } else { b })
}

/// Operator coverage, loops inside both arms of a branch, and two loops in
/// sequence.
#[inline(never)]
pub fn ops_loops(a: u32, b: u32, n: u32) -> u32 {
    let mut x = a;
    if a & 1 == 0 {
        for _ in 0..n {
            x = x.wrapping_add(b).rotate_left(1);
        }
    } else {
        for _ in 0..(n >> 1) {
            x ^= b.wrapping_mul(5);
            x = x.wrapping_sub(3);
        }
    }
    let mut y = b;
    for _ in 0..(n & 7) {
        y = y.wrapping_sub(x);
        x ^= 0x9e37;
    }
    x ^ y
}

/// A loop after a branch's join: each arm computes its own words into
/// the loop's start, so at the loop's top some of the lifter's ancillas
/// hold a word on one arm's path only (the relation's `Any`).
#[inline(never)]
pub fn ops_join_loop(a: u32, b: u32, n: u32) -> u32 {
    let mut x = if a & 1 == 0 {
        let t = a.wrapping_mul(b) ^ b.rotate_left(9);
        let u = t.wrapping_mul(0x9e37_79b9).rotate_right(5);
        u.wrapping_add(t.wrapping_mul(a)) ^ (u >> 3)
    } else {
        let t = (a ^ b).wrapping_mul(0x85eb_ca6b);
        let u = t.rotate_left(13).wrapping_mul(0xc2b2_ae35);
        u ^ (t >> 16) ^ b.wrapping_mul(u)
    };
    let mut i = 0u32;
    loop {
        x = x.wrapping_add(b).rotate_left(3);
        i = i.wrapping_add(1);
        if i >= n || x < b {
            break;
        }
    }
    x ^ i
}

/// Refused: reads memory at a run-time index the lifter cannot bound
/// (`recant_lift::memory`): `i >> 27` may be 31, past the 16 words, and
/// the lifter does not read rustc's bounds check as a bound.
#[inline(never)]
pub fn refused_load(s: &chacha20::State, i: u32) -> u32 {
    s[0] ^ s[(i >> 27) as usize]
}

#[inline(never)]
fn crc32_step_set(crc: u32) -> u32 {
    crc32::step(crc, true)
}

/// Refused: calls a function that is not inlined.
#[inline(never)]
pub fn refused_call(crc: u32) -> u32 {
    crc32_step_set(crc) ^ crc32_step_set(!crc)
}

/// Refused: a float operation.
#[inline(never)]
pub fn refused_float(x: f32) -> f32 {
    x * 1.5 + 0.25
}

/// Refused until #496: gemmlowp's doubling high multiply on 64-bit words.
#[inline(never)]
pub fn refused_wide(a: i32, b: i32) -> i32 {
    quant::saturating_rounding_doubling_high_mul(a, b)
}

/// Refused: `n` CRC-32 bit steps in a loop; the shift drops a bit, so the
/// loop's update is not reversible in place.
#[inline(never)]
pub fn refused_loop(mut crc: u32, data: u32, n: u32) -> u32 {
    for i in 0..n {
        crc = crc32::step(crc, (data >> (i & 31)) & 1 == 1);
    }
    crc
}

/// Operator coverage, 32-bit signed: `sub`, `mul`, the signed compares,
/// `ashr` and shifts by a run-time amount, `smin`/`smax`.
#[inline(never)]
pub fn ops_signed(a: i32, b: i32, s: u32) -> i32 {
    let s = s & 31;
    let d = a.wrapping_sub(b).wrapping_mul(b | 1);
    let m = (a >> 7) ^ (b >> s) ^ ((a as u32) >> s) as i32 ^ (a << s);
    let lo = if a < b { a } else { d };
    let hi = if b >= 0 { m.max(lo) } else { m.min(lo) };
    hi ^ i32::from(a > b) ^ (i32::from(a <= -5) << 1) ^ (i32::from(a <= b) << 2)
}

/// Operator coverage, unsigned: the unsigned compares, `umin`/`umax`,
/// a rotation by a run-time amount.
#[inline(never)]
pub fn ops_unsigned(a: u32, b: u32, n: u32) -> u32 {
    let r = a.rotate_left(n) ^ b.rotate_right(n ^ 5);
    let x = if a > b { r.min(b) } else { r.max(a) };
    x.wrapping_add(u32::from(a <= b)) ^ (u32::from(b >= 7) << 3) ^ (u32::from(a >= n) << 4)
}

/// Operator coverage, narrow widths: `i8` and `i16` arithmetic, `sext`,
/// `zext`, `trunc`, signed `i16` compares and an `i16` rotation.
#[inline(never)]
pub fn ops_narrow(a: u8, b: i16, n: u32) -> i16 {
    let x = a.wrapping_mul(3).wrapping_add(a >> 2) as i8;
    let y = b.wrapping_sub(i16::from(x)).rotate_left(n) >> 3;
    let z = if y < b {
        y.wrapping_mul(5)
    } else {
        (y as u16 >> 1) as i16
    };
    z ^ (i16::from(a) << 4) ^ i16::from(x < 0)
}

/// Operator coverage, the non-strict compares (`uge`, `sge`, `sle`) and
/// `i1` logic.
#[inline(never)]
pub fn ops_compare(a: u32, b: u32, x: i32, y: i32) -> u32 {
    let mut r = a ^ b;
    if (a >= b) | (x <= y) {
        r = r.wrapping_mul(3);
    }
    if (x >= y) | (a < 9) {
        r = r.rotate_left(5);
    }
    if (x <= y) ^ (b >= a) {
        r ^= 0x55;
    }
    r
}

/// Operator coverage, loops: a loop that subtracts and rotates right by a
/// run-time amount in place, and goes on while a data-dependent condition
/// holds (at most `max(n, 1)` iterations); rustc's latch branches back on
/// true.
#[inline(never)]
pub fn ops_loop(mut a: u32, mut b: u32, n: u32) -> u32 {
    let mut i = 0u32;
    loop {
        a = a.wrapping_sub(b ^ 0x9e37_79b9);
        b = b.rotate_right(a) ^ a;
        i = i.wrapping_add(1);
        if a < b && i < n {
            continue;
        }
        break;
    }
    a.wrapping_add(b) ^ i
}

/// Refused: the loop reads a state word (`x >> 3`) after the step that
/// updates it, so an in-place lift would need a temporary per iteration.
#[inline(never)]
pub fn refused_stale(mut x: u32, mut y: u32, n: u32) -> u32 {
    for _ in 0..n {
        let t = x >> 3;
        x = x.wrapping_add(y);
        y ^= t;
    }
    x ^ y
}
