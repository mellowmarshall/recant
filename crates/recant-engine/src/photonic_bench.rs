//! Reversible four-mode kernel benchmarks, one input vector per invocation.
//!
//! The array executes an exact integer numerator with a shared scale.
//! One optical symbol passes through every programmed layer. Compare energy
//! per vector since a digital instruction and a physical MZI differ in scope.

mod kernels;
mod report;

use recant_sim::optical_budget::ModulatorTech;
use recant_sim::optical_yield::{YieldConfig, YieldMetrics, YieldPoint, sweep_optical_yield};

use crate::optical_map::{AdiabaticTileMapping, HybridTarget, map_adiabatic_run, report_prices};

pub use kernels::Kernel;

/// Scope and calibration boundary included in both report formats.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical photonic estimates. The 2LAL/S2LAL array uses the stage-2 10 MHz 2LAL ledger [SIM on I]. No silicon measurements.";

/// Common inputs across the fixed 6, 9 and 12 bit DAC grid at 0 and +3 K.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BenchConfig {
    /// Seed reused across technologies, policies and operating points.
    pub seed: u64,
    /// Dies per point, 1..=4096.
    pub samples: usize,
    /// Static phase standard deviation per shifter, radians.
    pub sigma_phase_rad: f64,
    /// Standard deviation of the coupler power split.
    pub sigma_kappa: f64,
    /// Power of an additional pi-radian heater correction, watts.
    pub trim_w_per_pi: f64,
    /// Optical vectors per second.
    pub f_sym_hz: f64,
}

impl Default for BenchConfig {
    fn default() -> Self {
        Self {
            seed: 2475,
            samples: 256,
            sigma_phase_rad: 0.08,
            sigma_kappa: 0.01,
            trim_w_per_pi: 0.015,
            f_sym_hz: 25.0e9,
        }
    }
}

impl BenchConfig {
    fn grid(self) -> Result<Vec<YieldConfig>, String> {
        let mut points = Vec::new();
        for phase_dac_bits in [6, 9, 12] {
            for delta_temp_k in [0.0, 3.0] {
                for tech in [
                    ModulatorTech::ThermoOpticSi,
                    ModulatorTech::ElectroOpticLiNbO3,
                ] {
                    let cfg = YieldConfig {
                        seed: self.seed,
                        samples: self.samples,
                        sigma_phase_rad: self.sigma_phase_rad,
                        sigma_kappa: self.sigma_kappa,
                        trim_w_per_pi: self.trim_w_per_pi,
                        f_sym_hz: self.f_sym_hz,
                        tech,
                        phase_dac_bits,
                        delta_temp_k,
                    };
                    cfg.validate()?;
                    points.push(cfg);
                }
            }
        }
        Ok(points)
    }
}

/// Paired technologies at one resolution and temperature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comparison {
    /// Thermo-optic silicon.
    pub si: YieldPoint,
    /// Electro-optic lithium niobate.
    pub ln: YieldPoint,
}

impl Comparison {
    fn policies(&self, trimmed: bool) -> (&YieldMetrics, &YieldMetrics) {
        if trimmed {
            (&self.si.trimmed, &self.ln.trimmed)
        } else {
            (&self.si.untrimmed, &self.ln.untrimmed)
        }
    }

    /// Lowest joules per vector among the digital reference and meshes
    /// where at least 90% of dies reach 0.99 fidelity. Ties retain the
    /// first candidate in array, silicon, lithium niobate order.
    pub fn best_target(&self, digital_j: f64, trimmed: bool) -> HybridTarget {
        let (si, ln) = self.policies(trimmed);
        let mut winner = HybridTarget::Adiabatic2Lal;
        let mut cost = digital_j;
        for (metrics, target) in [
            (si, HybridTarget::PhotonicThermoOptic),
            (ln, HybridTarget::PhotonicElectroOptic),
        ] {
            if metrics.fidelity.yield_99 >= 0.90 && metrics.energy_per_vector_j < cost {
                winner = target;
                cost = metrics.energy_per_vector_j;
            }
        }
        winner
    }
}

/// One verified transform, its actual array run and all optical comparisons.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelBenchmark {
    /// Kernel and exact transform.
    pub kernel: Kernel,
    /// Forward-run ledger, with a separately verified inverse.
    pub adiabatic: AdiabaticTileMapping,
    /// Number of alternating layers traversed in one symbol.
    pub depth: usize,
    /// Operating points in DAC then temperature order.
    pub points: Vec<Comparison>,
}

impl KernelBenchmark {
    /// Midpoint clocked energy for one complete array execution, joules.
    pub fn digital_energy_j(&self) -> f64 {
        0.5 * self.adiabatic.clocked_energy_j_lo + 0.5 * self.adiabatic.clocked_energy_j_hi
    }
}

/// Deterministic reversible benchmark report.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkReport {
    /// Shared process, seed and symbol assumptions.
    pub config: BenchConfig,
    /// Verified kernels in stable order.
    pub kernels: Vec<KernelBenchmark>,
}

/// Run the array and the paired fabrication sweep for each programmed unitary.
pub fn run_benchmarks(config: BenchConfig) -> Result<BenchmarkReport, String> {
    let grid = config.grid()?;
    let prices = report_prices()?;
    let mut kernels = Vec::new();
    for kernel in Kernel::ALL {
        let mesh = kernel.mesh()?;
        let adiabatic = map_adiabatic_run(&kernel.execute()?, &prices);
        let points = sweep_optical_yield(&mesh, &grid)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[si, ln]| Comparison { si, ln })
            .collect();
        kernels.push(KernelBenchmark {
            kernel,
            adiabatic,
            depth: mesh.stages().len(),
            points,
        });
    }
    Ok(BenchmarkReport { config, kernels })
}
