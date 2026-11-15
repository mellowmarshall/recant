//! The lifter's second fixture (issue #156): real Rust for the subset
//! that slice added (`llvm.abs`, `llvm.bitreverse`, `udiv`, `urem`) and
//! for the loops it unrolls, with two loops it still refuses, and two
//! guarded panics (#212). The lifter's tests compile this file alone, as
//! the crate `gaps` (it is no module of the fixture crate, so the
//! fixture's functions and counts stay as they are), and call the same
//! functions natively through `#[path]`.
#![cfg_attr(target_os = "none", no_std)]
/// Operator coverage, `llvm.abs` with both flags: `checked_abs` (rustc
/// emits `is_int_min_poison` true and selects 7 at INT_MIN) and an `i8`
/// `wrapping_abs` (false).
#[inline(never)]
pub fn ops_abs(x: i32, y: i8) -> i32 {
    x.checked_abs().unwrap_or(7) ^ i32::from(y.wrapping_abs())
}

/// Operator coverage, `llvm.bitreverse` at 32, 16 and 8 bits.
#[inline(never)]
pub fn ops_rev(x: u32, y: u16, z: u8) -> u32 {
    x.reverse_bits() ^ u32::from(y.reverse_bits()) ^ (u32::from(z.reverse_bits()) << 8)
}

/// Operator coverage, `udiv` and `urem`: by constants and by run-time
/// divisors (never 0: each is or-ed with 1), at 32, 16 and 8 bits, the
/// 32-bit `udiv` and `urem` by the same run-time divisor.
#[inline(never)]
pub fn ops_divide(a: u32, b: u32, c: u16, d: u8) -> u32 {
    let q = a / 10;
    let r = a % (b | 1);
    let n = c / (u16::from(d) | 1);
    let m = d % 7;
    let d = a / (b | 1);
    q ^ r.rotate_left(3) ^ u32::from(n) ^ (u32::from(m) << 16) ^ d.rotate_left(11)
}

/// `udiv` and `urem` by run-time `i8` divisors (never 0), narrow enough
/// that the solver decides their lift certificate (the 32-bit and 16-bit
/// run-time divisions of [`ops_divide`] it does not).
#[inline(never)]
pub fn ops_divide8(a: u8, b: u8) -> u8 {
    let d = b | 1;
    (a / d) ^ (a % (d ^ 2)).rotate_left(4)
}

/// An unrolled loop of one block (not in place: `b * b` and the `e`
/// shift drop bits), bounded by the shift of `e` to zero; rustc makes the
/// branch a `select`.
#[inline(never)]
pub fn ops_pow(b: u32, e: u32) -> u32 {
    let (mut r, mut b, mut e) = (1u32, b, e);
    while e != 0 {
        if e & 1 == 1 {
            r = r.wrapping_mul(b) ^ (r >> 3);
        }
        b = b.wrapping_mul(b) | 1;
        e >>= 1;
    }
    r
}

/// An unrolled loop of more than one block (the branch stays a branch),
/// bounded by the shift of `x` to zero.
#[inline(never)]
pub fn ops_branch_loop(x: u32, k: u32) -> u32 {
    let (mut x, mut acc) = (x, k);
    while x != 0 {
        if x & 1 == 1 {
            acc = acc.rotate_left(5).wrapping_mul(0x9e37_79b1) ^ x;
            acc = acc.wrapping_add(acc >> 7).wrapping_mul(3);
        } else {
            acc ^= acc >> 3;
        }
        x >>= 1;
    }
    acc
}

/// An unrolled loop with a constant trip count (rustc unrolls it five
/// times, so eight iterations), not in place (the shifts drop bits).
#[inline(never)]
pub fn ops_const_loop(x: u32) -> u32 {
    let mut y = x;
    for i in 0..40u32 {
        y = (y >> 1) ^ (y << 3) ^ i;
    }
    y
}

/// An unrolled loop bounded by a shift by 2 (at most 16 iterations), whose
/// values are read after it outside a phi (rustc's exit block computes
/// with them).
#[inline(never)]
pub fn ops_halve(x: u32, d: u32) -> u32 {
    let (mut x, mut n) = (x, 0u32);
    while x > d {
        x >>= 2;
        n += 1;
    }
    x ^ (n << 8)
}

/// Refused: a loop of more than one block with a run-time trip count, so
/// no bound to unroll it by (and `x ^= x >> 3` is not in place).
#[inline(never)]
pub fn refused_branch_loop(mut x: u32, n: u32) -> u32 {
    for i in 0..n {
        if x & 1 == 1 {
            x = x.rotate_left(5).wrapping_mul(0x9e37_79b1) ^ i;
            x = x.wrapping_add(x >> 7).wrapping_mul(3);
        } else {
            x ^= x >> 3;
        }
    }
    x
}

/// A loop inside a loop, each shifting a word to zero by 8 bits (issue
/// #198): the outer loop is unrolled 5 times by rule 2, then each copy of
/// the inner loop 5 times by rule 2.
#[inline(never)]
pub fn nested(mut x: u32, y: u32) -> u32 {
    let mut n = 0u32;
    while x != 0 {
        let mut z = y;
        while z != 0 {
            n = n.wrapping_mul(3) ^ (z & 0xff) ^ x;
            z >>= 8;
        }
        x >>= 8;
    }
    n
}

/// Refused: a loop inside a loop whose unrolling (33 outer iterations,
/// each with 33 inner ones) is past the lifter's size limit.
#[inline(never)]
pub fn refused_nested(mut x: u32, mut y: u32) -> u32 {
    let mut n = 0u32;
    while x != 0 {
        let mut z = y;
        while z != 0 {
            n = n.wrapping_add(z ^ x);
            z >>= 1;
        }
        y = y.rotate_left(3);
        x >>= 1;
    }
    n
}

/// A wrong bound guess (a near miss of the bound rules): `m` is shifted by
/// 1 each iteration, so rule 2 states 33 iterations, but the loop runs
/// `n` times. The lifted program stops with `SAssert` for `n > 33`, and
/// the lift certificate refutes the bound.
#[inline(never)]
pub fn wrong_bound(x: u32, n: u32) -> u32 {
    let (mut s, mut m, mut i) = (0u32, 1u32, 0u32);
    while i < n {
        s ^= x & m;
        m <<= 1;
        i += 1;
    }
    s
}

/// An in-place shift loop inside an unrolled loop (#204), as `gcd`'s are
/// lifted: the outer loop is unrolled 5 times by rule 2 (`x >>= 8`), and
/// each copy of the inner loop shifts `y` right to its lowest set bit in
/// place (its top bit is set, so it stops, after at most 31 shifts).
#[inline(never)]
pub fn shift_in_loop(x: u32, k: u32) -> u32 {
    let (mut x, mut acc) = (x, k);
    while x != 0 {
        let mut y = (x ^ acc) | 0x8000_0000;
        while y & 1 == 0 {
            y >>= 1;
        }
        acc = acc.rotate_left(5) ^ y;
        x >>= 8;
    }
    acc
}

/// A guarded panic (#212): rustc guards `a / b` with a branch to `core`'s
/// `panic_const_div_by_zero` when `b` is 0. The lifter reads the branch as
/// a stated precondition (the panic path is never taken); native code
/// panics there.
#[inline(never)]
pub fn panic_divide(a: u8, b: u8) -> u8 {
    a / b
}

/// A guarded panic with no undefined behaviour past it (#212): native code
/// panics when `b > a`, and only the stated precondition excludes those
/// inputs from the lift's claims.
#[inline(never)]
pub fn panic_guard(a: u8, b: u8) -> u8 {
    if b > a {
        panic!("b > a");
    }
    a - b
}

/// A guarded panic inside an unrolled loop (#212): the loop is unrolled 5
/// times by rule 2 (`x >>= 8`), and in each copy native code panics when
/// the low byte of `acc` is all ones.
#[inline(never)]
pub fn panic_in_loop(x: u32, k: u32) -> u32 {
    let (mut x, mut acc) = (x, k);
    while x != 0 {
        if acc & 0xff == 0xff {
            panic!("acc");
        }
        acc = acc.rotate_left(3) ^ x;
        x >>= 8;
    }
    acc
}
