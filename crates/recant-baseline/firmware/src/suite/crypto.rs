//! The cryptographic workloads: SHA-256, ChaCha20, Poly1305, the
//! ChaCha20-Poly1305 AEAD, AES-128 and X25519, each on the inputs of its
//! published test vector (FIPS 180-4, RFC 8439, FIPS-197, RFC 7748), which
//! `crates/recant-workloads/tests` checks against the published outputs.

use super::{Emit, emit_bytes, hex};
use core::hint::black_box;
use recant_workloads::{
    aead as ae, aes128 as aes, chacha20 as cc, poly1305 as poly, sha256 as sha,
};

/// The SHA-256 inputs: the NIST one-block and two-block examples.
pub const SHA256: [&[u8]; 2] = [
    b"abc",
    b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
];

/// The RFC 8439 §2.4.2 plaintext (also the §2.8.2 AEAD plaintext).
pub const SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

/// The key 00 01 02 … 1f of RFC 8439 §2.3.2 and §2.4.2.
pub const KEY_0_TO_31: [u8; 32] = {
    let mut k = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        k[i] = i as u8;
        i += 1;
    }
    k
};

/// The RFC 8439 §2.4.2 nonce; the initial block counter is 1.
pub const CHACHA20_NONCE: [u8; 12] = hex("000000000000004a00000000");

/// The RFC 8439 §2.5.2 Poly1305 key and message.
pub const POLY1305_KEY: [u8; 32] =
    hex("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b");
/// The RFC 8439 §2.5.2 message.
pub const POLY1305_MSG: &[u8] = b"Cryptographic Forum Research Group";

/// The RFC 8439 §2.8.2 AEAD key 80 81 … 9f.
pub const AEAD_KEY: [u8; 32] =
    hex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
/// The RFC 8439 §2.8.2 nonce: the fixed part 07000000 and the IV.
pub const AEAD_NONCE: [u8; 12] = hex("070000004041424344454647");
/// The RFC 8439 §2.8.2 additional data.
pub const AEAD_AAD: [u8; 12] = hex("50515253c0c1c2c3c4c5c6c7");

/// The FIPS-197 Appendix C.1 key and plaintext.
pub const AES128_KEY: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f");
/// The FIPS-197 Appendix C.1 plaintext.
pub const AES128_PLAINTEXT: [u8; 16] = hex("00112233445566778899aabbccddeeff");

/// The first RFC 7748 §5.2 scalar and u-coordinate.
pub const X25519_SCALAR: [u8; 32] =
    hex("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
/// The first RFC 7748 §5.2 u-coordinate.
pub const X25519_U: [u8; 32] =
    hex("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c");

/// The digest of each [`SHA256`] input.
pub fn sha256(emit: Emit) {
    for m in SHA256 {
        emit_bytes(emit, &sha::digest(black_box(m)));
    }
}

/// [`SUNSCREEN`] encrypted with [`KEY_0_TO_31`] and [`CHACHA20_NONCE`]
/// from block 1.
pub fn chacha20(emit: Emit) {
    let key = black_box(&KEY_0_TO_31);
    emit_bytes(
        emit,
        &cc::encrypt(key, 1, &CHACHA20_NONCE, black_box(SUNSCREEN)),
    );
}

/// The Poly1305 tag of [`POLY1305_MSG`].
pub fn poly1305(emit: Emit) {
    emit_bytes(
        emit,
        &poly::mac(black_box(&POLY1305_KEY), black_box(POLY1305_MSG)),
    );
}

/// [`SUNSCREEN`] sealed with the §2.8.2 key, nonce and AAD: ciphertext,
/// then tag.
pub fn aead(emit: Emit) {
    let (ct, tag) = ae::seal(
        black_box(&AEAD_KEY),
        &AEAD_NONCE,
        &AEAD_AAD,
        black_box(SUNSCREEN),
    );
    emit_bytes(emit, &ct);
    emit_bytes(emit, &tag);
}

/// [`AES128_PLAINTEXT`] encrypted with [`AES128_KEY`].
pub fn aes128(emit: Emit) {
    let ct = aes::encrypt_block(black_box(&AES128_KEY), black_box(&AES128_PLAINTEXT));
    emit_bytes(emit, &ct);
}

/// X25519 of [`X25519_SCALAR`] and [`X25519_U`].
pub fn x25519(emit: Emit) {
    let out = recant_workloads::x25519::x25519(black_box(&X25519_SCALAR), black_box(&X25519_U));
    emit_bytes(emit, &out);
}
