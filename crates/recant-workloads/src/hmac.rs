//! HMAC-SHA-256 (RFC 2104, FIPS 198-1) on [`sha256`](crate::sha256), for a
//! key of at most one SHA-256 block (64 bytes).
//!
//! The key block `K0` is the key followed by zero bytes, 64 bytes in all.
//! The tag is `H((K0 ⊕ opad) ‖ H((K0 ⊕ ipad) ‖ m))`, with `ipad` the byte
//! 0x36 and `opad` the byte 0x5C repeated 64 times. A longer key is not
//! supported: RFC 2104 hashes it first, and this reference panics.

use crate::sha256;
use alloc::vec::Vec;

/// The SHA-256 block size in bytes, the longest supported key.
pub const BLOCK: usize = 64;

/// The inner pad byte.
pub const IPAD: u8 = 0x36;

/// The outer pad byte.
pub const OPAD: u8 = 0x5c;

/// The key block `K0` of `key`: the key, then zero bytes up to 64.
///
/// # Panics
/// If `key` is longer than [`BLOCK`] bytes.
pub fn key_block(key: &[u8]) -> [u8; BLOCK] {
    assert!(
        key.len() <= BLOCK,
        "HMAC-SHA-256 key of {} bytes: at most {BLOCK} are supported",
        key.len()
    );
    let mut k0 = [0u8; BLOCK];
    k0[..key.len()].copy_from_slice(key);
    k0
}

/// The HMAC-SHA-256 tag of `msg` under `key`.
///
/// # Panics
/// If `key` is longer than [`BLOCK`] bytes.
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let k0 = key_block(key);
    let mut inner: Vec<u8> = k0.iter().map(|b| b ^ IPAD).collect();
    inner.extend_from_slice(msg);
    let ih = sha256::digest(&inner);
    let mut outer: Vec<u8> = k0.iter().map(|b| b ^ OPAD).collect();
    outer.extend_from_slice(&ih);
    sha256::digest(&outer)
}
