//! Baseline A's inputs (`recant_baseline::suite`, the CMOS reference's
//! workload suite) for the kernels the report runs on them, so the
//! engine's numbers and Baseline A's are of the same work. recant-engine
//! does not depend on recant-baseline: the values are copied here, and
//! `tests/engine/parity.rs` checks that each equals the suite's.

/// The CRC-32 inputs (`suite::checksum::CRC32`): the check string and
/// the pangram.
pub const CRC32: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];

/// The ChaCha20 plaintext (`suite::crypto::SUNSCREEN`, RFC 8439 §2.4.2).
pub const SUNSCREEN: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";

/// The ChaCha20 key 00 01 … 1f (`suite::crypto::KEY_0_TO_31`).
pub const CHACHA20_KEY: [u8; 32] = {
    let mut k = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        k[i] = i as u8;
        i += 1;
    }
    k
};

/// The ChaCha20 nonce 000000000000004a00000000
/// (`suite::crypto::CHACHA20_NONCE`, RFC 8439 §2.4.2).
pub const CHACHA20_NONCE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0];

/// The initial ChaCha20 block counter of the workload.
pub const CHACHA20_COUNTER: u32 = 1;

/// Samples of the DSP signal (`suite::dsp::LEN`).
pub const LEN: usize = 64;

/// The DSP test signal (`suite::dsp::SIGNAL`): the sum of a step sequence
/// of period 23 (levels n·37 mod 23) and a triangle of period 64, in Q15.
pub const SIGNAL: [i16; LEN] = {
    let mut x = [0i16; LEN];
    let mut n = 0;
    while n < LEN {
        let saw = (n * 37 % 23) as i32 * 600 - 6600;
        let tri = if n < 32 { n as i32 } else { 64 - n as i32 } * 300 - 4800;
        x[n] = (saw + tri) as i16;
        n += 1;
    }
    x
};

/// The FIR taps (`suite::dsp::FIR_TAPS`): a symmetric 16-tap low-pass in
/// Q15.
pub const FIR_TAPS: [i16; 16] = [
    -300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300,
];
