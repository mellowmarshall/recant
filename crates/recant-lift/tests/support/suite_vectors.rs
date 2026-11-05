//! The differential suite's test vectors (issues #154 and #210): each a
//! run of one or more of the suite's functions (`suite.rs`) and its
//! result. Slice 1's 54 vectors state published values; slice 2 adds 56
//! published values (OEIS terms and a TAOCP example), each run by every
//! suite function it states (82 vectors). Each is written here once; 2
//! take their result from a
//! reference implementation, the workloads' Adler-32 (its published
//! value of "Wikipedia" is checked in recant-workloads; the fox string's
//! is not published).

use recant_lift_suite::{adler32, hash};

/// A run of the suite's functions: called with a path and the argument
/// words, it gives the result.
pub type Engine<'a> = &'a mut dyn FnMut(&str, &[u32]) -> u32;

/// A test vector: a run of one or more of the suite's functions, and the
/// result its source states (a publication, or a reference
/// implementation).
pub struct Vector {
    /// The source and the input.
    pub source: &'static str,
    /// The stated result.
    pub want: u32,
    /// The run.
    pub run: Box<dyn Fn(Engine) -> u32>,
}

/// `data` through the byte step at `path`, from `init`.
fn fold_bytes(e: Engine, path: &str, init: u32, data: &[u8]) -> u32 {
    data.iter().fold(init, |h, &b| e(path, &[h, u32::from(b)]))
}

/// CRC-32C of `data` (a multiple of 4 bytes) through the word step.
fn crc32c_words(e: Engine, data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<4>();
    assert!(rest.is_empty(), "a whole number of words");
    !words.iter().fold(!0, |crc, w| {
        e(
            "suite::checksum::crc32c_word",
            &[crc, u32::from_le_bytes(*w)],
        )
    })
}

/// Jenkins's one-at-a-time hash of `data`: the byte steps, the final
/// avalanche.
fn oaat(e: Engine, data: &[u8]) -> u32 {
    let h = fold_bytes(e, "suite::hash::oaat_byte", 0, data);
    e("suite::hash::oaat_final", &[h])
}

/// OEIS A006577, the Collatz step counts of 1, 2, 3, ... (its first
/// terms).
const A006577: [u32; 27] = [
    0, 1, 7, 2, 5, 8, 16, 3, 19, 6, 14, 9, 9, 17, 17, 4, 12, 20, 20, 7, 7, 15, 15, 10, 23, 10, 111,
];

/// OEIS A000196, `floor(sqrt(n))` for n = 0, 1, 2, ... (its first
/// terms).
const A000196: [u32; 25] = [
    0, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4, 4,
];

/// OEIS A048766, `floor(cbrt(n))` for n = 0, 1, 2, ... (its first
/// terms).
const A048766: [u32; 30] = [
    0, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3,
];

/// TAOCP vol. 2, §4.5.2: the worked example of the binary GCD,
/// `gcd(40902, 24140) = 34`.
const TAOCP_GCD: (u32, u32, u32) = (40902, 24140, 34);

/// The SCSI Read (10) command PDU of RFC 3720 Appendix B.4.
const SCSI_READ_PDU: [u8; 48] = [
    0x01, 0xc0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x14, 0, 0, 0, 0, 0, 0x04, 0, 0, 0, 0,
    0x14, 0, 0, 0, 0x18, 0x28, 0, 0, 0, 0, 0, 0, 0, 0x02, 0, 0, 0, 0, 0, 0, 0,
];

/// A byte-string vector: the source and the input, the bytes, the
/// stated result.
type Bytes = (&'static str, &'static [u8], u32);

/// The CRC-32C examples of RFC 3720 Appendix B.4 (the RFC lists the CRC's
/// bytes least significant first).
const CRC32C: [Bytes; 5] = [
    (
        "RFC 3720 B.4: CRC-32C of 32 bytes of zeroes",
        &[0; 32],
        0x8a91_36aa,
    ),
    (
        "RFC 3720 B.4: CRC-32C of 32 bytes of ones",
        &[0xff; 32],
        0x62a8_ab43,
    ),
    (
        "RFC 3720 B.4: CRC-32C of 00..1f",
        &INCREMENTING,
        0x46dd_794e,
    ),
    (
        "RFC 3720 B.4: CRC-32C of 1f..00",
        &DECREMENTING,
        0x113f_db5c,
    ),
    (
        "RFC 3720 B.4: CRC-32C of a SCSI Read (10) PDU",
        &SCSI_READ_PDU,
        0xd996_3a56,
    ),
];

/// The bytes 0, 1, ..., 31.
const INCREMENTING: [u8; 32] = {
    let mut b = [0; 32];
    let mut i = 0;
    while i < 32 {
        b[i] = i as u8;
        i += 1;
    }
    b
};

/// The bytes 31, 30, ..., 0.
const DECREMENTING: [u8; 32] = {
    let mut b = [0; 32];
    let mut i = 0;
    while i < 32 {
        b[i] = 31 - i as u8;
        i += 1;
    }
    b
};

/// FNV-1a 32 (draft-eastlake-fnv-35 §8.3, `Test32`, `FNV32svalues`).
const FNV1A: [Bytes; 4] = [
    (
        "draft-eastlake-fnv-35 8.3: FNV-1a 32 of \"\"",
        b"",
        0x811c_9dc5,
    ),
    (
        "draft-eastlake-fnv-35 8.3: FNV-1a 32 of \"a\"",
        b"a",
        0xe40c_292c,
    ),
    (
        "draft-eastlake-fnv-35 8.3: FNV-1a 32 of \"foobar\"",
        b"foobar",
        0xbf9c_f968,
    ),
    (
        "draft-eastlake-fnv-35 8.3: FNV-1a 32 of \"Hello!\\x01\\xff\\xed\"",
        b"Hello!\x01\xff\xed",
        0xfd9d_3881,
    ),
];

/// Jenkins's one-at-a-time hash (Wikipedia, "Jenkins hash function").
const OAAT: [Bytes; 2] = [
    ("one-at-a-time of \"a\"", b"a", 0xca2e_9442),
    (
        "one-at-a-time of the quick brown fox",
        b"The quick brown fox jumps over the lazy dog",
        0x519e_91f5,
    ),
];

/// Fletcher-16 (Wikipedia, "Fletcher's checksum", test vectors).
const FLETCHER16: [Bytes; 3] = [
    ("Fletcher-16 of \"abcde\"", b"abcde", 0xc8f0),
    ("Fletcher-16 of \"abcdef\"", b"abcdef", 0x2057),
    ("Fletcher-16 of \"abcdefgh\"", b"abcdefgh", 0x0627),
];

/// MurmurHash3_x86_32 of the 4-byte key "test" (Wikipedia, "MurmurHash",
/// test vectors): the seed, the hash.
const MURMUR3_TEST: [(u32, u32); 2] = [(0, 0xba6b_d213), (0x9747_b28c, 0x704b_81dc)];

/// The first six outputs of pcg-c's `pcg32si` (32-bit state, RXS M XS
/// output) seeded with 42 (`test-high/expected/check-pcg32si.out`, Round
/// 1): `pcg32si_srandom_r` steps from 0, adds the seed and steps again;
/// each `pcg32si_random_r` outputs the state, then steps it.
const PCG32SI_42: [u32; 6] = [
    0x256b_5357,
    0xa5ef_ad32,
    0x170b_7830,
    0x334a_5b22,
    0x3de5_c680,
    0x9b47_b7b3,
];

/// Every test vector.
pub fn vectors() -> Vec<Vector> {
    fn v(source: &'static str, want: u32, run: impl Fn(Engine) -> u32 + 'static) -> Vector {
        Vector {
            source,
            want,
            run: Box::new(run),
        }
    }
    let mut out = Vec::new();
    for (what, data, want) in CRC32C {
        out.push(v(what, want, move |e| crc32c_words(e, data)));
        out.push(v(what, want, move |e| {
            !fold_bytes(e, "suite::checksum::crc32c_byte", !0, data)
        }));
    }
    for (seed, want) in MURMUR3_TEST {
        out.push(v("MurmurHash3_x86_32 of \"test\"", want, move |e| {
            e(
                "suite::hash::murmur3_word",
                &[u32::from_le_bytes(*b"test"), seed],
            )
        }));
    }
    for (what, data, want) in FNV1A {
        out.push(v(what, want, move |e| {
            fold_bytes(e, "suite::hash::fnv1a_byte", hash::FNV32_BASIS, data)
        }));
    }
    for (what, data, want) in OAAT {
        out.push(v(what, want, move |e| oaat(e, data)));
    }
    // against a reference implementation, not a published value: the
    // workloads' Adler-32, whose published value of "Wikipedia" is checked
    // in recant-workloads/tests/deflate_fixtures.rs; the fox's is not
    // published
    for data in [&b"Wikipedia"[..], OAAT[1].1] {
        out.push(v(
            "Adler-32 against the workloads' Adler-32 (a reference, not published)",
            adler32::checksum(data),
            move |e| fold_bytes(e, "suite::checksum::adler32_byte", 1, data),
        ));
    }
    for (k, want) in PCG32SI_42.into_iter().enumerate() {
        out.push(v(
            "pcg-c test-high check-pcg32si.out, seed 42",
            want,
            move |e| {
                let s = e("suite::hash::pcg_step", &[0]);
                let mut s = e("suite::hash::pcg_step", &[s.wrapping_add(42)]);
                for _ in 0..k {
                    s = e("suite::hash::pcg_step", &[s]);
                }
                e("suite::hash::pcg_rxs_m_xs", &[s])
            },
        ));
    }
    for (what, data, want) in FLETCHER16 {
        out.push(v(what, want, move |e| {
            fold_bytes(e, "suite::checksum::fletcher16_byte", 0, data)
        }));
    }
    for (n, want) in (0u32..).zip(A000196) {
        for p in ["suite::arith::isqrt", "suite::arith::isqrt_newton"] {
            out.push(v("OEIS A000196, the first 25 terms", want, move |e| {
                e(p, &[n])
            }));
        }
    }
    for (n, want) in (0u32..).zip(A048766) {
        out.push(v("OEIS A048766, the first 30 terms", want, move |e| {
            e("suite::arith::icbrt", &[n])
        }));
    }
    let (u, w, want) = TAOCP_GCD;
    for p in ["suite::arith::gcd", "suite::arith::gcd_euclid"] {
        out.push(v("TAOCP §4.5.2, gcd(40902, 24140)", want, move |e| {
            e(p, &[u, w])
        }));
    }
    for (n, want) in (1u32..).zip(A006577) {
        out.push(v("OEIS A006577, the first 27 terms", want, move |e| {
            e("suite::arith::collatz_steps", &[n, 1000])
        }));
    }
    out
}
