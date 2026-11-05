//! Integer and fixed-point arithmetic.
//!
//! "HD" is H. S. Warren, Jr., *Hacker's Delight*, 2nd ed., Addison-Wesley,
//! 2013. "TAOCP" is D. E. Knuth, *The Art of Computer Programming*, vol.
//! 2, *Seminumerical Algorithms*, 3rd ed., 1997. "libfixmath" is
//! `libfixmath/fix16.c` of <https://github.com/PetteriAimonen/libfixmath>
//! (Q16.16 in an `int32_t`, `fix16_overflow` = `0x80000000`), with
//! rounding and overflow detection on (the library's defaults).

/// The Q16.16 value libfixmath returns on overflow (`fix16_overflow`),
/// also its `fix16_minimum`.
pub const FIX16_OVERFLOW: i32 = i32::MIN;
/// libfixmath's `fix16_maximum`.
pub const FIX16_MAXIMUM: i32 = i32::MAX;

/// Absolute value, branch-free: `(x ^ s) - s` with `s` the sign mask (HD
/// §2-4, "Absolute Value Function"); `i32::MIN` stays `i32::MIN`.
#[inline(never)]
pub fn abs(x: i32) -> i32 {
    let s = x >> 31;
    (x ^ s).wrapping_sub(s)
}

/// The floor average of two unsigned words without overflow,
/// `(x & y) + ((x ^ y) >> 1)` (HD §2-5, "Average of Two Integers").
#[inline(never)]
pub fn avg_floor(x: u32, y: u32) -> u32 {
    (x & y) + ((x ^ y) >> 1)
}

/// The integer square root, `floor(sqrt(x))`, by the shift-and-subtract
/// "hardware algorithm" (HD §11-1, "Integer Square Root"): 16 iterations.
#[inline(never)]
pub fn isqrt(mut x: u32) -> u32 {
    let mut m = 0x4000_0000u32;
    let mut y = 0u32;
    while m != 0 {
        let b = y | m;
        y >>= 1;
        if x >= b {
            x -= b;
            y |= m;
        }
        m >>= 2;
    }
    y
}

/// The greatest common divisor by the binary algorithm (J. Stein, 1967;
/// TAOCP §4.5.2, Algorithm B); `gcd(0, v) = v`.
#[inline(never)]
pub fn gcd(mut u: u32, mut v: u32) -> u32 {
    if u == 0 {
        return v;
    }
    if v == 0 {
        return u;
    }
    let mut shift = 0;
    while (u | v) & 1 == 0 {
        u >>= 1;
        v >>= 1;
        shift += 1;
    }
    while u & 1 == 0 {
        u >>= 1;
    }
    loop {
        while v & 1 == 0 {
            v >>= 1;
        }
        if u > v {
            (u, v) = (v, u);
        }
        v -= u;
        if v == 0 {
            break;
        }
    }
    u << shift
}

/// Modular exponentiation `b^e mod m` with a 16-bit modulus, right-to-left
/// binary (TAOCP §4.6.3, Algorithm A); every product fits in 32 bits.
/// Returns 0 for `m <= 1`.
#[inline(never)]
pub fn modexp16(b: u16, mut e: u32, m: u16) -> u32 {
    if m <= 1 {
        return 0;
    }
    let m = u32::from(m);
    let mut base = u32::from(b) % m;
    let mut r = 1;
    while e > 0 {
        if e & 1 == 1 {
            r = r * base % m;
        }
        e >>= 1;
        base = base * base % m;
    }
    r
}

/// The number of Collatz steps (halve an even word, `3n + 1` an odd one)
/// from `n` to 1, at most `bound` (OEIS A006577, "Number of halving and
/// tripling steps to reach 1 in '3x+1' problem"); 0 for `n <= 1`.
#[inline(never)]
pub fn collatz_steps(mut n: u32, bound: u32) -> u32 {
    let mut s = 0;
    while n > 1 && s < bound {
        n = if n & 1 == 0 {
            n >> 1
        } else {
            n.wrapping_mul(3).wrapping_add(1)
        };
        s += 1;
    }
    s
}

/// Q16.16 multiply with rounding and overflow detection, libfixmath's
/// 32-bit form (`fix16_mul` under `FIXMATH_NO_64BIT`): four 16×16-bit
/// products and a carry.
#[inline(never)]
pub fn fix16_mul(a: i32, b: i32) -> i32 {
    let (hi_a, hi_b) = (a >> 16, b >> 16);
    let (lo_a, lo_b) = ((a as u32) & 0xffff, (b as u32) & 0xffff);
    let ac = hi_a.wrapping_mul(hi_b);
    let ad_cb = hi_a
        .wrapping_mul(lo_b as i32)
        .wrapping_add(hi_b.wrapping_mul(lo_a as i32));
    let bd = lo_a.wrapping_mul(lo_b);
    let mut hi = ac.wrapping_add(ad_cb >> 16);
    let mut lo = bd.wrapping_add((ad_cb as u32) << 16);
    if lo < bd {
        hi = hi.wrapping_add(1);
    }
    if hi >> 31 != hi >> 15 {
        return FIX16_OVERFLOW;
    }
    let lo_before = lo;
    lo = lo.wrapping_sub(0x8000);
    lo = lo.wrapping_sub((hi as u32) >> 31);
    if lo > lo_before {
        hi = hi.wrapping_sub(1);
    }
    let r = ((hi as u32) << 16) | (lo >> 16);
    (r as i32).wrapping_add(1)
}

/// Q16.16 saturating add (libfixmath's `fix16_sadd` over its overflow-
/// detecting `fix16_add`).
#[inline(never)]
pub fn fix16_sadd(a: i32, b: i32) -> i32 {
    let (ua, ub) = (a as u32, b as u32);
    let sum = ua.wrapping_add(ub);
    let r = if (ua ^ ub) & 0x8000_0000 == 0 && (ua ^ sum) & 0x8000_0000 != 0 {
        FIX16_OVERFLOW
    } else {
        sum as i32
    };
    if r == FIX16_OVERFLOW {
        if a > 0 { FIX16_MAXIMUM } else { FIX16_OVERFLOW }
    } else {
        r
    }
}

/// libfixmath's `fix_abs`: `x < 0 ? -x : x`, as an unsigned word.
fn fix_abs(x: i32) -> u32 {
    if x < 0 {
        (x as u32).wrapping_neg()
    } else {
        x as u32
    }
}

/// Q16.16 divide by binary restoring division, with rounding and overflow
/// detection (libfixmath's `fix16_div` under `FIXMATH_NO_HARD_DIVISION`);
/// `fix16_minimum` for `b == 0`.
#[inline(never)]
pub fn fix16_div(a: i32, b: i32) -> i32 {
    if b == 0 {
        return FIX16_OVERFLOW;
    }
    let mut remainder = fix_abs(a);
    let mut divider = fix_abs(b);
    let mut quotient = 0u32;
    let mut bit = 0x1_0000u32;
    while divider < remainder {
        divider <<= 1;
        bit <<= 1;
    }
    if bit == 0 {
        return FIX16_OVERFLOW;
    }
    if divider & 0x8000_0000 != 0 {
        if remainder >= divider {
            quotient |= bit;
            remainder -= divider;
        }
        divider >>= 1;
        bit >>= 1;
    }
    while bit != 0 && remainder != 0 {
        if remainder >= divider {
            quotient |= bit;
            remainder -= divider;
        }
        remainder <<= 1;
        bit >>= 1;
    }
    if remainder >= divider {
        quotient += 1;
    }
    let result = quotient as i32;
    if (a ^ b) as u32 & 0x8000_0000 != 0 {
        if result == FIX16_OVERFLOW {
            return FIX16_OVERFLOW;
        }
        return result.wrapping_neg();
    }
    result
}

/// The integer cube root, `floor(cbrt(x))`, by the shift-and-subtract
/// hardware algorithm (HD §11-2, "Integer Cube Root"): 11 iterations,
/// `s` from 30 down by 3.
#[inline(never)]
pub fn icbrt(mut x: u32) -> u32 {
    let mut y = 0u32;
    let mut s = 30i32;
    while s >= 0 {
        y = 2 * y;
        let b = (3 * y * (y + 1) + 1) << s;
        if x >= b {
            x -= b;
            y += 1;
        }
        s -= 3;
    }
    y
}

/// The integer base-10 logarithm, `floor(log10(x))`, by comparisons
/// with the powers of ten (HD §11-4, "Integer Logarithm"); `u32::MAX`
/// (HD's -1) for 0. The decimal digit count of `x > 0` is one more.
#[inline(never)]
pub fn ilog10(x: u32) -> u32 {
    (u32::from(x > 9)
        + u32::from(x > 99)
        + u32::from(x > 999)
        + u32::from(x > 9_999)
        + u32::from(x > 99_999)
        + u32::from(x > 999_999)
        + u32::from(x > 9_999_999)
        + u32::from(x > 99_999_999)
        + u32::from(x > 999_999_999))
    .wrapping_sub(u32::from(x == 0))
}

/// Unsigned division by 10 by shifts and adds, without a multiply or a
/// divide (HD §10-17, "Methods Not Using Multiply High", `divu10`).
#[inline(never)]
pub fn divu10(n: u32) -> u32 {
    let mut q = (n >> 1) + (n >> 2);
    q += q >> 4;
    q += q >> 8;
    q += q >> 16;
    q >>= 3;
    let r = n - (((q << 2) + q) << 1);
    q + u32::from(r > 9)
}

/// The integer square root by Newton's method from a power-of-two first
/// guess above the root (HD §11-1, "Integer Square Root", Figure 11-1).
#[inline(never)]
pub fn isqrt_newton(x: u32) -> u32 {
    if x <= 1 {
        return x;
    }
    let mut s = 1;
    let mut x1 = x - 1;
    if x1 > 65535 {
        s += 8;
        x1 >>= 16;
    }
    if x1 > 255 {
        s += 4;
        x1 >>= 8;
    }
    if x1 > 15 {
        s += 2;
        x1 >>= 4;
    }
    if x1 > 3 {
        s += 1;
    }
    let mut g0 = 1u32 << s;
    let mut g1 = (g0 + (x >> s)) >> 1;
    while g1 < g0 {
        g0 = g1;
        g1 = (g0 + x / g0) >> 1;
    }
    g0
}

/// The greatest common divisor by Euclid's algorithm with the remainder
/// (TAOCP §4.5.2, Algorithm A); `gcd(u, 0) = u`.
#[inline(never)]
pub fn gcd_euclid(mut u: u32, mut v: u32) -> u32 {
    while v != 0 {
        (u, v) = (v, u % v);
    }
    u
}
