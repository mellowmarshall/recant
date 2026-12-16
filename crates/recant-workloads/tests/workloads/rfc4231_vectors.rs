//! RFC 4231 HMAC-SHA-256 vectors for `recant_workloads::hmac`: test cases 1
//! to 5, the ones with a key of at most 64 bytes (cases 6 and 7 have a key
//! of 131 bytes). Every expected tag is copied from the RFC text
//! (https://www.rfc-editor.org/rfc/rfc4231.txt); case 5 gives only the first
//! 16 bytes. The key block rule and the key length limit are checked too.

use recant_workloads::hmac;

const RFC4231_TAG_1: [u8; 32] = [
    0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b, 0xf1, 0x2b,
    0x88, 0x1d, 0xc2, 0x00, 0xc9, 0x83, 0x3d, 0xa7, 0x26, 0xe9, 0x37, 0x6c, 0x2e, 0x32, 0xcf, 0xf7,
];
const RFC4231_TAG_2: [u8; 32] = [
    0x5b, 0xdc, 0xc1, 0x46, 0xbf, 0x60, 0x75, 0x4e, 0x6a, 0x04, 0x24, 0x26, 0x08, 0x95, 0x75, 0xc7,
    0x5a, 0x00, 0x3f, 0x08, 0x9d, 0x27, 0x39, 0x83, 0x9d, 0xec, 0x58, 0xb9, 0x64, 0xec, 0x38, 0x43,
];
const RFC4231_TAG_3: [u8; 32] = [
    0x77, 0x3e, 0xa9, 0x1e, 0x36, 0x80, 0x0e, 0x46, 0x85, 0x4d, 0xb8, 0xeb, 0xd0, 0x91, 0x81, 0xa7,
    0x29, 0x59, 0x09, 0x8b, 0x3e, 0xf8, 0xc1, 0x22, 0xd9, 0x63, 0x55, 0x14, 0xce, 0xd5, 0x65, 0xfe,
];
const RFC4231_TAG_4: [u8; 32] = [
    0x82, 0x55, 0x8a, 0x38, 0x9a, 0x44, 0x3c, 0x0e, 0xa4, 0xcc, 0x81, 0x98, 0x99, 0xf2, 0x08, 0x3a,
    0x85, 0xf0, 0xfa, 0xa3, 0xe5, 0x78, 0xf8, 0x07, 0x7a, 0x2e, 0x3f, 0xf4, 0x67, 0x29, 0x66, 0x5b,
];
const RFC4231_TAG_5: [u8; 16] = [
    0xa3, 0xb6, 0x16, 0x74, 0x73, 0x10, 0x0e, 0xe0, 0x6e, 0x0c, 0x79, 0x6c, 0x29, 0x55, 0x55, 0x2b,
];

/// The RFC 4231 key of test case 4: the bytes 0x01 to 0x19.
fn rfc4231_key_4() -> Vec<u8> {
    (1..=25).collect()
}

#[test]
fn hmac_rfc4231_cases_1_to_4() {
    assert_eq!(hmac::hmac_sha256(&[0x0b; 20], b"Hi There"), RFC4231_TAG_1);
    assert_eq!(
        hmac::hmac_sha256(b"Jefe", b"what do ya want for nothing?"),
        RFC4231_TAG_2
    );
    assert_eq!(hmac::hmac_sha256(&[0xaa; 20], &[0xdd; 50]), RFC4231_TAG_3);
    assert_eq!(
        hmac::hmac_sha256(&rfc4231_key_4(), &[0xcd; 50]),
        RFC4231_TAG_4
    );
}

#[test]
fn hmac_rfc4231_case_5_truncated_to_128_bits() {
    let tag = hmac::hmac_sha256(&[0x0c; 20], b"Test With Truncation");
    assert_eq!(tag[..16], RFC4231_TAG_5);
}

/// A key and the same key followed by zero bytes up to 64 have one key
/// block, so one tag; a key of exactly 64 bytes is used as it is.
#[test]
fn hmac_key_block_pads_with_zero_bytes() {
    let short: Vec<u8> = (0..20).map(|i| (i * 13 + 7) as u8).collect();
    let mut padded = short.clone();
    padded.resize(hmac::BLOCK, 0);
    assert_eq!(hmac::key_block(&short).to_vec(), padded);
    let msg = b"challenge";
    assert_eq!(
        hmac::hmac_sha256(&short, msg),
        hmac::hmac_sha256(&padded, msg)
    );
    let full: Vec<u8> = (0..64).map(|i| (i * 29 + 3) as u8).collect();
    assert_eq!(hmac::key_block(&full).to_vec(), full);
    assert_ne!(
        hmac::hmac_sha256(&full, msg),
        hmac::hmac_sha256(&full[..63], msg)
    );
    assert_eq!(
        hmac::hmac_sha256(&[], msg),
        hmac::hmac_sha256(&[0; 64], msg)
    );
}

#[test]
#[should_panic(expected = "at most 64 are supported")]
fn hmac_refuses_a_key_longer_than_one_block() {
    hmac::hmac_sha256(&[0xaa; 65], b"x");
}
