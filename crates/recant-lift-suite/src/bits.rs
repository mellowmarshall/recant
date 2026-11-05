//! Bit manipulation: counts, scans, permutations and codes on one word.
//!
//! "HD" is H. S. Warren, Jr., *Hacker's Delight*, 2nd ed., Addison-Wesley,
//! 2013; each function names its section. "BTH" is S. E. Anderson, *Bit
//! Twiddling Hacks*, Stanford University
//! (<https://graphics.stanford.edu/~seander/bithacks.html>).

/// Population count, branch-free (HD §5-1, "Counting 1-Bits", the
/// divide-and-conquer `pop`).
#[inline(never)]
pub fn pop(x: u32) -> u32 {
    let x = x - ((x >> 1) & 0x5555_5555);
    let x = (x & 0x3333_3333) + ((x >> 2) & 0x3333_3333);
    let x = (x + (x >> 4)) & 0x0f0f_0f0f;
    let x = x + (x >> 8);
    let x = x + (x >> 16);
    x & 0x3f
}

/// Parity, 1 when the word has an odd number of 1-bits (HD §5-2,
/// "Parity", the shift-and-xor fold).
#[inline(never)]
pub fn parity(x: u32) -> u32 {
    let y = x ^ (x >> 1);
    let y = y ^ (y >> 2);
    let y = y ^ (y >> 4);
    let y = y ^ (y >> 8);
    let y = y ^ (y >> 16);
    y & 1
}

/// Number of leading zeros by binary search (HD §5-3, "Counting Leading
/// 0's", the binary-search `nlz`); 32 for 0.
#[inline(never)]
pub fn nlz(x: u32) -> u32 {
    nlz_search(x)
}

/// The body of [`nlz`], shared with [`ilog2`].
fn nlz_search(mut x: u32) -> u32 {
    if x == 0 {
        return 32;
    }
    let mut n = 1;
    if (x >> 16) == 0 {
        n += 16;
        x <<= 16;
    }
    if (x >> 24) == 0 {
        n += 8;
        x <<= 8;
    }
    if (x >> 28) == 0 {
        n += 4;
        x <<= 4;
    }
    if (x >> 30) == 0 {
        n += 2;
        x <<= 2;
    }
    n - (x >> 31)
}

/// Number of trailing zeros by binary search (HD §5-4, "Counting
/// Trailing 0's", the binary-search `ntz`); 32 for 0.
#[inline(never)]
pub fn ntz(mut x: u32) -> u32 {
    if x == 0 {
        return 32;
    }
    let mut n = 1;
    if (x & 0xffff) == 0 {
        n += 16;
        x >>= 16;
    }
    if (x & 0xff) == 0 {
        n += 8;
        x >>= 8;
    }
    if (x & 0xf) == 0 {
        n += 4;
        x >>= 4;
    }
    if (x & 3) == 0 {
        n += 2;
        x >>= 2;
    }
    n - (x & 1)
}

/// The integer base-2 logarithm, `floor(log2 x)`, as `31 - nlz(x)` (HD
/// §11-4, "Integer Logarithm"); `-1` (all ones) for 0, as HD defines it.
#[inline(never)]
pub fn ilog2(x: u32) -> u32 {
    31u32.wrapping_sub(nlz_search(x))
}

/// Bit reversal by swapping ever larger fields (HD §7-1, "Reversing Bits
/// and Bytes", `rev`).
#[inline(never)]
pub fn rev(x: u32) -> u32 {
    let x = ((x & 0x5555_5555) << 1) | ((x >> 1) & 0x5555_5555);
    let x = ((x & 0x3333_3333) << 2) | ((x >> 2) & 0x3333_3333);
    let x = ((x & 0x0f0f_0f0f) << 4) | ((x >> 4) & 0x0f0f_0f0f);
    (x << 24) | ((x & 0xff00) << 8) | ((x >> 8) & 0xff00) | (x >> 24)
}

/// Binary to reflected Gray code (HD §13-1, "Gray Code").
#[inline(never)]
pub fn gray_encode(b: u32) -> u32 {
    b ^ (b >> 1)
}

/// Reflected Gray code to binary, the prefix xor in five steps (HD §13-1,
/// "Gray Code").
#[inline(never)]
pub fn gray_decode(g: u32) -> u32 {
    let b = g ^ (g >> 1);
    let b = b ^ (b >> 2);
    let b = b ^ (b >> 4);
    let b = b ^ (b >> 8);
    b ^ (b >> 16)
}

/// The bits of `x` spread to the even positions (BTH, "Interleave bits by
/// Binary Magic Numbers").
fn spread(x: u16) -> u32 {
    let x = u32::from(x);
    let x = (x | (x << 8)) & 0x00ff_00ff;
    let x = (x | (x << 4)) & 0x0f0f_0f0f;
    let x = (x | (x << 2)) & 0x3333_3333;
    (x | (x << 1)) & 0x5555_5555
}

/// The Morton (Z-order) code of two 16-bit coordinates: `x` in the even
/// bits, `y` in the odd bits (BTH, "Interleave bits by Binary Magic
/// Numbers"; HD §7-2, "Shuffling Bits", is the same outer perfect
/// shuffle).
#[inline(never)]
pub fn morton(x: u16, y: u16) -> u32 {
    spread(x) | (spread(y) << 1)
}

/// Round up to a power of 2: the least power of 2 at least `x`; 0 for 0
/// and for words above `2^31` (HD §3-2, "Rounding Up/Down to the Next
/// Power of 2", `clp2`).
#[inline(never)]
pub fn clp2(x: u32) -> u32 {
    let x = x.wrapping_sub(1);
    let x = x | (x >> 1);
    let x = x | (x >> 2);
    let x = x | (x >> 4);
    let x = x | (x >> 8);
    let x = x | (x >> 16);
    x.wrapping_add(1)
}

/// Round down to a power of 2: the greatest power of 2 at most `x`; 0 for
/// 0 (HD §3-2, "Rounding Up/Down to the Next Power of 2", `flp2`).
#[inline(never)]
pub fn flp2(x: u32) -> u32 {
    let x = x | (x >> 1);
    let x = x | (x >> 2);
    let x = x | (x >> 4);
    let x = x | (x >> 8);
    let x = x | (x >> 16);
    x - (x >> 1)
}

/// The zero-byte test: nonzero exactly when some byte of `v` is 0 (BTH,
/// "Determine if a word has a zero byte", the `haszero` form, credited
/// there to Alan Mycroft, 1987; HD §6-1, "Find First 0-Byte").
#[inline(never)]
pub fn haszero(v: u32) -> u32 {
    v.wrapping_sub(0x0101_0101) & !v & 0x8080_8080
}

/// The outer perfect shuffle: the high half's bits to the odd positions,
/// the low half's to the even ones, by four swaps of bit groups (HD §7-2,
/// "Shuffling Bits").
#[inline(never)]
pub fn shuffle(mut x: u32) -> u32 {
    let mut t = (x ^ (x >> 8)) & 0x0000_ff00;
    x = x ^ t ^ (t << 8);
    t = (x ^ (x >> 4)) & 0x00f0_00f0;
    x = x ^ t ^ (t << 4);
    t = (x ^ (x >> 2)) & 0x0c0c_0c0c;
    x = x ^ t ^ (t << 2);
    t = (x ^ (x >> 1)) & 0x2222_2222;
    x ^ t ^ (t << 1)
}

/// The outer perfect unshuffle, the inverse of [`shuffle`]: the swaps in
/// the other order (HD §7-2, "Shuffling Bits").
#[inline(never)]
pub fn unshuffle(mut x: u32) -> u32 {
    let mut t = (x ^ (x >> 1)) & 0x2222_2222;
    x = x ^ t ^ (t << 1);
    t = (x ^ (x >> 2)) & 0x0c0c_0c0c;
    x = x ^ t ^ (t << 2);
    t = (x ^ (x >> 4)) & 0x00f0_00f0;
    x = x ^ t ^ (t << 4);
    t = (x ^ (x >> 8)) & 0x0000_ff00;
    x ^ t ^ (t << 8)
}

/// Does `x` have a byte equal to `n`, as 0 or 1: the zero-byte test on
/// `x ^ (~0 / 255 * n)` (BTH, "Determine if a word has a byte equal to
/// n", `hasvalue`).
#[inline(never)]
pub fn hasvalue(x: u32, n: u8) -> u32 {
    let v = x ^ (!0 / 255 * u32::from(n));
    u32::from(v.wrapping_sub(0x0101_0101) & !v & 0x8080_8080 != 0)
}

/// Does `x` have a byte less than `n`, as 0 or 1, for `n <= 128`:
/// `(x - ~0 / 255 * n) & ~x & ~0 / 255 * 128` is nonzero (BTH,
/// "Determine if a word has a byte less than n", `hasless`).
#[inline(never)]
pub fn hasless(x: u32, n: u8) -> u32 {
    let ones = !0 / 255;
    u32::from(x.wrapping_sub(ones * u32::from(n)) & !x & (ones * 128) != 0)
}
