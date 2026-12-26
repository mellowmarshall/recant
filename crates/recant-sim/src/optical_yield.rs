//! [I] UNCALIBRATED fabrication yield of a programmed Clements mesh.
//!
//! Compare the complete lossless transfer matrix with its nominal unitary,
//! including relative phase between columns. The optical link budget prices
//! insertion loss separately. Each die is evaluated twice with identical
//! couplers, phase offsets and thermal excursion. Trimming compensates only
//! the static phase offsets, with the same DAC grid used for both settings.

mod fabrication;

use std::f64::consts::TAU;

use crate::optical_budget::{
    MAX_SYMBOL_RATE_HZ, ModulatorTech, OpticalBudgetConfig, OpticalBudgetMetrics,
    clements_mzi_count, evaluate_optical_budget,
};
use crate::photonic::MziNoiseModel;
use crate::photonic_mesh::{MAX_MATRIX_MODES, PhotonicMesh};
use crate::tank_sweep::MAX_SWEEP_POINTS;

/// Provenance of all yield, power and energy estimates.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical Clements MZI fabrication model";
/// Maximum dies per operating point.
pub const MAX_SAMPLES: usize = 4096;
/// Bound the total number of MZI basis-vector updates per sweep, per trim policy.
pub const MAX_BASIS_UPDATES: usize = 64 * 1024 * 1024;

/// One process and operating point. Reuse a seed to compare the same dies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YieldConfig {
    /// Integer seed, including zero.
    pub seed: u64,
    /// Number of fabricated dies in 1..=4096.
    pub samples: usize,
    /// Independent static phase standard deviation per shifter, 0..=1 rad.
    pub sigma_phase_rad: f64,
    /// Standard deviation of each coupler's power split, 0..=0.25.
    pub sigma_kappa: f64,
    /// Uniform DAC resolution over one turn, 6..=12 bits.
    pub phase_dac_bits: u8,
    /// Signed temperature excursion from trim temperature, within ±100 K.
    pub delta_temp_k: f64,
    /// Power for a pi-radian differential heater correction, (0, 1] W.
    pub trim_w_per_pi: f64,
    /// Modulator preset for thermal sensitivity and link power.
    pub tech: ModulatorTech,
    /// Symbols per second, 1..=10^14 Hz.
    pub f_sym_hz: f64,
}

impl YieldConfig {
    /// Reject unsupported process and operating ranges before sampling.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_SAMPLES).contains(&self.samples) {
            return Err("expected 1..=4096 samples".into());
        }
        if !(6..=12).contains(&self.phase_dac_bits) {
            return Err("expected 6..=12 DAC bits".into());
        }
        if !(0.0..=1.0).contains(&self.sigma_phase_rad) || !(0.0..=0.25).contains(&self.sigma_kappa)
        {
            return Err("invalid fabrication standard deviation".into());
        }
        if !(-100.0..=100.0).contains(&self.delta_temp_k) {
            return Err("invalid temperature excursion".into());
        }
        if !(self.trim_w_per_pi > 0.0 && self.trim_w_per_pi <= 1.0) {
            return Err("invalid trim heater power".into());
        }
        if !(1.0..=MAX_SYMBOL_RATE_HZ).contains(&self.f_sym_hz) {
            return Err("invalid optical symbol rate".into());
        }
        Ok(())
    }
}

/// Exact empirical statistics over every sampled die, with inclusive yield thresholds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FidelitySummary {
    /// Lowest fidelity.
    pub min: f64,
    /// Linearly interpolated tenth percentile.
    pub p10: f64,
    /// Median.
    pub p50: f64,
    /// Linearly interpolated ninetieth percentile.
    pub p90: f64,
    /// Highest fidelity.
    pub max: f64,
    /// Arithmetic mean.
    pub mean: f64,
    /// Fraction with fidelity at least 0.99.
    pub yield_99: f64,
    /// Fraction with fidelity at least 0.95.
    pub yield_95: f64,
    /// Fraction with fidelity at least 0.90.
    pub yield_90: f64,
}

impl FidelitySummary {
    fn from_samples(mut values: Vec<f64>) -> Self {
        values.sort_unstable_by(f64::total_cmp);
        let n = values.len();
        let percentile = |tenths: usize| {
            let rank = (n - 1) * tenths;
            let lower = values[rank / 10];
            lower + (values[rank.div_ceil(10)] - lower) * (rank % 10) as f64 / 10.0
        };
        let fraction = |target| (n - values.partition_point(|&v| v < target)) as f64 / n as f64;
        Self {
            min: values[0],
            p10: percentile(1),
            p50: percentile(5),
            p90: percentile(9),
            max: values[n - 1],
            mean: values.iter().sum::<f64>() / n as f64,
            yield_99: fraction(0.99),
            yield_95: fraction(0.95),
            yield_90: fraction(0.90),
        }
    }
}

/// [I] UNCALIBRATED results for one trim policy at steady-state throughput.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YieldMetrics {
    /// Lossless normalized Hilbert-Schmidt fidelity distribution.
    pub fidelity: FidelitySummary,
    /// Mean incremental heater power across dies, watts.
    pub trim_power_w: f64,
    /// Mean laser, transceiver, tuning and extra trim power, watts.
    pub total_power_w: f64,
    /// Mean joules per 2×2 MZI operation.
    pub energy_per_op_j: f64,
    /// Mean joules per full input vector, one symbol.
    pub energy_per_vector_j: f64,
}

impl YieldMetrics {
    fn new(budget: &OpticalBudgetMetrics, samples: Vec<f64>, trim_sum_w: f64) -> Self {
        let trim_power_w = trim_sum_w / samples.len() as f64;
        let total_power_w = budget.p_total_w + trim_power_w;
        Self {
            fidelity: FidelitySummary::from_samples(samples),
            trim_power_w,
            total_power_w,
            energy_per_op_j: total_power_w / budget.throughput_ops_per_s,
            energy_per_vector_j: total_power_w / budget.f_sym_hz,
        }
    }
}

/// Paired results for a single fabrication and operating point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YieldPoint {
    /// Model boundary for all figures.
    pub provenance: &'static str,
    /// Reproducible operating point.
    pub config: YieldConfig,
    /// Total number of physical MZI cells.
    pub mzi_count: usize,
    /// Optical insertion loss, dB.
    pub loss_db: f64,
    /// Single-pass flight, symbol and transceiver latency, seconds.
    pub latency_s: f64,
    /// Nominal control settings.
    pub untrimmed: YieldMetrics,
    /// Reprogrammed controls and incremental heater cost.
    pub trimmed: YieldMetrics,
}

fn check_mesh(mesh: &PhotonicMesh) -> Result<usize, String> {
    let n = mesh.num_modes();
    if n > MAX_MATRIX_MODES {
        return Err("yield requires at most 64 modes".into());
    }
    let cells = clements_mzi_count(n, mesh.stages().len()).map_err(|e| e.to_string())?;
    for (i, stage) in mesh.stages().iter().enumerate() {
        if !stage.crossings.is_empty() || stage.mzis.len() != (n - i % 2) / 2 {
            return Err("expected alternating Clements layers without crossings".into());
        }
        for gate in &stage.mzis {
            if gate.upper_mode % 2 != i % 2 || gate.lower_mode != gate.upper_mode + 1 {
                return Err("expected adjacent Clements pairs".into());
            }
            if gate.theta_rad.abs() > TAU
                || gate.phi_rad.abs() > TAU
                || gate.local_delta_theta_rad != 0.0
                || gate.local_delta_phi_rad != 0.0
                || gate.local_delta_temp_k != 0.0
            {
                return Err("expected nominal phases within one turn and no preset offsets".into());
            }
        }
    }
    Ok(cells)
}

/// Sweep programmed, unbiased Clements layers in caller order. All phases
/// must be within ±2π. The validated mesh bounds depth, and dense evaluation
/// additionally caps modes and total work across all points.
pub fn sweep_optical_yield(
    mesh: &PhotonicMesh,
    configs: &[YieldConfig],
) -> Result<Vec<YieldPoint>, String> {
    if configs.is_empty() || configs.len() > MAX_SWEEP_POINTS {
        return Err("invalid number of yield points".into());
    }
    let cells = check_mesh(mesh)?;
    let mut remaining = MAX_BASIS_UPDATES / mesh.num_modes() / cells;
    for cfg in configs {
        cfg.validate()?;
        remaining = remaining
            .checked_sub(cfg.samples)
            .ok_or("yield sweep exceeds work limit")?;
    }
    let ideal = mesh
        .transfer_matrix(&MziNoiseModel::ideal())
        .map_err(|e| e.to_string())?;
    configs
        .iter()
        .map(|&config| {
            let mut link = OpticalBudgetConfig::preset(
                config.tech,
                mesh.num_modes(),
                mesh.stages().len(),
                config.f_sym_hz,
            );
            link.noise.phase_dac_bits = Some(config.phase_dac_bits);
            link.noise.delta_temp_k = config.delta_temp_k;
            let budget = evaluate_optical_budget(&link).map_err(|e| e.to_string())?;
            let (raw, trimmed, power) =
                fabrication::sample(mesh, &ideal, config).map_err(|e| e.to_string())?;
            Ok(YieldPoint {
                provenance: PROVENANCE,
                config,
                mzi_count: cells,
                loss_db: budget.total_loss_db,
                latency_s: budget.latency_s,
                untrimmed: YieldMetrics::new(&budget, raw, 0.0),
                trimmed: YieldMetrics::new(&budget, trimmed, power),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_interpolation_and_inclusive_yields() {
        let s = FidelitySummary::from_samples(vec![0.95, 0.90, 0.80, 0.99, 1.0, 0.95]);
        assert_eq!((s.min, s.p50, s.max), (0.80, 0.95, 1.0));
        assert!((s.p10 - 0.85).abs() < 1e-15);
        assert!((s.p90 - 0.995).abs() < 1e-15);
        assert!((s.mean - 5.59 / 6.0).abs() < 1e-15);
        assert_eq!(
            (s.yield_99, s.yield_95, s.yield_90),
            (2.0 / 6.0, 4.0 / 6.0, 5.0 / 6.0)
        );
    }
}
