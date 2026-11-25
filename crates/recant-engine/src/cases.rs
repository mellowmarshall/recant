//! The kernel instances of the generated report (spec/engine/MODEL.md):
//! fixed inputs, each run on the array and compared with
//! `recant-workloads`' golden function.

use crate::kernels::{KernelError, Run, chacha, crc32, fft, fir, gemm};
use recant_workloads::fft::{Cq15, fft_q15};
use recant_workloads::qgemm::{self, OutputQuant, QMatrix};
use recant_workloads::quant::{Activation, Requant};
use recant_workloads::{chacha20, crc32 as golden_crc, fir as golden_fir};

/// The Numerical Recipes LCG, s ← 1664525·s + 1013904223 (mod 2³²).
#[derive(Clone, Debug)]
pub struct Lcg(pub u32);

impl Lcg {
    /// The next state.
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    /// The top 16 bits as an `i16`.
    pub fn next_i16(&mut self) -> i16 {
        (self.next_u32() >> 16) as u16 as i16
    }

    /// The top 8 bits as an `i8`.
    pub fn next_i8(&mut self) -> i8 {
        (self.next_u32() >> 24) as u8 as i8
    }

    /// `n` bytes.
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next_u32() >> 24) as u8).collect()
    }
}

/// One kernel instance and its run.
#[derive(Clone, Debug)]
pub struct Case {
    /// Kernel name.
    pub name: &'static str,
    /// The instance, in words.
    pub instance: String,
    /// The finished run.
    pub run: Run,
    /// Whether the array's result equals the golden function's.
    pub matches_golden: bool,
}

/// A 15-tap Hamming-windowed sinc low-pass (cut-off 0.2), in Q15.
pub fn lowpass15() -> Vec<i16> {
    let n = 15;
    let mid = (n - 1) as f64 / 2.0;
    (0..n)
        .map(|k| {
            let t = k as f64 - mid;
            let sinc = if t == 0.0 {
                0.4
            } else {
                (2.0 * std::f64::consts::PI * 0.2 * t).sin() / (std::f64::consts::PI * t)
            };
            let w = 0.54 - 0.46 * (2.0 * std::f64::consts::PI * k as f64 / (n - 1) as f64).cos();
            (sinc * w * 32768.0).round() as i16
        })
        .collect()
}

/// Baseline A's FFT input (`recant_baseline::suite::dsp::fft`): 64 points,
/// the DSP test signal as the real part and its reversal as the imaginary
/// part. The signal is the sum of a step sequence of period 23 (levels
/// n·37 mod 23) and a triangle of period 64, in Q15.
pub fn baseline_fft_input() -> Vec<Cq15> {
    const LEN: usize = 64;
    let signal: Vec<i16> = (0..LEN)
        .map(|n| {
            let saw = (n * 37 % 23) as i32 * 600 - 6600;
            let tri = if n < 32 { n as i32 } else { 64 - n as i32 } * 300 - 4800;
            (saw + tri) as i16
        })
        .collect();
    (0..LEN)
        .map(|n| Cq15 {
            re: signal[n],
            im: signal[LEN - 1 - n],
        })
        .collect()
}

/// The RFC 8439 §2.3.2 key (00, 01, …, 1f) and nonce.
pub fn rfc8439_key_nonce() -> ([u8; 32], [u8; 12]) {
    let key: [u8; 32] = std::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 0x09, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    (key, nonce)
}

/// The GEMM instance: A 4 × K, W 4 × K, bias, per-channel multipliers.
pub struct GemmInput {
    /// A's elements.
    pub a: Vec<i8>,
    /// W's elements.
    pub w: Vec<i8>,
    /// Inner dimension.
    pub k: usize,
    /// A's zero point.
    pub za: i8,
    /// W's zero point.
    pub zw: i8,
    /// One bias per channel.
    pub bias: Vec<i32>,
    /// One multiplier per channel.
    pub requant: Vec<Requant>,
    /// Output zero point.
    pub zout: i8,
    /// The activation clamp.
    pub act: Activation,
}

impl GemmInput {
    /// A pseudo-random instance (seed `seed`).
    pub fn random(seed: u32, k: usize, zw: i8, relu: bool) -> GemmInput {
        let mut g = Lcg(seed);
        let a = (0..4 * k).map(|_| g.next_i8()).collect();
        let w = (0..4 * k).map(|_| g.next_i8()).collect();
        let bias = (0..4)
            .map(|_| (g.next_u32() % 4001) as i32 - 2000)
            .collect();
        let scales: Vec<f32> = (0..4)
            .map(|_| 0.002 + (g.next_u32() % 100) as f32 * 1e-4)
            .collect();
        let zout = g.next_i8() / 4;
        GemmInput {
            a,
            w,
            k,
            za: g.next_i8() / 2,
            zw,
            bias,
            requant: Requant::per_channel(0.05, &scales, 0.1),
            zout,
            act: if relu {
                Activation::relu(zout)
            } else {
                Activation::NONE
            },
        }
    }

    /// Run on the array and with the golden `qgemm`: (array, golden, run).
    pub fn run(&self) -> Result<(Vec<i8>, Vec<i8>, Run), KernelError> {
        let a = QMatrix {
            data: &self.a,
            rows: 4,
            cols: self.k,
            zero_point: self.za,
        };
        let w = QMatrix {
            data: &self.w,
            rows: 4,
            cols: self.k,
            zero_point: self.zw,
        };
        let out = OutputQuant {
            requant: &self.requant,
            zero_point: self.zout,
            act: self.act,
        };
        let (c, run) = gemm::run(&a, &w, &self.bias, &out)?;
        Ok((c, qgemm::qgemm(&a, &w, &self.bias, &out), run))
    }
}

/// Every instance of the report.
pub fn all() -> Result<Vec<Case>, KernelError> {
    let mut out = Vec::new();
    let mut g = Lcg(2026);
    let data: Vec<Vec<u8>> = (0..12).map(|_| g.bytes(64)).collect();
    let streams: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
    let (sums, run) = crc32::run(&streams)?;
    let golden: Vec<u32> = streams.iter().map(|s| golden_crc::checksum(s)).collect();
    out.push(Case {
        name: "CRC-32",
        instance: "12 streams × 64 bytes".into(),
        run,
        matches_golden: sums == golden,
    });

    let words = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let run = chacha::quarter_round_plan(words).execute()?;
    let (a, b, c, d) = chacha20::quarter_round(words[0], words[1], words[2], words[3]);
    out.push(Case {
        name: "ChaCha20 quarter round",
        instance: "RFC 8439 §2.1.1 vector, 1 PE".into(),
        matches_golden: run.engine.output(0) == [a, b, c, d],
        run,
    });

    let (key, nonce) = rfc8439_key_nonce();
    let blocks: Vec<chacha::BlockInput> = (1..=4).map(|ctr| (key, ctr, nonce)).collect();
    let run = chacha::block_plan(&blocks)?.execute()?;
    let golden: Vec<_> = blocks
        .iter()
        .map(|(k, c, n)| chacha20::block_words(k, *c, n))
        .collect();
    out.push(Case {
        name: "ChaCha20 block",
        instance: "4 blocks (RFC 8439 §2.3.2 key and nonce, counters 1–4)".into(),
        matches_golden: chacha::block_words(&run, 4) == golden,
        run,
    });

    let taps = lowpass15();
    let mut g = Lcg(31337);
    let x: Vec<i16> = (0..64).map(|_| g.next_i16()).collect();
    let (y, run) = fir::run(&taps, &x)?;
    out.push(Case {
        name: "Q15 FIR",
        instance: "15-tap low-pass, 64 samples of noise".into(),
        matches_golden: y == golden_fir::filter(&taps, &x),
        run,
    });

    let x = baseline_fft_input();
    let (y, run) = fft::run(&x)?;
    out.push(Case {
        name: "Q15 FFT",
        instance: "64 points, Baseline A's input".into(),
        matches_golden: y == fft_q15(&x),
        run,
    });

    let input = GemmInput::random(84, 16, 0, true);
    let (c, golden, run) = input.run()?;
    out.push(Case {
        name: "INT8 GEMM tile",
        instance: "4 × 16 · (4 × 16)ᵀ, per-channel requantization, ReLU".into(),
        matches_golden: c == golden,
        run,
    });
    Ok(out)
}
