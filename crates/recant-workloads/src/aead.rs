//! AEAD_CHACHA20_POLY1305 (RFC 8439 §2.8): ChaCha20 encryption with a
//! Poly1305 tag over the additional data and the ciphertext.

use alloc::vec::Vec;

use crate::{chacha20, poly1305};

/// The Poly1305 input of the construction (RFC 8439 §2.8): the AAD, zero
/// padding to a multiple of 16, the ciphertext, zero padding to a multiple
/// of 16, then both lengths in bytes as 64-bit little-endian numbers.
pub fn mac_data(aad: &[u8], ciphertext: &[u8]) -> Vec<u8> {
    let pad = |n: usize| (16 - n % 16) % 16;
    let mut m = Vec::with_capacity(aad.len() + ciphertext.len() + 48);
    m.extend_from_slice(aad);
    m.resize(m.len() + pad(aad.len()), 0);
    m.extend_from_slice(ciphertext);
    m.resize(m.len() + pad(ciphertext.len()), 0);
    m.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    m.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    m
}

/// Encrypt `plaintext` and authenticate it with `aad` (RFC 8439 §2.8.1):
/// returns the ciphertext (same length as the plaintext) and the 16-byte tag.
pub fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> (Vec<u8>, [u8; 16]) {
    let otk = poly1305::key_gen(key, nonce);
    let ciphertext = chacha20::encrypt(key, 1, nonce, plaintext);
    let tag = poly1305::mac(&otk, &mac_data(aad, &ciphertext));
    (ciphertext, tag)
}

/// Check the tag over `aad` and `ciphertext`, then decrypt (RFC 8439
/// §2.8). Returns `None`, and decrypts nothing, when the tag does not match.
/// The tags are compared over all 16 bytes without an early exit.
pub fn open(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8; 16],
) -> Option<Vec<u8>> {
    let otk = poly1305::key_gen(key, nonce);
    let expected = poly1305::mac(&otk, &mac_data(aad, ciphertext));
    let diff = expected.iter().zip(tag).fold(0u8, |d, (a, b)| d | (a ^ b));
    (diff == 0).then(|| chacha20::encrypt(key, 1, nonce, ciphertext))
}
