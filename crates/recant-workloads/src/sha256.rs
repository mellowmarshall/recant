//! SHA-256 (FIPS 180-4).

use alloc::vec::Vec;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// One message-schedule expansion step (FIPS 180-4 §6.2.2):
/// `w[t] = w[t-16] + σ0(w[t-15]) + w[t-7] + σ1(w[t-2])`.
pub fn schedule_step(w16: u32, w15: u32, w7: u32, w2: u32) -> u32 {
    let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
    let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
    w16.wrapping_add(s0).wrapping_add(w7).wrapping_add(s1)
}

/// One SHA-256 compression round on the 8-word working state
/// `[a, b, c, d, e, f, g, h]` with pre-added `kw = K[t].wrapping_add(w[t])`.
pub fn round(state: &mut [u32; 8], kw: u32) {
    let [a, b, c, d, e, f, g, hh] = *state;
    let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
    let ch = (e & f) ^ (!e & g);
    let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(kw);
    let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
    let maj = (a & b) ^ (a & c) ^ (b & c);
    let t2 = s0.wrapping_add(maj);
    state[7] = g;
    state[6] = f;
    state[5] = e;
    state[4] = d.wrapping_add(t1);
    state[3] = c;
    state[2] = b;
    state[1] = a;
    state[0] = t1.wrapping_add(t2);
}

/// The compression function on one 64-byte block.
pub fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for t in 0..16 {
        w[t] = u32::from_be_bytes(block[4 * t..4 * t + 4].try_into().expect("4 bytes"));
    }
    for t in 16..64 {
        w[t] = schedule_step(w[t - 16], w[t - 15], w[t - 7], w[t - 2]);
    }
    let mut state = *h;
    for t in 0..64 {
        round(&mut state, K[t].wrapping_add(w[t]));
    }
    for (x, y) in h.iter_mut().zip(state) {
        *x = x.wrapping_add(y);
    }
}

/// The padded message as 64-byte blocks (FIPS 180-4 §5.1.1): a 1 bit, zeros,
/// and the message length in bits as a 64-bit big-endian number.
///
/// # Panics
/// If the message is 2^61 bytes or longer (its bit length does not fit in 64 bits).
pub fn pad(data: &[u8]) -> Vec<[u8; 64]> {
    let bit_len = (data.len() as u64)
        .checked_mul(8)
        .expect("SHA-256 message shorter than 2^61 bytes");
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    msg.as_chunks::<64>().0.to_vec()
}

/// SHA-256 digest of a byte string.
pub fn digest(data: &[u8]) -> [u8; 32] {
    let mut h = H0;
    for block in pad(data) {
        compress(&mut h, &block);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}
