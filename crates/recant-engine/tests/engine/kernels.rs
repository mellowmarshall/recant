//! Every mapped kernel against `recant-workloads`' golden function, on
//! more inputs than the generated report: CRC-32 (standard check string,
//! empty streams, twelve pseudo-random streams, streams of unequal
//! lengths), the ChaCha20 quarter round (RFC 8439 §2.1.1 and pseudo-random
//! words), blocks (RFC 8439 §2.3.2 and pseudo-random keys) and encryption
//! (lengths with a partial last word and block), the Q15 FIR (Baseline A's
//! low-pass and saturating random taps on noise, a square wave and
//! extremes, one and two taps per PE) and INT8 GEMM tiles (several K, zero
//! points, per-tensor and per-channel multipliers, ReLU and none).
//! Pseudo-random inputs come from `qgemm::Lcg`.

use recant_engine::cases::{self, gemm_tile};
use recant_engine::cases_baseline::{CHACHA20_KEY, CHACHA20_NONCE, FIR_TAPS};
use recant_engine::kernels::{KernelError, chacha, crc32, fir};
use recant_workloads::qgemm::{GemmInput, Lcg};
use recant_workloads::quant::{Activation, Requant};
use recant_workloads::{chacha20, crc32 as golden_crc, fir as golden_fir};

#[test]
fn report_cases_match_golden() {
    for c in cases::all().expect("all cases run") {
        assert!(c.matches_golden, "{} differs from golden", c.name);
    }
}

#[test]
fn crc32_check_string_and_streams() {
    let (sums, _) = crc32::run(&[b"123456789"]).expect("runs");
    assert_eq!(sums, [golden_crc::checksum(b"123456789")]);
    let (sums, _) = crc32::run(&[b"", b""]).expect("empty streams run");
    assert_eq!(sums, [golden_crc::checksum(b""); 2]);
    let mut g = Lcg(7);
    for len in [1, 3, 17] {
        let data: Vec<Vec<u8>> = (0..12).map(|_| g.bytes(len)).collect();
        let streams: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
        let (sums, run) = crc32::run(&streams).expect("runs");
        let golden: Vec<u32> = streams.iter().map(|s| golden_crc::checksum(s)).collect();
        assert_eq!(sums, golden, "length {len}");
        // each stream's bytes come back across the boundary, in order
        let (_, _, port) = crc32::sites(recant_engine::config::Topology::DEFAULT)[0];
        let back: Vec<u8> = run.engine.output(port)[..len]
            .iter()
            .map(|&w| w as u8)
            .collect();
        assert_eq!(back, data[0]);
    }
}

#[test]
fn crc32_streams_of_unequal_lengths() {
    let mut g = Lcg(811);
    for lens in [
        &[9, 43][..],
        &[43, 9],
        &[0, 5],
        &[1, 2, 3],
        &[17, 1, 17],
        &[30, 0, 8],
    ] {
        let data: Vec<Vec<u8>> = lens.iter().map(|&n| g.bytes(n)).collect();
        let streams: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
        let (sums, run) = crc32::run(&streams).expect("runs");
        let golden: Vec<u32> = streams.iter().map(|s| golden_crc::checksum(s)).collect();
        assert_eq!(sums, golden, "lengths {lens:?}");
        let sites = crc32::sites(recant_engine::config::Topology::DEFAULT);
        for (i, d) in data.iter().enumerate() {
            let out = run.engine.output(sites[i].2);
            assert_eq!(out.len(), d.len() + 1, "lengths {lens:?} stream {i}");
            let back: Vec<u8> = out[..d.len()].iter().map(|&w| w as u8).collect();
            assert_eq!(&back, d, "bytes back, lengths {lens:?} stream {i}");
        }
    }
}

#[test]
fn crc32_refuses_no_or_too_many_streams() {
    assert!(matches!(crc32::plan(&[]), Err(KernelError::Map(_))));
    let many = vec![&b"x"[..]; 13];
    assert!(matches!(crc32::plan(&many), Err(KernelError::Map(_))));
}

#[test]
fn chacha20_quarter_round() {
    let mut g = Lcg(99);
    let mut vectors = vec![[0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567]];
    vectors.extend((0..20).map(|_| std::array::from_fn(|_| g.next_u32())));
    for w in vectors {
        let run = chacha::quarter_round_plan(w).execute().expect("runs");
        let (a, b, c, d) = chacha20::quarter_round(w[0], w[1], w[2], w[3]);
        assert_eq!(run.engine.output(0), [a, b, c, d]);
    }
}

#[test]
fn chacha20_blocks() {
    let (key, nonce) = cases::rfc8439_key_nonce();
    let mut g = Lcg(5);
    for count in 1..=4 {
        let mut blocks = vec![(key, 1, nonce)];
        while blocks.len() < count {
            let k: [u8; 32] = std::array::from_fn(|_| g.next_u32() as u8);
            let n: [u8; 12] = std::array::from_fn(|_| g.next_u32() as u8);
            blocks.push((k, g.next_u32(), n));
        }
        let run = chacha::block_plan(&blocks)
            .expect("maps")
            .execute()
            .expect("runs");
        let golden: Vec<_> = blocks
            .iter()
            .map(|(k, c, n)| chacha20::block_words(k, *c, n))
            .collect();
        assert_eq!(chacha::block_words(&run, count), golden, "{count} blocks");
    }
}

#[test]
fn chacha20_encrypt_with_partial_words_and_blocks() {
    let mut g = Lcg(114);
    let mut k: [u8; 32] = CHACHA20_KEY;
    for len in [1, 2, 3, 4, 5, 63, 64, 65, 114, 130, 191, 255, 256] {
        let data = g.bytes(len);
        let ctr = if len % 2 == 0 { 1 } else { u32::MAX - 1 };
        let (ct, run) = chacha::encrypt(&k, ctr, &CHACHA20_NONCE, &data).expect("runs");
        assert_eq!(
            ct,
            chacha20::encrypt(&k, ctr, &CHACHA20_NONCE, &data),
            "{len} bytes"
        );
        // every data word went back across the boundary
        let sent: usize = run.engine.state().outputs.iter().map(Vec::len).sum();
        assert_eq!(sent, 16 * len.div_ceil(64) + len.div_ceil(4), "{len} bytes");
        k[0] ^= len as u8;
    }
    let nonce = CHACHA20_NONCE;
    for len in [0, 257] {
        let data = vec![0; len];
        assert!(matches!(
            chacha::encrypt_plan(&k, 1, &nonce, &data),
            Err(KernelError::Map(_))
        ));
    }
}

/// Random taps scaled so Σ|h| < 2^16 for up to 15 taps (gain up to about
/// 1.9: the outputs saturate on a full-scale square wave).
fn random_taps(g: &mut Lcg, n: usize) -> Vec<i16> {
    let shift = if n <= 15 { 3 } else { 4 };
    (0..n).map(|_| g.next_i16() >> shift).collect()
}

#[test]
fn fir_matches_golden() {
    let mut g = Lcg(31337);
    let noise: Vec<i16> = (0..120).map(|_| g.next_i16()).collect();
    let square: Vec<i16> = (0..90)
        .map(|i| if (i / 10) % 2 == 0 { 32767 } else { -32768 })
        .collect();
    let extremes = vec![-32768; 30];
    let mut taps = vec![
        FIR_TAPS.to_vec(),
        random_taps(&mut g, 15),
        random_taps(&mut g, 4),
        vec![16384, -16384, 8192],
    ];
    // one tap per PE up to 15, two from 16; odd counts leave the last tap
    // PE one tap
    for k in [15, 16, 21, 29, 30] {
        taps.push(random_taps(&mut g, k));
    }
    let mut saturated = false;
    for h in &taps {
        for x in [&noise, &square, &extremes] {
            let (y, run) = fir::run(h, x).expect("runs");
            let golden = golden_fir::filter(h, x);
            saturated |= golden.iter().any(|&v| v == i16::MAX || v == i16::MIN);
            assert_eq!(y, golden, "{} taps", h.len());
            let (end, start) = (run.engine.state(), &run.initial);
            assert_eq!(end.regs, start.regs, "{} taps: registers back", h.len());
            assert_eq!(end.latches, start.latches, "{} taps: latches", h.len());
        }
    }
    assert!(saturated, "some case exercises the saturation");
}

#[test]
fn fir_refuses_what_it_cannot_map() {
    let x = [1, 2, 3];
    assert!(
        matches!(fir::plan(&[-32768; 4], &x), Err(KernelError::Map(_))),
        "Σ|h| ≥ 2^16"
    );
    // 5 taps (one per PE) and 17 taps (9 tap PEs) put the output PE at
    // an inner snake position
    for k in [5, 17] {
        assert!(
            matches!(fir::plan(&vec![1; k], &x), Err(KernelError::Map(_))),
            "{k} taps: output PE inside"
        );
    }
    for k in [0, 31] {
        assert!(
            matches!(fir::plan(&vec![1; k], &x), Err(KernelError::Map(_))),
            "{k} taps"
        );
    }
}

#[test]
fn gemm_matches_golden() {
    for (seed, k, zw, relu) in [
        (1, 1, 0, false),
        (2, 7, 0, true),
        (3, 16, 5, false),
        (4, 40, -3, true),
        (5, 3, 0, true),
    ] {
        let (c, golden, _) = gemm_tile(&GemmInput::random(seed, k, zw, relu)).expect("runs");
        assert_eq!(c, golden, "seed {seed} K {k}");
    }
}

#[test]
fn gemm_per_tensor_and_shifts() {
    let mut input = GemmInput::random(11, 9, 0, false);
    // per tensor, and a multiplier above 1 (left shift) next to strong
    // right shifts
    for real in [1.7, 0.25, 3.1e-5, 0.9] {
        input.requant = vec![Requant::from_real(real)];
        input.act = Activation::NONE;
        let (c, golden, _) = gemm_tile(&input).expect("runs");
        assert_eq!(c, golden, "multiplier {real}");
    }
}
