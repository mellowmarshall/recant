//! ChaCha20 (RFC 8439, which replaced RFC 7539 with the same algorithm and
//! test vectors): quarter round, block function and encryption.

use alloc::vec::Vec;

/// The state: 16 little-endian 32-bit words.
pub type State = [u32; 16];

/// The quarter round on four words (RFC 8439 §2.1). Bijective: its inverse
/// is proven in the Bend spike recorded on issue #56.
pub fn quarter_round(a: u32, b: u32, c: u32, d: u32) -> (u32, u32, u32, u32) {
    let a = a.wrapping_add(b);
    let d = (d ^ a).rotate_left(16);
    let c = c.wrapping_add(d);
    let b = (b ^ c).rotate_left(12);
    let a = a.wrapping_add(b);
    let d = (d ^ a).rotate_left(8);
    let c = c.wrapping_add(d);
    let b = (b ^ c).rotate_left(7);
    (a, b, c, d)
}

fn qr(s: &mut State, a: usize, b: usize, c: usize, d: usize) {
    (s[a], s[b], s[c], s[d]) = quarter_round(s[a], s[b], s[c], s[d]);
}

/// The initial state: constants, key, block counter, nonce (RFC 8439 §2.3).
pub fn initial_state(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> State {
    let mut s = [0u32; 16];
    s[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    for i in 0..8 {
        s[4 + i] = u32::from_le_bytes(key[4 * i..4 * i + 4].try_into().expect("4 bytes"));
    }
    s[12] = counter;
    for i in 0..3 {
        s[13 + i] = u32::from_le_bytes(nonce[4 * i..4 * i + 4].try_into().expect("4 bytes"));
    }
    s
}

/// The 20 rounds alone (10 column + diagonal pairs), without the final
/// addition of the initial state: for models that compare per round.
pub fn rounds(s: &mut State) {
    for _ in 0..10 {
        qr(s, 0, 4, 8, 12);
        qr(s, 1, 5, 9, 13);
        qr(s, 2, 6, 10, 14);
        qr(s, 3, 7, 11, 15);
        qr(s, 0, 5, 10, 15);
        qr(s, 1, 6, 11, 12);
        qr(s, 2, 7, 8, 13);
        qr(s, 3, 4, 9, 14);
    }
}

/// One keystream block as words: the rounds, then the initial state added
/// word by word.
pub fn block_words(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> State {
    let init = initial_state(key, counter, nonce);
    let mut s = init;
    rounds(&mut s);
    for (x, y) in s.iter_mut().zip(init) {
        *x = x.wrapping_add(y);
    }
    s
}

/// One 64-byte keystream block, serialized little-endian.
pub fn block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for (i, w) in block_words(key, counter, nonce).iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// Encrypt (or decrypt: the same operation) a message with the keystream
/// starting at block `counter` (RFC 8439 §2.4). The counter wraps modulo
/// 2^32, as in the RFC's 32-bit counter.
pub fn encrypt(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (j, chunk) in data.chunks(64).enumerate() {
        let ks = block(key, counter.wrapping_add(j as u32), nonce);
        out.extend(chunk.iter().zip(ks).map(|(d, k)| d ^ k));
    }
    out
}
