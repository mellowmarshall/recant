//! The kernel instances of the generated report (spec/engine/MODEL.md):
//! fixed inputs, each run on the array and compared with
//! `recant-workloads`' golden function. CRC-32, ChaCha20, the FIR and the
//! FFT run on Baseline A's inputs ([`crate::cases_baseline`]).

use crate::cases_baseline::{
    CHACHA20_COUNTER, CHACHA20_KEY, CHACHA20_NONCE, CRC32, FIR_TAPS, LEN, SIGNAL, SUNSCREEN,
};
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
    /// Its short name (`recant-engine-report --tank-trace KERNEL`).
    pub key: &'static str,
    /// The instance, in words.
    pub instance: String,
    /// The finished run.
    pub run: Run,
    /// Whether the array's result equals the golden function's.
    pub matches_golden: bool,
}

/// Baseline A's FFT input (`recant_baseline::suite::dsp::fft`): 64 points,
/// the DSP test signal ([`SIGNAL`]) as the real part and its reversal as
/// the imaginary part.
pub fn baseline_fft_input() -> Vec<Cq15> {
    (0..LEN)
        .map(|n| Cq15 {
            re: SIGNAL[n],
            im: SIGNAL[LEN - 1 - n],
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
    let (sums, run) = crc32::run(&CRC32)?;
    let golden: Vec<u32> = CRC32.iter().map(|s| golden_crc::checksum(s)).collect();
    out.push(Case {
        name: "CRC-32",
        key: "crc32",
        instance: "Baseline A's 9 and 43 bytes, 2 streams".into(),
        run,
        matches_golden: sums == golden,
    });

    let words = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let run = chacha::quarter_round_plan(words).execute()?;
    let (a, b, c, d) = chacha20::quarter_round(words[0], words[1], words[2], words[3]);
    out.push(Case {
        name: "ChaCha20 quarter round",
        key: "chacha20-qr",
        instance: "RFC 8439 §2.1.1 vector, 1 PE".into(),
        matches_golden: run.engine.output(0) == [a, b, c, d],
        run,
    });

    let (key, ctr, nonce) = (&CHACHA20_KEY, CHACHA20_COUNTER, &CHACHA20_NONCE);
    let (ct, run) = chacha::encrypt(key, ctr, nonce, SUNSCREEN)?;
    out.push(Case {
        name: "ChaCha20",
        key: "chacha20",
        instance: "Baseline A's 114-byte encryption, 2 blocks (RFC 8439 §2.4.2)".into(),
        matches_golden: ct == chacha20::encrypt(key, ctr, nonce, SUNSCREEN),
        run,
    });

    let (y, run) = fir::run(&FIR_TAPS, &SIGNAL)?;
    out.push(Case {
        name: "Q15 FIR",
        key: "fir",
        instance: "Baseline A's 16-tap low-pass, 2 taps per PE, 64 samples".into(),
        matches_golden: y == golden_fir::filter(&FIR_TAPS, &SIGNAL),
        run,
    });

    let x = baseline_fft_input();
    let (y, run) = fft::run(&x)?;
    out.push(Case {
        name: "Q15 FFT",
        key: "fft",
        instance: "64 points, Baseline A's input".into(),
        matches_golden: y == fft_q15(&x),
        run,
    });

    let input = GemmInput::random(84, 16, 0, true);
    let (c, golden, run) = input.run()?;
    out.push(Case {
        name: "INT8 GEMM tile",
        key: "gemm",
        instance: "4 × 16 · (4 × 16)ᵀ, per-channel requantization, ReLU".into(),
        matches_golden: c == golden,
        run,
    });
    Ok(out)
}
