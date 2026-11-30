//! Poly1305 (RFC 8439 §2.5): the one-time authenticator, and its key
//! generation from ChaCha20 (RFC 8439 §2.6).
//!
//! The accumulator and r are 130-bit numbers held as five 26-bit limbs,
//! least significant first, so every limb product fits a `u64`. Products are
//! reduced modulo p = 2^130 − 5 with 2^130 ≡ 5: a term that lands at limb
//! position 5 or more comes back at position − 5 times 5. The accumulator is
//! only partly reduced between blocks; [`mac`] reduces it fully at the end
//! (the edge cases of RFC 8439 Appendix A.3 vectors #5 to #11).

use crate::chacha20;

const MASK26: u64 = (1 << 26) - 1;

/// Split a number below 2^130 (low 128 bits `v`, bits 128 and 129 in `top`)
/// into five 26-bit limbs.
#[inline(never)]
pub fn limbs(v: u128, top: u64) -> [u64; 5] {
    let l = |shift: u32| ((v >> shift) as u64) & MASK26;
    [l(0), l(26), l(52), l(78), ((v >> 104) as u64) | (top << 24)]
}

/// One carry pass up the limbs; the carry out of limb 4 stands for a
/// multiple of 2^130 and comes back into limb 0 times 5, which then carries
/// once more into limb 1. Afterwards limbs 0, 2, 3, 4 are below 2^26 and
/// limb 1 is at most a little over.
#[inline(never)]
pub fn carry(h: &mut [u64; 5]) {
    let [mut h0, mut h1, mut h2, mut h3, mut h4] = *h;
    h1 += h0 >> 26;
    h0 &= MASK26;
    h2 += h1 >> 26;
    h1 &= MASK26;
    h3 += h2 >> 26;
    h2 &= MASK26;
    h4 += h3 >> 26;
    h3 &= MASK26;
    let c = h4 >> 26;
    h4 &= MASK26;
    h0 += 5 * c;
    h1 += h0 >> 26;
    h0 &= MASK26;
    h[0] = h0;
    h[1] = h1;
    h[2] = h2;
    h[3] = h3;
    h[4] = h4;
}

/// `h · r mod p`, partly reduced (limbs at most a little over 26 bits).
#[inline(never)]
pub fn mul_mod(h: &[u64; 5], r: &[u64; 5]) -> [u64; 5] {
    let mut t = [0u64; 5];
    for i in 0..5 {
        for j in 0..5 {
            let p = h[i] * r[j];
            if i + j < 5 {
                t[i + j] += p;
            } else {
                t[i + j - 5] += 5 * p;
            }
        }
    }
    carry(&mut t);
    t
}

/// The clamp of r (RFC 8439 §2.5): clear the top four bits of bytes 3, 7,
/// 11 and 15 and the bottom two bits of bytes 4, 8 and 12.
pub fn clamp_r(r: &[u8; 16]) -> u128 {
    u128::from_le_bytes(*r) & 0x0fff_fffc_0fff_fffc_0fff_fffc_0fff_ffff
}

/// The Poly1305 tag of `msg` under the one-time key `key` = r ‖ s
/// (RFC 8439 §2.5.1).
pub fn mac(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let r = limbs(clamp_r(key[..16].try_into().expect("16 bytes")), 0);
    let s = u128::from_le_bytes(key[16..].try_into().expect("16 bytes"));

    let mut h = [0u64; 5];
    let mut off = 0;
    while off < msg.len() {
        // The block as a little-endian number with one more byte 0x01 just
        // past its end: 2^(8·len) is added, at bit 128 for a full block.
        let len = if msg.len() - off < 16 {
            msg.len() - off
        } else {
            16
        };
        let mut b = [0u8; 17];
        let mut j = 0;
        while j < len {
            b[j] = msg[off + j];
            j += 1;
        }
        b[len] = 1;
        let n = limbs(
            u128::from_le_bytes(b[..16].try_into().expect("16 bytes")),
            u64::from(b[16]),
        );
        for i in 0..5 {
            h[i] += n[i];
        }
        h = mul_mod(&h, &r);
        off += 16;
    }

    // Full reduction. Three carry passes leave every limb below 2^26 and
    // h < 2^130; then h ≥ p exactly when h + 5 reaches 2^130.
    carry(&mut h);
    carry(&mut h);
    carry(&mut h);
    let mut g = h;
    g[0] += 5;
    for i in 0..4 {
        g[i + 1] += g[i] >> 26;
        g[i] &= MASK26;
    }
    // Take g − 2^130 when bit 130 of g is set, else h, choosing by mask.
    let take_g = 0u64.wrapping_sub(g[4] >> 26);
    g[4] &= MASK26;
    for i in 0..5 {
        h[i] = (g[i] & take_g) | (h[i] & !take_g);
    }

    // The tag is (h + s) mod 2^128, serialized little-endian.
    let h128 = (0..5).fold(0u128, |acc, i| acc | (u128::from(h[i]) << (26 * i)));
    h128.wrapping_add(s).to_le_bytes()
}

/// The one-time Poly1305 key for a ChaCha20 key and nonce: the first 32
/// bytes of the keystream block with counter 0 (RFC 8439 §2.6).
pub fn key_gen(key: &[u8; 32], nonce: &[u8; 12]) -> [u8; 32] {
    chacha20::block(key, 0, nonce)[..32]
        .try_into()
        .expect("32 bytes")
}
