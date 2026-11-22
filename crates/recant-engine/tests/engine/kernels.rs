//! Every mapped kernel against `recant-workloads`' golden function, on
//! more inputs than the generated report: CRC-32 (standard check string,
//! empty streams, twelve pseudo-random streams), the ChaCha20 quarter
//! round (RFC 8439 §2.1.1 and pseudo-random words) and blocks (RFC 8439
//! §2.3.2 and pseudo-random keys), the Q15 FIR (low-pass and saturating
//! random taps on noise, a square wave and extremes) and INT8 GEMM tiles
//! (several K, zero points, per-tensor and per-channel multipliers, ReLU
//! and none). Pseudo-random inputs come from `cases::Lcg`.

use recant_engine::cases::{self, GemmInput, Lcg, lowpass15};
use recant_engine::kernels::{KernelError, chacha, crc32, fir};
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
fn crc32_refuses_unequal_or_too_many_streams() {
    assert!(matches!(
        crc32::plan(&[b"ab", b"a"]),
        Err(KernelError::Map(_))
    ));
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

/// Fifteen random taps scaled so Σ|h| < 2^16 (gain up to about 1.9: the
/// outputs saturate on a full-scale square wave).
fn random_taps(g: &mut Lcg, n: usize) -> Vec<i16> {
    (0..n).map(|_| g.next_i16() >> 3).collect()
}

#[test]
fn fir_matches_golden() {
    let mut g = Lcg(31337);
    let noise: Vec<i16> = (0..120).map(|_| g.next_i16()).collect();
    let square: Vec<i16> = (0..90)
        .map(|i| if (i / 10) % 2 == 0 { 32767 } else { -32768 })
        .collect();
    let extremes = vec![-32768; 30];
    let taps = [
        lowpass15(),
        random_taps(&mut g, 15),
        random_taps(&mut g, 4),
        vec![16384, -16384, 8192],
    ];
    let mut saturated = false;
    for h in &taps {
        for x in [&noise, &square, &extremes] {
            let (y, _) = fir::run(h, x).expect("runs");
            let golden = golden_fir::filter(h, x);
            saturated |= golden.iter().any(|&v| v == i16::MAX || v == i16::MIN);
            assert_eq!(y, golden, "{} taps", h.len());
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
    assert!(
        matches!(fir::plan(&[1; 5], &x), Err(KernelError::Map(_))),
        "output PE inside"
    );
    assert!(
        matches!(fir::plan(&[1; 16], &x), Err(KernelError::Map(_))),
        "too many taps"
    );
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
        let (c, golden, _) = GemmInput::random(seed, k, zw, relu).run().expect("runs");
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
        let (c, golden, _) = input.run().expect("runs");
        assert_eq!(c, golden, "multiplier {real}");
    }
}
