//! Comparison, overflow, range and difference predicates on signed and
//! unsigned words (slice 2, issue #210).
//!
//! "HD" is H. S. Warren, Jr., *Hacker's Delight*, 2nd ed., Addison-Wesley,
//! 2013; each function names its section. "BTH" is S. E. Anderson, *Bit
//! Twiddling Hacks*, Stanford University
//! (<https://graphics.stanford.edu/~seander/bithacks.html>).

/// The sign of `x`: -1, 0 or 1, branch-free, `(x >> 31) | (-x >>> 31)`
/// (HD §2-8, "Sign Function").
#[inline(never)]
pub fn sign(x: i32) -> i32 {
    (x >> 31) | ((x.wrapping_neg() as u32) >> 31) as i32
}

/// The sign of `x`: -1, 0 or 1, as `(v != 0) | (v >> 31)` with an
/// arithmetic shift (BTH, "Compute the sign of an integer").
#[inline(never)]
pub fn sign_bth(v: i32) -> i32 {
    i32::from(v != 0) | (v >> 31)
}

/// Is `v` a power of two, as `v && !(v & (v - 1))` (BTH, "Determining if
/// an integer is a power of 2").
#[inline(never)]
pub fn is_pow2(v: u32) -> u32 {
    u32::from(v != 0 && v & v.wrapping_sub(1) == 0)
}

/// The three-valued compare of two signed words, `(x > y) - (x < y)`
/// (HD §2-9, "Three-Valued Compare Function").
#[inline(never)]
pub fn cmp3(x: i32, y: i32) -> i32 {
    i32::from(x > y) - i32::from(x < y)
}

/// Signed add overflow, 1 when `x + y` does not fit, branch-free,
/// `((s ^ x) & (s ^ y)) >> 31` with `s = x + y` (HD §2-13, "Overflow
/// Detection", signed add).
#[inline(never)]
pub fn add_overflows(x: u32, y: u32) -> u32 {
    let s = x.wrapping_add(y);
    ((s ^ x) & (s ^ y)) >> 31
}

/// Signed subtract overflow, 1 when `x - y` does not fit, branch-free,
/// `((x ^ y) & (d ^ x)) >> 31` with `d = x - y` (HD §2-13, "Overflow
/// Detection", signed subtract).
#[inline(never)]
pub fn sub_overflows(x: u32, y: u32) -> u32 {
    let d = x.wrapping_sub(y);
    ((x ^ y) & (d ^ x)) >> 31
}

/// Unsigned add carry, 1 when `x + y` does not fit, branch-free,
/// `((x & y) | ((x | y) & !s)) >> 31` with `s = x + y` (HD §2-13,
/// "Overflow Detection", unsigned add).
#[inline(never)]
pub fn add_carries(x: u32, y: u32) -> u32 {
    let s = x.wrapping_add(y);
    ((x & y) | ((x | y) & !s)) >> 31
}

/// The signed `x <= y` as 0 or 1, branch-free,
/// `((x | !y) & ((x ^ y) | !(y - x))) >> 31` (HD §2-12, "Comparison
/// Predicates").
#[inline(never)]
pub fn le_signed(x: u32, y: u32) -> u32 {
    ((x | !y) & ((x ^ y) | !y.wrapping_sub(x))) >> 31
}

/// The difference or zero of signed words, `x - y` when `x >= y` and 0
/// otherwise, as an unsigned word (the true difference fits) (HD §2-19,
/// "Doz, Max, Min").
#[inline(never)]
pub fn doz(x: i32, y: i32) -> u32 {
    if x >= y {
        (x as u32).wrapping_sub(y as u32)
    } else {
        0
    }
}

/// The signed maximum by the difference or zero, `y + doz(x, y)` (HD
/// §2-19, "Doz, Max, Min").
#[inline(never)]
pub fn max_doz(x: i32, y: i32) -> i32 {
    let d = if x >= y {
        (x as u32).wrapping_sub(y as u32)
    } else {
        0
    };
    (y as u32).wrapping_add(d) as i32
}

/// The absolute difference of signed words, `|x - y|` as an unsigned word
/// (HD §2-19, "Doz, Max, Min": `doz(x, y) + doz(y, x)`).
#[inline(never)]
pub fn abs_diff(x: i32, y: i32) -> u32 {
    if x <= y {
        (y as u32).wrapping_sub(x as u32)
    } else {
        (x as u32).wrapping_sub(y as u32)
    }
}

/// Is `a <= x <= b` for signed words, with `a <= b`: by one unsigned
/// compare, `x - a <=u b - a` (HD §4-1, "Checking Bounds of Integers").
#[inline(never)]
pub fn in_bounds(x: i32, a: i32, b: i32) -> u32 {
    u32::from((x as u32).wrapping_sub(a as u32) <= (b as u32).wrapping_sub(a as u32))
}

/// Is `a <= x <= b` for signed words, by the two signed compares that
/// HD §4-1 ("Checking Bounds of Integers") starts from and replaces,
/// written `x >= a && x <= b`.
#[inline(never)]
pub fn in_bounds_direct(x: i32, a: i32, b: i32) -> u32 {
    u32::from(x >= a && x <= b)
}
