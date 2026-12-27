//! Reference scalar PRNG, SECDED, and transform functions shared across CLI test targets.

pub(crate) fn xs32(mut x: u32) -> u32 {
    x ^= x << 13;
    x ^= x >> 17;
    x ^ (x << 5)
}

pub(crate) fn xs64(mut x: u64) -> u64 {
    x ^= x << 13;
    x ^= x >> 7;
    x ^ (x << 17)
}

pub(crate) fn weyl(lo: u32, hi: u32, key: u32) -> (u32, u32) {
    let lo = lo.wrapping_add(0x9E37_79B9);
    let hi = hi ^ lo.wrapping_add(key).rotate_left(7);
    (lo, hi.wrapping_add(lo ^ (lo >> 16)))
}

pub(crate) fn mix(mut a: u32, mut b: u32) -> (u32, u32) {
    a = a.wrapping_add(b);
    b = b.rotate_left(13) ^ a;
    a = a.rotate_left(16).wrapping_add(b);
    b = b.rotate_left(17) ^ a;
    (a, b)
}

/// Hamming(7,4) from the textbook rule: positions 1..=7, parity bits at the
/// powers of two cover every position with that bit set.
pub(crate) fn hamming(data: u32) -> u32 {
    let mut word = [0u32; 8];
    for (k, pos) in [3, 5, 6, 7].into_iter().enumerate() {
        word[pos] = (data >> k) & 1;
    }
    for p in [1, 2, 4] {
        word[p] = (1..8)
            .filter(|q| q & p != 0 && *q != p)
            .fold(0, |acc, q| acc ^ word[q]);
    }
    (1..8).fold(0, |acc, pos| acc | (word[pos] << (pos - 1)))
}

pub(crate) fn syndrome(code: u32) -> u32 {
    (1..8)
        .filter(|pos| (code >> (pos - 1)) & 1 == 1)
        .fold(0, |acc, pos| acc ^ pos)
}

pub(crate) fn secded(data: u32) -> u32 {
    let h = hamming(data);
    h | ((h.count_ones() & 1) << 7)
}

/// The corrected word, error position and status of a received SECDED word.
pub(crate) fn correct(code: u32) -> (u32, u32, u32) {
    let syn = syndrome(code & 127);
    match ((code & 255).count_ones() & 1, syn) {
        (0, 0) => (code, 0, 0),
        (0, _) => (code, 0, 2),
        (_, 0) => (code ^ 128, 8, 1),
        (_, s) => (code ^ (1 << (s - 1)), s, 1),
    }
}

pub(crate) fn morton(x: u32, y: u32) -> u32 {
    (0..16).fold(0, |z, i| {
        z | (((x >> i) & 1) << (2 * i)) | (((y >> i) & 1) << (2 * i + 1))
    })
}

pub(crate) fn haar(even: i32, odd: i32) -> (i32, i32) {
    let high = odd.wrapping_sub(even);
    (even.wrapping_add(high.div_euclid(2)), high)
}

pub(crate) fn shuffle(arr: &mut [u32], key: u32) {
    for i in 1..arr.len() {
        arr[i] ^= arr[i - 1].wrapping_add(key).rotate_left(7);
        arr[i - 1] = arr[i - 1].wrapping_add((arr[i] ^ key).rotate_left(13));
    }
}
