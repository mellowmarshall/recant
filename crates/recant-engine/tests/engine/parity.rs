//! Baseline A parity: the report's inputs in `cases_baseline` equal
//! `recant_baseline::suite`'s, so a change to the suite fails here; and
//! the array's results on them equal both the golden functions and the
//! result words Baseline A's workloads emit (CRC-32 on 9 and 43 bytes,
//! the 114-byte ChaCha20 encryption, the 16-tap FIR over the 64-sample
//! signal).

use recant_baseline::suite::{self, checksum, crypto, dsp};
use recant_engine::cases_baseline::{
    CHACHA20_COUNTER, CHACHA20_KEY, CHACHA20_NONCE, CRC32, FIR_TAPS, LEN, SIGNAL, SUNSCREEN,
};
use recant_engine::kernels::{chacha, crc32, fir};
use recant_workloads::{chacha20, crc32 as golden_crc, fir as golden_fir};

/// The result words of Baseline A's workload `name`.
fn emitted(name: &str) -> Vec<u32> {
    let index = suite::NAMES
        .iter()
        .position(|&n| n == name)
        .unwrap_or_else(|| panic!("no workload {name}"));
    let mut out = Vec::new();
    suite::run(index, |w| out.push(w));
    out
}

#[test]
fn inputs_equal_the_suite() {
    assert_eq!(CRC32, checksum::CRC32);
    assert_eq!(CRC32.map(<[u8]>::len), [9, 43]);
    assert_eq!(SUNSCREEN, crypto::SUNSCREEN);
    assert_eq!(SUNSCREEN.len(), 114);
    assert_eq!(CHACHA20_KEY, crypto::KEY_0_TO_31);
    assert_eq!(CHACHA20_NONCE, crypto::CHACHA20_NONCE);
    assert_eq!(LEN, dsp::LEN);
    assert_eq!(SIGNAL, dsp::SIGNAL);
    assert_eq!(FIR_TAPS, dsp::FIR_TAPS);
}

#[test]
fn crc32_matches_baseline_a() {
    let (sums, run) = crc32::run(&CRC32).expect("runs");
    let golden: Vec<u32> = CRC32.iter().map(|s| golden_crc::checksum(s)).collect();
    assert_eq!(sums, golden);
    assert_eq!(sums, emitted("crc32"));
    let used = run
        .engine
        .counters()
        .forward
        .busy
        .iter()
        .filter(|&&b| b > 0)
        .count();
    assert_eq!(used, 2, "one PE per stream, in one configuration");
}

#[test]
fn chacha20_matches_baseline_a() {
    let (key, nonce) = (&CHACHA20_KEY, &CHACHA20_NONCE);
    let (ct, _) = chacha::encrypt(key, CHACHA20_COUNTER, nonce, SUNSCREEN).expect("runs");
    assert_eq!(ct.len(), 114);
    assert_eq!(
        ct,
        chacha20::encrypt(key, CHACHA20_COUNTER, nonce, SUNSCREEN)
    );
    let words: Vec<u32> = ct
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect();
    assert_eq!(words, emitted("chacha20"));
}

#[test]
fn fir_matches_baseline_a() {
    let (y, run) = fir::run(&FIR_TAPS, &SIGNAL).expect("runs");
    assert_eq!(y, golden_fir::filter(&FIR_TAPS, &SIGNAL));
    let words: Vec<u32> = y
        .chunks(2)
        .map(|p| u32::from(p[0] as u16) | (u32::from(p[1] as u16) << 16))
        .collect();
    assert_eq!(words, emitted("fir"));
    assert_eq!(fir::taps_per_pe(16), 2);
    let outputs = &run.engine.state().outputs;
    let topo = recant_engine::config::Topology::DEFAULT;
    let (_, port) = topo.first_port(8).expect("PE 8 is on the edge");
    assert!(!outputs[port].is_empty(), "the output PE is PE 8");
}
