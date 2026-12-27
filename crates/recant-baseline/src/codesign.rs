//! Multi-architecture hybrid co-design report for matched verified reversible workloads.
//!
//! Extends [`crate::crossover`] across Conventional RV32I CMOS, Adiabatic 2LAL CMOS,
//! and Photonic Clements MZI (`ThermoOpticSi` and `ElectroOpticLiNbO3`) meshes in SI
//! base units. Electronic `energy_per_op_j` normalizes verified batch energy over each
//! kernel's exact logical lane-op count (`batch_logical_ops`); photonic `energy_per_op_j`
//! reports electrical energy per reversible 2x2 MZI rotation matching `recant_sim::optical_budget`.
//! All figures in this module are explicitly tagged `UNCALIBRATED` analytical estimates
//! (`[S/I]` / `[I]`) and never claim measured silicon numbers.

mod photonic;
mod render;

use std::f64::consts::PI;
use std::fmt;

use crate::crossover::{BATCH, KERNELS, Kernel, Profile, compare};

pub use photonic::ModulatorKind;
pub use render::{render_json, render_markdown};

/// Schema version emitted by [`render_json`].
pub const CODESIGN_SCHEMA_VERSION: &str = "1.0.0";

const MAX_SYMBOL_RATE_HZ: f64 = 1.0e14;
pub(crate) const LAL2_AREA_MM2: f64 = 0.008_385;

/// Architecture family evaluated for each verified reversible kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodesignArch {
    /// Scalar RV32I CMOS schedule with Baseline A median instruction energy `[S/I]`.
    Rv32iCmos,
    /// Adiabatic 2LAL datapath with resonant LC tank recovery `[I]`.
    Adiabatic2Lal,
    /// Silicon thermo-optic Clements MZI optical mesh `[I]`.
    PhotonicClementsSi,
    /// Thin-film LiNbO3 electro-optic Clements MZI optical mesh `[I]`.
    PhotonicClementsLn,
}

impl CodesignArch {
    /// Canonical lowercase key used in JSON reports.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Rv32iCmos => "rv32i_cmos",
            Self::Adiabatic2Lal => "adiabatic_2lal",
            Self::PhotonicClementsSi => "photonic_clements_si",
            Self::PhotonicClementsLn => "photonic_clements_ln",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rv32iCmos => "RV32I CMOS",
            Self::Adiabatic2Lal => "Adiabatic 2LAL",
            Self::PhotonicClementsSi => "Photonic Clements (Si)",
            Self::PhotonicClementsLn => "Photonic Clements (LiNbO3)",
        }
    }
}

/// Error returned when co-design configuration inputs or derived metrics fail validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodesignError {
    /// A floating-point parameter was NaN or infinite.
    NonFiniteInput,
    /// A strictly positive parameter was `<= 0` or out of physical range.
    InvalidParameter(String),
    /// Optical link loss exceeded physical overflow guard.
    LossBudgetOverflow,
    /// An intermediate energy, latency, power, or breakeven metric overflowed or underflowed.
    NumericOverflow,
    /// Underlying verified kernel comparison failed.
    KernelFailure(String),
}

impl fmt::Display for CodesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteInput => f.write_str("non-finite co-design parameter"),
            Self::InvalidParameter(msg) => write!(f, "invalid co-design parameter: {msg}"),
            Self::LossBudgetOverflow => {
                f.write_str("optical insertion loss exceeds physical bound")
            }
            Self::NumericOverflow => {
                f.write_str("co-design metric overflowed or underflowed finite positive bounds")
            }
            Self::KernelFailure(msg) => write!(f, "kernel evaluation failed: {msg}"),
        }
    }
}

impl std::error::Error for CodesignError {}

/// Analytical SI parameters for unified RV32I + 2LAL + Photonic co-design sweeps `[I]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CodesignConfig {
    /// Deterministic PRNG seed passed to [`crate::crossover::compare`].
    pub seed: u32,
    /// RV32I CMOS clock frequency, hertz.
    pub rv32i_clock_hz: f64,
    /// RV32I CMOS energy per instruction (Baseline A median proxy `[S/I]`), joules.
    pub rv32i_energy_per_instr_j: f64,
    /// Adiabatic 2LAL resonant clock frequency, hertz.
    pub lal2_clock_hz: f64,
    /// Effective stage `C * Vdd^2` energy quantum `[I]`, joules.
    pub lal2_stage_cv2_j: f64,
    /// Adiabatic 2LAL resonant tank quality factor `Q_tank`.
    pub lal2_tank_q: f64,
    /// Adiabatic ramp factor `RC / T` in thousandths (passed to [`crate::crossover::Profile`]).
    pub lal2_rc_over_t_milli: u32,
    /// Optical symbol rate for Clements MZI meshes, hertz.
    pub photonic_symbol_rate_hz: f64,
    /// Photodetector sensitivity floor per optical mode, watts.
    pub photonic_p_rx_min_w: f64,
    /// Laser wall-plug efficiency in `(0.0, 1.0]`.
    pub photonic_laser_wpe: f64,
    /// Global photonic temperature excursion `delta_T`, kelvin.
    pub photonic_delta_temp_k: f64,
}

impl CodesignConfig {
    /// Default deterministic analytical co-design preset (`[I]`).
    pub const fn default_analytical() -> Self {
        Self {
            seed: 2434,
            rv32i_clock_hz: 500.0e6,
            rv32i_energy_per_instr_j: 19.22e-12,
            lal2_clock_hz: 10.0e6,
            lal2_stage_cv2_j: 0.60e-15,
            lal2_tank_q: 120.0,
            lal2_rc_over_t_milli: 40,
            photonic_symbol_rate_hz: 25.0e9,
            photonic_p_rx_min_w: 10.0e-6,
            photonic_laser_wpe: 0.25,
            photonic_delta_temp_k: 0.0,
        }
    }

    /// Validate all physical bounds and finiteness.
    pub fn validate(&self) -> Result<(), CodesignError> {
        let floats = [
            self.rv32i_clock_hz,
            self.rv32i_energy_per_instr_j,
            self.lal2_clock_hz,
            self.lal2_stage_cv2_j,
            self.lal2_tank_q,
            self.photonic_symbol_rate_hz,
            self.photonic_p_rx_min_w,
            self.photonic_laser_wpe,
            self.photonic_delta_temp_k,
        ];
        if floats.iter().any(|v| !v.is_finite()) {
            return Err(CodesignError::NonFiniteInput);
        }
        if self.rv32i_clock_hz <= 0.0 || self.rv32i_energy_per_instr_j <= 0.0 {
            return Err(CodesignError::InvalidParameter(
                "RV32I clock and energy must be > 0".into(),
            ));
        }
        if self.lal2_clock_hz <= 0.0
            || self.lal2_stage_cv2_j <= 0.0
            || self.lal2_tank_q <= 0.0
            || self.lal2_rc_over_t_milli == 0
        {
            return Err(CodesignError::InvalidParameter(
                "2LAL clock, stage CV^2, tank Q, and RC/T must be > 0".into(),
            ));
        }
        if !(self.photonic_symbol_rate_hz > 0.0
            && self.photonic_symbol_rate_hz <= MAX_SYMBOL_RATE_HZ)
        {
            return Err(CodesignError::InvalidParameter(
                "photonic_symbol_rate_hz out of physical range".into(),
            ));
        }
        if self.photonic_p_rx_min_w <= 0.0 {
            return Err(CodesignError::InvalidParameter(
                "photonic_p_rx_min_w must be > 0".into(),
            ));
        }
        if !(self.photonic_laser_wpe > 0.0 && self.photonic_laser_wpe <= 1.0) {
            return Err(CodesignError::InvalidParameter(
                "photonic_laser_wpe must lie in (0.0, 1.0]".into(),
            ));
        }
        Ok(())
    }
}

/// Evaluated SI metrics for one architecture on one verified kernel batch.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchMetrics {
    /// Hardware architecture evaluated.
    pub arch: CodesignArch,
    /// Effective electrical energy per logical lane op (electronic) or 2x2 MZI op (photonic), joules.
    pub energy_per_op_j: f64,
    /// Total electrical energy for the verified `BATCH` run, joules.
    pub total_energy_j: f64,
    /// Batch latency, seconds.
    pub latency_s: f64,
    /// Average electrical power draw, watts.
    pub power_w: f64,
    /// End-to-end logical or unitary fidelity in `[0.0, 1.0]`.
    pub fidelity: f64,
    /// Die area proxy, square millimeters.
    pub area_proxy_mm2: f64,
    /// Optical mode count `N` (photonic architectures only).
    pub mode_count: Option<usize>,
    /// Active programmable MZI count `N*(N-1)/2` (photonic architectures only).
    pub mzi_count: Option<usize>,
    /// Total optical insertion loss in dB (photonic architectures only).
    pub insertion_loss_db: Option<f64>,
    /// Receiver optical SNR in dB (photonic architectures only).
    pub snr_db: Option<f64>,
    /// Always `false` for analytical co-design projections.
    pub calibrated: bool,
    /// Provenance tag (`[S/I]` or `[I]`).
    pub provenance_tag: &'static str,
}

/// Complete multi-architecture comparison for one verified reversible kernel.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelCodesign {
    /// Kernel enum identifier.
    pub kernel: Kernel,
    /// Stable kernel label matching [`crate::crossover::KERNELS`].
    pub label: &'static str,
    /// Exact logical reversible lane/word operations across the `BATCH` inputs.
    pub batch_logical_ops: u64,
    /// Verified RV32I scalar instruction cycles for `BATCH` inputs.
    pub rv32i_cycles: u64,
    /// Verified 2LAL power-clock cycles for `BATCH` inputs.
    pub lal2_cycles: u64,
    /// Verified 2LAL stage equivalents for `BATCH` inputs.
    pub lal2_stages: u64,
    /// Whether this kernel's inner transform is linear/unitary for Clements optical mapping.
    pub linear_reversible_fit: bool,
    /// Metrics for all four evaluated architectures.
    pub metrics: Vec<ArchMetrics>,
    /// Exact 2D Pareto frontier architectures (`energy_per_op_j`, `latency_s`).
    pub frontier_2d: Vec<CodesignArch>,
    /// Exact 3D Pareto frontier architectures (`energy_per_op_j`, `latency_s`, `fidelity`).
    pub frontier_3d_fidelity: Vec<CodesignArch>,
    /// Maximum integral `RC/T` (thousandths) where 2LAL beats RV32I CMOS from [`crate::crossover::compare`].
    pub lal2_max_rc_over_t_milli: Option<u64>,
    /// Closed-form symbol rate (Hz) where LiNbO3 Clements beats 2LAL on energy/op.
    pub photonic_ln_vs_lal2_fsym_hz: Option<f64>,
}

/// Complete co-design report across all six verified kernels.
#[derive(Debug, Clone, PartialEq)]
pub struct CodesignReport {
    /// Output JSON schema version string.
    pub schema_version: &'static str,
    /// Explicit calibration and provenance disclaimer.
    pub provenance_banner: String,
    /// Configuration evaluated.
    pub config: CodesignConfig,
    /// Per-kernel co-design summaries in [`crate::crossover::KERNELS`] order.
    pub kernels: Vec<KernelCodesign>,
}

/// Exact logical reversible word/lane operation count per input pair for each [`Kernel`].
pub const fn kernel_logical_ops_per_pair(kernel: Kernel) -> u64 {
    match kernel {
        Kernel::LiftQ16 => 2,
        Kernel::LiftQ32 => 4,
        Kernel::Haar4x32 => 8,
        Kernel::Haar8x16 => 16,
        Kernel::Residual4x32 => 8,
        Kernel::Residual8x16 => 16,
    }
}

fn check_electronic_metrics(
    total_j: f64,
    e_op_j: f64,
    latency_s: f64,
    power_w: f64,
) -> Result<(), CodesignError> {
    let vals = [total_j, e_op_j, latency_s, power_w];
    if vals.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        return Err(CodesignError::NumericOverflow);
    }
    Ok(())
}

fn dominates(a: &ArchMetrics, b: &ArchMetrics, include_fidelity: bool) -> bool {
    if include_fidelity {
        a.energy_per_op_j <= b.energy_per_op_j
            && a.latency_s <= b.latency_s
            && a.fidelity >= b.fidelity
            && (a.energy_per_op_j < b.energy_per_op_j
                || a.latency_s < b.latency_s
                || a.fidelity > b.fidelity)
    } else {
        a.energy_per_op_j <= b.energy_per_op_j
            && a.latency_s <= b.latency_s
            && (a.energy_per_op_j < b.energy_per_op_j || a.latency_s < b.latency_s)
    }
}

fn frontier_archs(metrics: &[ArchMetrics], include_fidelity: bool) -> Vec<CodesignArch> {
    let mut out = Vec::new();
    for (i, cand) in metrics.iter().enumerate() {
        let dom = metrics
            .iter()
            .enumerate()
            .any(|(j, other)| j != i && dominates(other, cand, include_fidelity));
        if !dom {
            out.push(cand.arch);
        }
    }
    out
}

/// Evaluate all matched verified workloads across RV32I CMOS, 2LAL, and Photonic Clements MZI.
pub fn evaluate_codesign(cfg: &CodesignConfig) -> Result<CodesignReport, CodesignError> {
    cfg.validate()?;
    let profile = Profile {
        rv32i_cycle: 32,
        hold_cycle: 1,
        rc_over_t_milli: cfg.lal2_rc_over_t_milli,
    };
    let mut kernels = Vec::with_capacity(KERNELS.len());
    for (kernel, label) in KERNELS {
        let cmp = compare(kernel, cfg.seed, profile).map_err(CodesignError::KernelFailure)?;
        let batch_logical_ops = (BATCH as u64) * kernel_logical_ops_per_pair(kernel);
        let ops_f = batch_logical_ops as f64;

        let rv_total_j = (cmp.cycles.rv32i as f64) * cfg.rv32i_energy_per_instr_j;
        let rv_latency_s = (cmp.cycles.rv32i as f64) / cfg.rv32i_clock_hz;
        let rv_e_op = rv_total_j / ops_f;
        let rv_power_w = rv_total_j / rv_latency_s;
        check_electronic_metrics(rv_total_j, rv_e_op, rv_latency_s, rv_power_w)?;
        let rv_metrics = ArchMetrics {
            arch: CodesignArch::Rv32iCmos,
            energy_per_op_j: rv_e_op,
            total_energy_j: rv_total_j,
            latency_s: rv_latency_s,
            power_w: rv_power_w,
            fidelity: 1.0,
            area_proxy_mm2: 0.003_354_129,
            mode_count: None,
            mzi_count: None,
            insertion_loss_db: None,
            snr_db: None,
            calibrated: false,
            provenance_tag: "[S/I]",
        };

        let tank_loss_frac = PI / (4.0 * cfg.lal2_tank_q);
        let ramp_loss_frac = f64::from(cfg.lal2_rc_over_t_milli) * 1.0e-3;
        let lal2_total_j =
            (cmp.stages as f64) * cfg.lal2_stage_cv2_j * (ramp_loss_frac + tank_loss_frac)
                + (cmp.cycles.lal2.get() as f64) * cfg.lal2_stage_cv2_j;
        let lal2_latency_s = (cmp.cycles.lal2.get() as f64) / cfg.lal2_clock_hz;
        let lal2_e_op = lal2_total_j / ops_f;
        let lal2_power_w = lal2_total_j / lal2_latency_s;
        check_electronic_metrics(lal2_total_j, lal2_e_op, lal2_latency_s, lal2_power_w)?;
        let lal2_metrics = ArchMetrics {
            arch: CodesignArch::Adiabatic2Lal,
            energy_per_op_j: lal2_e_op,
            total_energy_j: lal2_total_j,
            latency_s: lal2_latency_s,
            power_w: lal2_power_w,
            fidelity: 1.0,
            area_proxy_mm2: LAL2_AREA_MM2,
            mode_count: None,
            mzi_count: None,
            insertion_loss_db: None,
            snr_db: None,
            calibrated: false,
            provenance_tag: "[I]",
        };

        let (modes, linear_fit) = photonic::kernel_photonic_spec(kernel);
        let (si_metrics, _, _) = photonic::eval_photonic(cfg, ModulatorKind::ThermoOpticSi, modes)?;
        let (ln_metrics, ln_p_static, ln_e_floor) =
            photonic::eval_photonic(cfg, ModulatorKind::ElectroOpticLiNbO3, modes)?;
        let ln_mzi_f = (modes * (modes - 1) / 2) as f64;
        let photonic_ln_vs_lal2_fsym_hz = if lal2_e_op > ln_e_floor {
            let f = ln_p_static / (ln_mzi_f * (lal2_e_op - ln_e_floor));
            (f.is_finite() && f > 0.0 && f <= MAX_SYMBOL_RATE_HZ).then_some(f)
        } else {
            None
        };

        let metrics = vec![rv_metrics, lal2_metrics, si_metrics, ln_metrics];
        let frontier_2d = frontier_archs(&metrics, false);
        let frontier_3d_fidelity = frontier_archs(&metrics, true);
        kernels.push(KernelCodesign {
            kernel,
            label,
            batch_logical_ops,
            rv32i_cycles: cmp.cycles.rv32i,
            lal2_cycles: cmp.cycles.lal2.get(),
            lal2_stages: cmp.stages,
            linear_reversible_fit: linear_fit,
            metrics,
            frontier_2d,
            frontier_3d_fidelity,
            lal2_max_rc_over_t_milli: cmp.max_rc_over_t_milli,
            photonic_ln_vs_lal2_fsym_hz,
        });
    }
    Ok(CodesignReport {
        schema_version: CODESIGN_SCHEMA_VERSION,
        provenance_banner: "UNCALIBRATED analytical multi-architecture co-design report across verified reversible workloads: RV32I uses scalar shift-add schedule with Baseline A energy proxy [S/I]; 2LAL and Photonic Clements MZI figures are analytical [I] models (electronic E/op normalized by kernel logical lane ops; photonic E/op per reversible 2x2 MZI op). No measured silicon claims.".into(),
        config: *cfg,
        kernels,
    })
}
