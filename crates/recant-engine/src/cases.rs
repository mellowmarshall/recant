//! The kernel instances of the generated report (spec/engine/MODEL.md):
//! fixed inputs, each run on the array and compared with
//! `recant-workloads`' golden function. CRC-32, ChaCha20, the FIR and the
//! FFT run on Baseline A's inputs ([`crate::cases_baseline`]); the INT8
//! GEMM tile is Baseline A's `qgemm` workload ([`GemmInput::tile`], the
//! instance the suite runs), uncomputed ([`gemm_clean`]).

use crate::cases_baseline::{
    CHACHA20_COUNTER, CHACHA20_KEY, CHACHA20_NONCE, CRC32, FIR_TAPS, LEN, SIGNAL, SUNSCREEN,
};
use crate::kernels::{KernelError, Run, chacha, crc32, fft, fir, gemm_clean};
use recant_workloads::fft::{Cq15, fft_q15};
use recant_workloads::qgemm::GemmInput;
use recant_workloads::{chacha20, crc32 as golden_crc, fir as golden_fir};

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

/// A GEMM tile on the array with its uncompute ([`gemm_clean`]) and with
/// the golden `qgemm`: (array, golden, run).
pub fn gemm_tile(input: &GemmInput) -> Result<(Vec<i8>, Vec<i8>, Run), KernelError> {
    let (a, w, out) = input.operands();
    let (c, run) = gemm_clean::run(&a, &w, &input.bias, &out)?;
    Ok((c, input.qgemm(), run))
}

/// The report's kernel keys, in report order.
pub const KEYS: [&str; 6] = ["crc32", "chacha20-qr", "chacha20", "fir", "fft", "gemm"];

/// Run one report instance by its short key (`None` if unknown).
pub fn one(key: &str) -> Result<Option<Case>, KernelError> {
    match key {
        "crc32" => {
            let (sums, run) = crc32::run(&CRC32)?;
            let golden: Vec<u32> = CRC32.iter().map(|s| golden_crc::checksum(s)).collect();
            Ok(Some(Case {
                name: "CRC-32",
                key: "crc32",
                instance: "Baseline A's 9 and 43 bytes, 2 streams".into(),
                run,
                matches_golden: sums == golden,
            }))
        }
        "chacha20-qr" => {
            let words = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
            let run = chacha::quarter_round_plan(words).execute()?;
            let (a, b, c, d) = chacha20::quarter_round(words[0], words[1], words[2], words[3]);
            Ok(Some(Case {
                name: "ChaCha20 quarter round",
                key: "chacha20-qr",
                instance: "RFC 8439 §2.1.1 vector, 1 PE".into(),
                matches_golden: run.engine.output(0) == [a, b, c, d],
                run,
            }))
        }
        "chacha20" => {
            let (key, ctr, nonce) = (&CHACHA20_KEY, CHACHA20_COUNTER, &CHACHA20_NONCE);
            let (ct, run) = chacha::encrypt(key, ctr, nonce, SUNSCREEN)?;
            Ok(Some(Case {
                name: "ChaCha20",
                key: "chacha20",
                instance: "Baseline A's 114-byte encryption, 2 blocks (RFC 8439 §2.4.2)".into(),
                matches_golden: ct == chacha20::encrypt(key, ctr, nonce, SUNSCREEN),
                run,
            }))
        }
        "fir" => {
            let (y, run) = fir::run(&FIR_TAPS, &SIGNAL)?;
            Ok(Some(Case {
                name: "Q15 FIR",
                key: "fir",
                instance: "Baseline A's 16-tap low-pass, 2 taps per PE, 64 samples".into(),
                matches_golden: y == golden_fir::filter(&FIR_TAPS, &SIGNAL),
                run,
            }))
        }
        "fft" => {
            let x = baseline_fft_input();
            let (y, run) = fft::run(&x)?;
            Ok(Some(Case {
                name: "Q15 FFT",
                key: "fft",
                instance: "64 points, Baseline A's input".into(),
                matches_golden: y == fft_q15(&x),
                run,
            }))
        }
        "gemm" => {
            let (c, golden, run) = gemm_tile(&GemmInput::tile())?;
            Ok(Some(Case {
                name: "INT8 GEMM tile",
                key: "gemm",
                instance:
                    "Baseline A's `qgemm`: 4 × 16 · (4 × 16)ᵀ, per-channel requantization, ReLU, uncomputed"
                        .into(),
                matches_golden: c == golden,
                run,
            }))
        }
        _ => Ok(None),
    }
}

/// Every instance of the report.
pub fn all() -> Result<Vec<Case>, KernelError> {
    let mut out = Vec::with_capacity(KEYS.len());
    for key in KEYS {
        if let Some(c) = one(key)? {
            out.push(c);
        }
    }
    Ok(out)
}
