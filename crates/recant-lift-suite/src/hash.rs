//! Hashes, mixers and generator steps on 32-bit words.

/// One step of Marsaglia's 32-bit xorshift generator, shifts (13, 17, 5)
/// (G. Marsaglia, "Xorshift RNGs", *Journal of Statistical Software*
/// 8(14), 2003, the `xor()` example of §3).
#[inline(never)]
pub fn xorshift32(y: u32) -> u32 {
    let y = y ^ (y << 13);
    let y = y ^ (y >> 17);
    y ^ (y << 5)
}

/// PCG's 32-bit RXS M XS output function (M. E. O'Neill, "PCG: A Family
/// of Simple Fast Space-Efficient Statistically Good Algorithms for
/// Random Number Generation", HMC-CS-2014-0905, 2014; the reference
/// `pcg_output_rxs_m_xs_32_32` of pcg-c's `pcg_variants.h`).
#[inline(never)]
pub fn pcg_rxs_m_xs(state: u32) -> u32 {
    rxs_m_xs(state)
}

/// The body of [`pcg_rxs_m_xs`], shared with [`pcg_hash`].
fn rxs_m_xs(state: u32) -> u32 {
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// One step of PCG's 32-bit LCG, `state * 747796405 + 2891336453`
/// (pcg-c's `pcg_oneseq_32_step_r`, with `PCG_DEFAULT_MULTIPLIER_32` and
/// `PCG_DEFAULT_INCREMENT_32`).
#[inline(never)]
pub fn pcg_step(state: u32) -> u32 {
    lcg(state)
}

/// The body of [`pcg_step`], shared with [`pcg_hash`].
fn lcg(state: u32) -> u32 {
    state.wrapping_mul(747_796_405).wrapping_add(2_891_336_453)
}

/// The `pcg` hash: one step of PCG's 32-bit LCG, then the RXS M XS output
/// (M. Jarzynski and M. Olano, "Hash Functions for GPU Rendering",
/// *Journal of Computer Graphics Techniques* 9(3), 2020).
#[inline(never)]
pub fn pcg_hash(v: u32) -> u32 {
    rxs_m_xs(lcg(v))
}

/// MurmurHash3's 32-bit finalizer (A. Appleby, SMHasher,
/// `src/MurmurHash3.cpp`, `fmix32`).
#[inline(never)]
pub fn fmix32(h: u32) -> u32 {
    fmix(h)
}

/// The body of [`fmix32`], shared with [`murmur3_word`].
fn fmix(h: u32) -> u32 {
    let h = h ^ (h >> 16);
    let h = h.wrapping_mul(0x85eb_ca6b);
    let h = h ^ (h >> 13);
    let h = h.wrapping_mul(0xc2b2_ae35);
    h ^ (h >> 16)
}

/// MurmurHash3 x86_32 of a 4-byte key (one block, no tail), the key read
/// little-endian (A. Appleby, SMHasher, `src/MurmurHash3.cpp`,
/// `MurmurHash3_x86_32` with `len` 4).
#[inline(never)]
pub fn murmur3_word(key: u32, seed: u32) -> u32 {
    let k = key.wrapping_mul(0xcc9e_2d51).rotate_left(15);
    let k = k.wrapping_mul(0x1b87_3593);
    let h = (seed ^ k).rotate_left(13);
    let h = h.wrapping_mul(5).wrapping_add(0xe654_6b64);
    fmix(h ^ 4)
}

/// Wellons's `lowbias32` integer hash (C. Wellons, hash-prospector,
/// <https://github.com/skeeto/hash-prospector>, README).
#[inline(never)]
pub fn lowbias32(x: u32) -> u32 {
    let x = x ^ (x >> 16);
    let x = x.wrapping_mul(0x7feb_352d);
    let x = x ^ (x >> 15);
    let x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// The inverse of [`lowbias32`] (hash-prospector's `lowbias32_r`).
#[inline(never)]
pub fn lowbias32_r(x: u32) -> u32 {
    let x = x ^ (x >> 16);
    let x = x.wrapping_mul(0x4302_1123);
    let x = x ^ (x >> 15) ^ (x >> 30);
    let x = x.wrapping_mul(0x1d69_e2a5);
    x ^ (x >> 16)
}

/// Wellons's `triple32` integer hash (hash-prospector, README).
#[inline(never)]
pub fn triple32(x: u32) -> u32 {
    let x = x ^ (x >> 17);
    let x = x.wrapping_mul(0xed5a_d4bb);
    let x = x ^ (x >> 11);
    let x = x.wrapping_mul(0xac4c_1b51);
    let x = x ^ (x >> 15);
    let x = x.wrapping_mul(0x3184_8bab);
    x ^ (x >> 14)
}

/// The inverse of [`triple32`] (hash-prospector's `triple32_r`).
#[inline(never)]
pub fn triple32_r(x: u32) -> u32 {
    let x = x ^ (x >> 14) ^ (x >> 28);
    let x = x.wrapping_mul(0x32b2_1703);
    let x = x ^ (x >> 15) ^ (x >> 30);
    let x = x.wrapping_mul(0x469e_0db1);
    let x = x ^ (x >> 11) ^ (x >> 22);
    let x = x.wrapping_mul(0x79a8_5073);
    x ^ (x >> 17)
}

/// The FNV-32 offset basis (D. Eastlake et al., "The FNV Non-
/// Cryptographic Hash Algorithm", draft-eastlake-fnv-35, 2025, §5).
pub const FNV32_BASIS: u32 = 0x811c_9dc5;

/// One byte of FNV-1a 32: xor the byte in, multiply by the FNV-32 prime
/// `2^24 + 2^8 + 0x93` (draft-eastlake-fnv-35, §2).
#[inline(never)]
pub fn fnv1a_byte(h: u32, byte: u8) -> u32 {
    (h ^ u32::from(byte)).wrapping_mul(0x0100_0193)
}

/// One byte of Jenkins's one-at-a-time hash (B. Jenkins, "Hash functions",
/// *Dr. Dobb's Journal*, September 1997; the loop body of
/// `one_at_a_time`).
#[inline(never)]
pub fn oaat_byte(h: u32, byte: u8) -> u32 {
    let h = h.wrapping_add(u32::from(byte));
    let h = h.wrapping_add(h << 10);
    h ^ (h >> 6)
}

/// The final avalanche of Jenkins's one-at-a-time hash (the same source,
/// after the loop).
#[inline(never)]
pub fn oaat_final(h: u32) -> u32 {
    let h = h.wrapping_add(h << 3);
    let h = h ^ (h >> 11);
    h.wrapping_add(h << 15)
}
