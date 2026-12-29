//! Coherent balanced MZI optical receiver noise model and Monte Carlo / analytical SNR evaluation.

mod lanes;

use lanes::{dot_f64_slice, dot_int_slice};
use serde::{Deserialize, Serialize};

use crate::PackingError;
use crate::fixed::multiply_f64;
use crate::linear::Tile;
pub use crate::prng::PyRandom;

/// Safe upper bound on Monte Carlo trial count to prevent allocation panics.
pub const MAX_TRIALS: usize = 1_000_000;

/// Validate that `trials` is in `1..=MAX_TRIALS`.
pub fn validate_trials(trials: usize) -> Result<(), String> {
    if trials < 1 {
        return Err("trials must be positive".to_string());
    }
    if trials > MAX_TRIALS {
        return Err(format!(
            "trials {trials} exceeds maximum supported value {MAX_TRIALS}"
        ));
    }
    Ok(())
}

/// Decibels per effective bit of resolution (`20 * log10(2)`).
pub fn db_per_bit() -> f64 {
    20.0 * 2.0f64.log10()
}

/// Minimal complex scalar for optical field arithmetic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Complex64 {
    /// Real (in-phase) component.
    pub re: f64,
    /// Imaginary (quadrature) component.
    pub im: f64,
}

impl Complex64 {
    /// Construct a complex scalar `re + i * im`.
    #[must_use]
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    /// Complex conjugate `re - i * im`.
    #[must_use]
    pub const fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    /// Squared modulus `|z|^2 = re^2 + im^2`.
    #[must_use]
    pub fn norm_sq(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    /// Real part of `self * other.conj()`.
    #[must_use]
    pub fn dot_conj_real(self, other: Self) -> f64 {
        self.re * other.re + self.im * other.im
    }
}

/// Coherent balanced optical receiver parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receiver {
    /// MZI extinction ratio in decibels.
    pub extinction_db: f64,
    /// Full-scale optical power per arm in watts.
    pub watts_per_arm: f64,
    /// Receiver electrical noise bandwidth in hertz.
    pub bandwidth_hz: f64,
    /// Photodiode responsivity in A/W.
    pub responsivity_a_w: f64,
    /// Photodiode dark current in amperes.
    pub dark_a: f64,
    /// Transimpedance amplifier input-referred current noise density in A/sqrt(Hz).
    pub tia_a_per_sqrt_hz: f64,
    /// Elementary charge in coulombs.
    pub charge_c: f64,
}

impl Default for Receiver {
    fn default() -> Self {
        Self {
            extinction_db: 30.0,
            watts_per_arm: 1e-3,
            bandwidth_hz: 11.2e9,
            responsivity_a_w: 0.8,
            dark_a: 1e-8,
            tia_a_per_sqrt_hz: 15e-12,
            charge_c: 1.602_176_634e-19,
        }
    }
}

impl Receiver {
    /// Normalized shot + thermal detection variance at total dimensionless arm power `power`.
    #[must_use]
    pub fn variance(&self, power: f64) -> f64 {
        let current = self.watts_per_arm * self.responsivity_a_w;
        let shot = 2.0 * self.charge_c * (current * power + 2.0 * self.dark_a);
        let thermal = 2.0 * self.tia_a_per_sqrt_hz * self.tia_a_per_sqrt_hz;
        self.bandwidth_hz * (shot + thermal) / ((2.0 * current) * (2.0 * current))
    }

    /// Coherent quadrature field leakage coefficient `10^(-extinction_db / 20)`.
    #[must_use]
    pub fn leakage(&self) -> f64 {
        10.0f64.powf(-self.extinction_db / 20.0)
    }
}

/// Modulated optical field amplitude for normalized signed input `value` in `[-1, 1]`
/// with phase/gain error and quadrature leakage. Fails closed outside `[-1, 1]` or on non-finite input.
pub fn field(value: f64, phase: f64, gain: f64, leakage: f64) -> Result<Complex64, String> {
    if !value.is_finite() || value.abs() > 1.0 {
        return Err(format!("optical field input {value} outside [-1, 1]"));
    }
    if !phase.is_finite() || !gain.is_finite() || !leakage.is_finite() {
        return Err("non-finite optical field parameter".to_string());
    }
    if leakage < 0.0 {
        return Err("negative optical leakage".to_string());
    }
    let sin_theta = (1.0 - value * value).max(0.0).sqrt();
    let (sin_p, cos_p) = phase.sin_cos();
    let cos_angle = value * cos_p - sin_theta * sin_p;
    let sin_angle = sin_theta * cos_p + value * sin_p;
    let scale = 1.0 + gain;
    Ok(Complex64::new(
        cos_angle * scale,
        leakage * sin_angle * scale,
    ))
}

/// Balanced coherent detection of fields `x` and `y` with additive shot+thermal Gaussian noise `normal`.
#[must_use]
pub fn detect(x: Complex64, y: Complex64, receiver: &Receiver, normal: f64) -> f64 {
    let signal = x.dot_conj_real(y);
    let variance = receiver.variance(x.norm_sq() + y.norm_sq());
    signal + normal * variance.sqrt()
}

/// Sampled unquantized matrix pair `(A, B)` and exact product `A * B`.
pub type SampleTriple = (Vec<f64>, Vec<f64>, Vec<f64>);

/// Generate `trials` uniform `[-1, 1)` matrix pairs `(A, B)` and exact `f64` products `A * B`.
pub fn samples(n: usize, trials: usize, seed: u64) -> Result<Vec<SampleTriple>, String> {
    validate_trials(trials)?;
    let size = n.checked_mul(n).ok_or("matrix dimension overflow")?;
    let mut out = Vec::new();
    out.try_reserve_exact(trials)
        .map_err(|_| format!("cannot allocate {trials} trials"))?;
    let mut rng = PyRandom::new(seed);
    for _ in 0..trials {
        let a: Vec<f64> = (0..size).map(|_| rng.random() * 2.0 - 1.0).collect();
        let b: Vec<f64> = (0..size).map(|_| rng.random() * 2.0 - 1.0).collect();
        let c = multiply_f64(&a, &b, n);
        out.push((a, b, c));
    }
    Ok(out)
}

#[doc = "Scale by 2^(bits−1), round ties to even and clamp to the signed range as in Python."]
#[doc = "Finite values outside [-1, 1) saturate. Reject non-finite inputs or scaled values and widths outside 1..=127."]
pub fn quantize(row: &[f64], bits: usize) -> Result<Vec<i128>, String> {
    if bits == 0 || bits > 127 {
        return Err(format!("invalid quantization width {bits}"));
    }
    let half = 1i128 << (bits - 1);
    let half_f = half as f64;
    let mut out = Vec::with_capacity(row.len());
    for &x in row {
        if !x.is_finite() {
            return Err(format!("non-finite input to quantize: {x}"));
        }
        let scaled = x * half_f;
        if !scaled.is_finite() {
            return Err(format!("quantize scaling overflow for input {x}"));
        }
        let q = if scaled <= -half_f {
            -half
        } else if scaled >= half_f {
            half - 1
        } else {
            (scaled.round_ties_even() as i128).clamp(-half, half - 1)
        };
        out.push(q);
    }
    Ok(out)
}

/// Signal-to-noise ratio in dB (`10 * log10(signal / error)`).
#[must_use]
pub fn snr(signal: f64, error: f64) -> f64 {
    10.0 * (signal / error).log10()
}

/// Raw Monte Carlo simulation output `(aggregate_snr_db, per_trial_snr_db)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulationRun {
    /// Aggregate SNR over summed Frobenius signal and error powers.
    pub snr_db: f64,
    /// Per-trial SNR values in dB.
    pub trial_snr: Vec<f64>,
}

/// Simulate optical MZI coherent detection for `tile` across quantized `cases` and unquantized `targets`.
pub fn simulate(
    tile: &Tile,
    cases: &[(Vec<i128>, Vec<i128>)],
    targets: &[Vec<f64>],
    bits: usize,
    sigma: f64,
    seed: u128,
    receiver: &Receiver,
) -> Result<SimulationRun, PackingError> {
    if bits == 0 || bits > 127 {
        return Err(format!("invalid quantization width {bits}").into());
    }
    if cases.len() != targets.len() {
        return Err(PackingError::Invalid(
            "simulate cases and targets length mismatch".into(),
        ));
    }
    validate_trials(cases.len())?;
    tile.validate()?;
    let leakage = receiver.leakage();
    let positive = [
        receiver.watts_per_arm,
        receiver.bandwidth_hz,
        receiver.responsivity_a_w,
        receiver.charge_c,
    ];
    let nonnegative = [
        sigma,
        leakage,
        receiver.extinction_db,
        receiver.dark_a,
        receiver.tia_a_per_sqrt_hz,
    ];
    if !positive.into_iter().chain(nonnegative).all(f64::is_finite) {
        return Err(PackingError::NonFinite("receiver or noise parameter"));
    }
    if positive.iter().any(|&x| x <= 0.) || nonnegative.iter().any(|&x| x < 0.) {
        return Err(PackingError::Invalid(
            "nonphysical receiver or noise parameter".into(),
        ));
    }
    let lanes = lanes::encode(tile)?;
    let w: Vec<Vec<(usize, f64)>> = tile
        .w
        .checked_rows()?
        .into_iter()
        .map(|row| row.into_iter().map(|(i, c)| (i, c as f64)).collect())
        .collect();
    let divisor = tile
        .u
        .denominator
        .checked_mul(tile.v.denominator)
        .and_then(|d| d.checked_mul(tile.w.denominator))
        .ok_or(PackingError::DenominatorOverflow)? as f64;
    let half = (1u128 << (bits - 1)) as f64;
    let mut rng = PyRandom::from_u128(seed);
    let mut signal = 0.0f64;
    let mut error = 0.0f64;
    let mut trial_snr = Vec::with_capacity(cases.len());
    let mut products = Vec::with_capacity(lanes.len());

    for ((a, b), truth) in cases.iter().zip(targets) {
        if a.len() != tile.u.inputs || b.len() != tile.v.inputs || truth.len() != w.len() {
            return Err(PackingError::Invalid(
                "optical matrix shape mismatch".into(),
            ));
        }
        if !truth.iter().all(|x| x.is_finite()) {
            return Err(PackingError::NonFinite("target"));
        }
        products.clear();
        for lane in &lanes {
            let x = field(
                dot_int_slice(&lane.left, a)? / (lane.s * half),
                rng.gauss(0.0, sigma),
                rng.gauss(0.0, sigma),
                leakage,
            )?;
            let y = field(
                dot_int_slice(&lane.right, b)? / (lane.t * half),
                rng.gauss(0.0, sigma),
                rng.gauss(0.0, sigma),
                leakage,
            )?;
            products.push(lane.s * lane.t * detect(x, y, receiver, rng.gauss(0.0, 1.0)) / divisor);
        }
        let power: f64 = truth.iter().map(|&x| x * x).sum();
        let residual: f64 = w
            .iter()
            .zip(truth)
            .map(|(row, &target)| {
                let d = dot_f64_slice(row, &products) - target;
                d * d
            })
            .sum();
        signal += power;
        error += residual;
        let trial = snr(power, residual);
        if !trial.is_finite() {
            return Err(PackingError::NonFinite("trial SNR"));
        }
        trial_snr.push(trial);
    }
    let snr_db = snr(signal, error);
    if !snr_db.is_finite() {
        return Err(PackingError::NonFinite("aggregate SNR"));
    }
    Ok(SimulationRun { snr_db, trial_snr })
}

/// Coherent optical MZI noise report entry for one `(input_bits, sigma)` operating point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MziMetrics {
    /// Input quantization precision in bits.
    pub input_bits: usize,
    /// Per-arm phase (rad) and relative gain Gaussian standard deviation.
    pub sigma: f64,
    /// Aggregate SNR across all trials in dB.
    pub snr_db: f64,
    /// Lowest single-trial SNR observed in dB.
    pub min_snr_db: f64,
    /// Aggregate SNR loss vs same-size `schoolbook` in dB.
    pub loss_db: f64,
    /// Aggregate ENOB loss vs same-size `schoolbook`.
    pub enob_loss: f64,
    /// Worst paired per-trial SNR loss vs same-size `schoolbook` in dB.
    pub max_paired_loss_db: f64,
    /// Worst paired per-trial ENOB loss vs same-size `schoolbook`.
    pub max_paired_enob_loss: f64,
}

/// Summarize one simulation run against the same-size `schoolbook` reference run,
/// failing closed on any `NaN`, infinity, or mismatched trial arrays.
pub fn noise_metrics(
    bits: usize,
    sigma: f64,
    run: &SimulationRun,
    reference: &SimulationRun,
) -> Result<MziMetrics, String> {
    if !sigma.is_finite() || !run.snr_db.is_finite() || !reference.snr_db.is_finite() {
        return Err("non-finite optical SNR or sigma".to_string());
    }
    if run.trial_snr.is_empty() || run.trial_snr.len() != reference.trial_snr.len() {
        return Err("mismatched or empty optical trial SNR arrays".to_string());
    }
    let mut min_snr_db = f64::INFINITY;
    let mut worst = f64::NEG_INFINITY;
    for (&after, &before) in run.trial_snr.iter().zip(&reference.trial_snr) {
        if !after.is_finite() || !before.is_finite() {
            return Err("non-finite per-trial optical SNR".to_string());
        }
        if after < min_snr_db {
            min_snr_db = after;
        }
        let diff = before - after;
        if !diff.is_finite() {
            return Err("non-finite paired optical SNR loss".to_string());
        }
        if diff > worst {
            worst = diff;
        }
    }
    let db_bit = db_per_bit();
    let loss_db = reference.snr_db - run.snr_db;
    if !loss_db.is_finite() {
        return Err("non-finite aggregate optical SNR loss".to_string());
    }
    Ok(MziMetrics {
        input_bits: bits,
        sigma,
        snr_db: run.snr_db,
        min_snr_db,
        loss_db,
        enob_loss: loss_db / db_bit,
        max_paired_loss_db: worst,
        max_paired_enob_loss: worst / db_bit,
    })
}

/// Analytical Frobenius-weighted receiver noise amplification factor `sum_r ||W_{:,r}||_2^2 * (||U_r||_1 * ||V_r||_1)^2`.
pub fn analytical_l1_noise_factor(tile: &Tile) -> Result<f64, PackingError> {
    tile.validate()?;
    let u = tile.u.checked_rows()?;
    let v = tile.v.checked_rows()?;
    let w = tile.w.checked_rows()?;
    let divisor = tile
        .u
        .denominator
        .checked_mul(tile.v.denominator)
        .and_then(|d| d.checked_mul(tile.w.denominator))
        .ok_or(PackingError::DenominatorOverflow)? as f64;
    let inv_div2 = 1.0 / (divisor * divisor);
    let mut w_col_sq = vec![0.0f64; tile.rank()];
    for row in &w {
        for (&r, &c) in row {
            let cf = c as f64;
            w_col_sq[r] += cf * cf;
        }
    }
    Ok(u.iter()
        .zip(&v)
        .enumerate()
        .map(|(r, (a, b))| {
            let s: f64 = a.values().map(|c| c.unsigned_abs() as f64).sum();
            let t: f64 = b.values().map(|c| c.unsigned_abs() as f64).sum();
            w_col_sq[r] * (s * t) * (s * t) * inv_div2
        })
        .sum())
}
