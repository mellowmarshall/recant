//! Counted kernels for the LLVM lifter. Compiled as a separate crate so
//! the same source supplies native answers and the optimized LLVM loops.

/// The bytewise AddRoundKey step of AES-128.
#[inline(never)]
pub fn add_round_key(state: &mut [u8; 16], key: &[u8; 16]) {
    let mut i = 0;
    while i < state.len() {
        state[i] ^= key[i];
        i += 1;
    }
}

/// A bounded scratch table with a run-time lookup after the loop.
#[inline(never)]
pub fn scratch_table(count: u8, seed: u32, slot: u32) -> u32 {
    let mut table = [0u32; 8];
    let mut i = 0;
    while i < (count as usize & 7) {
        table[i] = seed ^ i as u32;
        i += 1;
    }
    table[(slot & 7) as usize]
}

/// Fill a sample buffer through the standard slice iterator.
#[inline(never)]
pub fn fill_samples(dst: &mut [i16], sample: i16) {
    dst.fill(sample);
}

/// Add a bias, wrapping at the sample width.
#[inline(never)]
pub fn bias_samples(dst: &mut [i16], bias: i16) {
    let mut i = 0;
    while i < dst.len() {
        dst[i] = dst[i].wrapping_add(bias);
        i += 1;
    }
}

/// Mix two sample buffers up to the shorter live length.
#[inline(never)]
pub fn mix_samples(dst: &mut [i16], src: &[i16]) {
    let mut i = 0;
    while i < dst.len().min(src.len()) {
        dst[i] = dst[i].wrapping_add(src[i]);
        i += 1;
    }
}

/// Update alternate samples with the truncated sample number.
#[inline(never)]
pub fn alternate(dst: &mut [u16]) {
    let mut i = 0;
    while i < dst.len() {
        dst[i] ^= i as u16;
        i += 2;
    }
}

/// Write the odd entries of a lookup table.
#[inline(never)]
pub fn odd_bytes(dst: &mut [u8; 16], seed: u8) {
    let mut i = 0;
    while i < 8 {
        dst[2 * i + 1] = seed.wrapping_add(i as u8);
        i += 1;
    }
}

/// A signed, two-step recurrence with a zero-extended upper bound.
#[inline(never)]
pub fn fold_pairs(count: u8, mut v: u32) -> u32 {
    let mut i = 0i64;
    while i < (i64::from(count) & 15) {
        v = v.wrapping_mul(31) ^ i as u32;
        i += 2;
    }
    v
}

/// Stop at the signed limit. A nonpositive input leaves the seed alone.
#[inline(never)]
pub fn signed_fold(n: i8, mut v: u32) -> u32 {
    let mut i = 0i64;
    while i < i64::from(n.min(15)) {
        v = v.wrapping_mul(31) ^ i as u32;
        i += 2;
    }
    v
}

/// XOR the nonzero prefix of a word buffer.
#[inline(never)]
pub fn prefix_xor(dst: &mut [u32], mask: u32) {
    let mut i = 0;
    while i < dst.len() {
        if dst[i] == 0 {
            break;
        }
        dst[i] ^= mask;
        i += 1;
    }
}

/// Replace the bytes before the first zero byte.
#[inline(never)]
pub fn prefix_set(dst: &mut [u8], mark: u8) {
    let mut i = 0;
    while i < dst.len() {
        if dst[i] == 0 {
            break;
        }
        dst[i] = mark;
        i += 1;
    }
}
