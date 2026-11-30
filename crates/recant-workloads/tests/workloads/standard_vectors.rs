//! Expected values come from the source named on each test: a published
//! standard or its companion examples document, or an independent
//! implementation used as an oracle (zlib, Python hashlib, Python
//! `cryptography`), stated where used.

use recant_workloads::{aes128, chacha20, crc32, sha256};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

/// The CRC-32 check value (CRC catalogue, "CRC-32/ISO-HDLC": "123456789"); the
/// empty string and the pangram are zlib.crc32 oracle values.
#[test]
fn crc32_check_value() {
    assert_eq!(crc32::checksum(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32::checksum(b""), 0);
    assert_eq!(
        crc32::checksum(b"The quick brown fox jumps over the lazy dog"),
        0x414F_A339
    );
}

/// The table-driven CRC-32 (#361) on the same vectors, and equal to the
/// bitwise one byte by byte over every byte and a sweep of registers.
#[test]
fn crc32_table_check_value() {
    assert_eq!(crc32::checksum_table(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32::checksum_table(b""), 0);
    assert_eq!(
        crc32::checksum_table(b"The quick brown fox jumps over the lazy dog"),
        0x414F_A339
    );
    let mut crc = 0x1234_5678u32;
    for b in 0..=255u8 {
        assert_eq!(crc32::update_byte_table(crc, b), crc32::update_byte(crc, b));
        crc = crc.rotate_left(5) ^ u32::from(b).wrapping_mul(0x9E37_79B9);
    }
}

/// RFC 8439 §2.1.1 quarter-round test vector (identical in RFC 7539).
#[test]
fn chacha20_quarter_round_rfc7539() {
    let out = chacha20::quarter_round(0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567);
    assert_eq!(out, (0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb));
}

/// RFC 8439 §2.3.2 block function test vector (identical in RFC 7539).
#[test]
fn chacha20_block_rfc7539() {
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce: [u8; 12] = hex("000000090000004a00000000")
        .try_into()
        .expect("12 bytes");
    let expected = hex(concat!(
        "10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4e",
        "d2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e"
    ));
    assert_eq!(chacha20::block(&key, 1, &nonce).to_vec(), expected);
}

/// NIST "SHA-256 Examples" (the FIPS 180-4 companion document): "abc" and the
/// 448-bit two-block message; the empty-string digest is a hashlib oracle value.
#[test]
fn sha256_fips180_4() {
    assert_eq!(
        sha256::digest(b"abc").to_vec(),
        hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    assert_eq!(
        sha256::digest(b"").to_vec(),
        hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    );
    assert_eq!(
        sha256::digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq").to_vec(),
        hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
    );
}

/// FIPS-197 §5.1.1 S-box entries, including the worked example S(53) = ED.
#[test]
fn aes_sbox_fips197() {
    assert_eq!(aes128::sbox(0x00), 0x63);
    assert_eq!(aes128::sbox(0x01), 0x7c);
    assert_eq!(aes128::sbox(0x53), 0xed);
    assert_eq!(aes128::sbox(0xff), 0x16);
    let mut seen = [false; 256];
    for x in 0..=255u8 {
        seen[aes128::sbox(x) as usize] = true;
    }
    assert!(seen.iter().all(|&s| s), "the S-box is a permutation");
}

/// FIPS-197 Appendix A.1: the last round key of the expansion of 2b7e1516...
/// The S-box table (#368) is the computed S-box, and SubBytes by table
/// lookups maps the FIPS-197 Appendix B round 1 start state to its
/// after-SubBytes state.
#[test]
fn aes_sbox_table_fips197() {
    for x in 0..=255u8 {
        assert_eq!(aes128::SBOX[x as usize], aes128::sbox(x));
    }
    let mut s = [
        0x19, 0x3d, 0xe3, 0xbe, 0xa0, 0xf4, 0xe2, 0x2b, 0x9a, 0xc6, 0x8d, 0x2a, 0xe9, 0xf8, 0x48,
        0x08,
    ];
    aes128::sub_bytes_table(&mut s);
    let want = [
        0xd4, 0x27, 0x11, 0xae, 0xe0, 0xbf, 0x98, 0xf1, 0xb8, 0xb4, 0x5d, 0xe5, 0x1e, 0x41, 0x52,
        0x30,
    ];
    assert_eq!(s, want);
}

#[test]
fn aes_key_expansion_fips197() {
    let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c")
        .try_into()
        .expect("16 bytes");
    assert_eq!(
        aes128::expand_key(&key)[10].to_vec(),
        hex("d014f9a8c9ee2589e13f0cc8b6630ca6")
    );
}

/// FIPS-197 Appendix B and Appendix C.1 encryption vectors.
#[test]
fn aes128_encrypt_fips197() {
    let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c")
        .try_into()
        .expect("16 bytes");
    let pt: [u8; 16] = hex("3243f6a8885a308d313198a2e0370734")
        .try_into()
        .expect("16 bytes");
    assert_eq!(
        aes128::encrypt_block(&key, &pt).to_vec(),
        hex("3925841d02dc09fbdc118597196a0b32")
    );
    let key: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f")
        .try_into()
        .expect("16 bytes");
    let pt: [u8; 16] = hex("00112233445566778899aabbccddeeff")
        .try_into()
        .expect("16 bytes");
    assert_eq!(
        aes128::encrypt_block(&key, &pt).to_vec(),
        hex("69c4e0d86a7b0430d8cdb78070b4c55a")
    );
}

/// Padding boundaries (55, 56, 63, 64, 119, 120 bytes): Python hashlib oracle
/// values for the message whose byte i is (7i + 3) mod 256.
#[test]
fn sha256_padding_boundaries() {
    let cases = [
        (
            55,
            "e7313d333c272e639f790978283f9eb392e843d0f29b7016828bb1daa4aac70b",
        ),
        (
            56,
            "4324d65f3c103567f5589c710bc08f8523f929a9272e3af36fc968e52abc6c27",
        ),
        (
            63,
            "81c80242132f230c3bd41b3e63bbcff16107339549214a99614ff26664625055",
        ),
        (
            64,
            "39e3d7b6b5d075d37d053ad89b24b41bef4f3c29760c84447cab3f3be1882241",
        ),
        (
            119,
            "9ce7368e4daf32341631b492e80359dc9f594b48453cd0dd5bf0b19279cc177e",
        ),
        (
            120,
            "7836b787757e95e58b3ca5aec90b1b004e8deba1e50e9675af9cabf1a13a04b5",
        ),
    ];
    for (n, expected) in cases {
        let msg: Vec<u8> = (0..n).map(|i| ((i * 7 + 3) % 256) as u8).collect();
        assert_eq!(sha256::digest(&msg).to_vec(), hex(expected), "length {n}");
        let blocks = if n % 64 < 56 { n / 64 + 1 } else { n / 64 + 2 };
        assert_eq!(
            sha256::pad(&msg).len(),
            blocks,
            "padded block count for length {n}"
        );
    }
}

/// RFC 8439 §2.4.2 encryption test vector (the "sunscreen" message).
#[test]
fn chacha20_encrypt_rfc8439() {
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce: [u8; 12] = hex("000000000000004a00000000")
        .try_into()
        .expect("12 bytes");
    let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let expected = hex(concat!(
        "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b",
        "f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8",
        "07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736",
        "5af90bbf74a35be6b40b8eedf2785e42874d"
    ));
    let ct = chacha20::encrypt(&key, 1, &nonce, pt);
    assert_eq!(ct, expected);
    assert_eq!(
        chacha20::encrypt(&key, 1, &nonce, &ct),
        pt.to_vec(),
        "encryption is its own inverse"
    );
}

/// RFC 8439 Appendix A.1 block vectors 1 to 3 (zero key, zero nonce, counters 0, 1, 2).
#[test]
fn chacha20_zero_key_blocks_rfc8439() {
    let expected = [
        "76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7da41597c5157488d7724e03fb8d84a376a43b8f41518a11cc387b669b2ee6586",
        "9f07e7be5551387a98ba977c732d080dcb0f29a048e3656912c6533e32ee7aed29b721769ce64e43d57133b074d839d531ed1f28510afb45ace10a1f4b794d6f",
        "2d09a0e663266ce1ae7ed1081968a0758e718e997bd362c6b0c34634a9a0b35d012737681f7b5d0f281e3afde458bc1e73d2d313c9cf94c05ff3716240a248f2",
    ];
    for (counter, block) in expected.iter().enumerate() {
        assert_eq!(
            chacha20::block(&[0; 32], counter as u32, &[0; 12]).to_vec(),
            hex(block),
            "counter {counter}"
        );
    }
}

/// FIPS-197 Appendix B: the state at the start of round 1 (after the first
/// AddRoundKey) and at the start of round 2 (after round 1).
#[test]
fn aes128_round_states_fips197() {
    let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c")
        .try_into()
        .expect("16 bytes");
    let keys = aes128::expand_key(&key);
    let mut s: [u8; 16] = hex("3243f6a8885a308d313198a2e0370734")
        .try_into()
        .expect("16 bytes");
    for (x, k) in s.iter_mut().zip(&keys[0]) {
        *x ^= k;
    }
    assert_eq!(s.to_vec(), hex("193de3bea0f4e22b9ac68d2ae9f84808"));
    aes128::round(&mut s, &keys[1], false);
    assert_eq!(s.to_vec(), hex("a49c7ff2689f352b6b5bea43026a5049"));
}

/// FIPS-197 Appendix C.1 inverse cipher, and decrypt(encrypt(x)) = x.
#[test]
fn aes128_decrypt_fips197() {
    let key: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f")
        .try_into()
        .expect("16 bytes");
    let ct: [u8; 16] = hex("69c4e0d86a7b0430d8cdb78070b4c55a")
        .try_into()
        .expect("16 bytes");
    assert_eq!(
        aes128::decrypt_block(&key, &ct).to_vec(),
        hex("00112233445566778899aabbccddeeff")
    );
    let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c")
        .try_into()
        .expect("16 bytes");
    let ct: [u8; 16] = hex("3925841d02dc09fbdc118597196a0b32")
        .try_into()
        .expect("16 bytes");
    assert_eq!(
        aes128::decrypt_block(&key, &ct).to_vec(),
        hex("3243f6a8885a308d313198a2e0370734")
    );
    let pt: [u8; 16] = core::array::from_fn(|i| (i * 17 + 5) as u8);
    assert_eq!(
        aes128::decrypt_block(&key, &aes128::encrypt_block(&key, &pt)),
        pt
    );
}

/// The inverse S-box (FIPS-197 §5.3.2, Figure 14) from its definition:
/// table entries, and both compositions with the S-box the identity on
/// all 256 bytes.
#[test]
fn aes_inv_sbox_fips197() {
    for (a, want) in [
        (0x63, 0x00),
        (0x00, 0x52),
        (0x01, 0x09),
        (0x16, 0xff),
        (0xca, 0x10),
        (0x7c, 0x01),
        (0xed, 0x53),
        (0xff, 0x7d),
    ] {
        assert_eq!(aes128::inv_sbox(a), want, "{a:#04x}");
    }
    for x in 0..=255u8 {
        assert_eq!(aes128::inv_sbox(aes128::sbox(x)), x, "{x:#04x}");
        assert_eq!(aes128::sbox(aes128::inv_sbox(x)), x, "{x:#04x}");
    }
}
