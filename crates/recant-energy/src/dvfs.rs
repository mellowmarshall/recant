//! 2LAL/S2LAL DVFS and thermal-corner energy-envelope sweeps with hardware-vs-CMOS breakeven.
//!
//! Anchors directly to the stage-2 gate-closed calibration (`10 MHz`, `0.7 V`, `TT 298.15 K`,
//! nominal resonant tank `Q = 120`) from [`crate::DEFAULT`], [`crate::BASELINE_A_TSV`],
//! [`crate::DATAPATH_TSV`], and [`recant_sim::presets::ASAP7`].
//!
//! Strict provenance discipline applies across every evaluated point: `calibrated = true`
//! (`[S]` / `CALIBRATED`) is emitted ONLY at the exact stage-2 `2LAL` anchor (`10 MHz`, `0.7 V`,
//! `298.15 K`, `Tt`, `Q = 120`, nominal stage `RC`). Every off-pick frequency, voltage, process
//! corner (`Ss`/`Ff`), temperature (`77 K`, `240 K`, `300 K`, `358 K`, `398 K`), `S2LAL` point,
//! and scaled `RV32I CMOS` point is explicitly marked `calibrated = false`,
//! `provenance_tag = "[I]"`, and `UNCALIBRATED` analytical projection.

mod corners;
mod envelope;
pub(crate) mod model;
mod render;

use std::fmt;

pub use corners::{DvfsCorner, DvfsSweepConfig, ProcessCorner};
pub use envelope::{
    default_corners, default_sweep_report, evaluate_corner, evaluate_point, evaluate_sweep,
};
pub use model::{
    STAGE2_ANCHOR_FREQ_HZ, STAGE2_ANCHOR_TANK_Q, STAGE2_ANCHOR_TEMP_K, STAGE2_ANCHOR_VDD_V,
    stage2_anchor_rc_time_const_s,
};
pub use render::{render_json, render_markdown};

/// Canonical JSON schema version emitted by [`render_json`].
pub const DVFS_SCHEMA_VERSION: &str = "1.0.0";

/// Maximum number of frequency grid samples allowed in a single DVFS sweep.
pub const MAX_DVFS_POINTS: usize = 16_384;

/// Minimum physical supply voltage accepted by DVFS corner validation, volts.
pub const MIN_VDD_V: f64 = 0.20;

/// Maximum physical supply voltage accepted by DVFS corner validation, volts.
pub const MAX_VDD_V: f64 = 2.00;

/// Minimum physical temperature accepted by DVFS corner validation, kelvin.
pub const MIN_TEMP_K: f64 = 4.0;

/// Maximum physical temperature accepted by DVFS corner validation, kelvin.
pub const MAX_TEMP_K: f64 = 500.0;

/// Maximum physical frequency accepted by DVFS sweep validation, hertz.
pub const MAX_FREQ_HZ: f64 = 1.0e13;

/// Maximum resonant tank quality factor accepted by DVFS corner validation.
pub const MAX_TANK_Q: f64 = 1.0e6;

/// Maximum effective stage RC time constant accepted by DVFS corner validation, seconds.
pub const MAX_RC_TIME_CONST_S: f64 = 1.0;

/// Hardware logic architecture evaluated across the DVFS frequency grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DvfsArch {
    /// Dual-rail 2LAL adiabatic CMOS driven by a resonant LC tank.
    Adiabatic2Lal,
    /// Quad-rail S2LAL adiabatic CMOS driven by a resonant LC tank.
    AdiabaticS2lal,
    /// Conventional irreversible RV32I CMOS baseline (Baseline A PicoRV32 anchor).
    Rv32iCmos,
}

impl DvfsArch {
    /// All evaluated DVFS architectures in canonical deterministic order.
    pub const ALL: [DvfsArch; 3] = [Self::Adiabatic2Lal, Self::AdiabaticS2lal, Self::Rv32iCmos];

    /// Canonical lowercase key used in JSON output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Adiabatic2Lal => "adiabatic_2lal",
            Self::AdiabaticS2lal => "adiabatic_s2lal",
            Self::Rv32iCmos => "rv32i_cmos",
        }
    }

    /// Human-readable label used in Markdown tables.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Adiabatic2Lal => "Adiabatic 2LAL",
            Self::AdiabaticS2lal => "Adiabatic S2LAL",
            Self::Rv32iCmos => "RV32I CMOS",
        }
    }
}

/// Fail-closed validation and model errors for DVFS thermal-corner sweeps.
#[derive(Debug, Clone, PartialEq)]
pub enum DvfsError {
    /// One or more floating-point inputs were NaN or infinite.
    NonFiniteInput,
    /// The frequency range was non-positive, inverted, or exceeded physical bounds.
    InvalidFrequencyRange(String),
    /// The grid point count was `< 2` or exceeded [`MAX_DVFS_POINTS`].
    InvalidGridSize(String),
    /// Supply voltage lay outside `[MIN_VDD_V, MAX_VDD_V]`.
    InvalidVoltage(f64),
    /// Temperature lay outside `[MIN_TEMP_K, MAX_TEMP_K]`.
    InvalidTemperature(f64),
    /// Resonant tank quality factor lay outside `(0, MAX_TANK_Q]`.
    InvalidTankQ(f64),
    /// Effective RC time constant lay outside `(0, MAX_RC_TIME_CONST_S]`.
    InvalidRcTimeConst(f64),
    /// No corners were supplied to [`evaluate_sweep`].
    EmptyCorners,
    /// Underlying calibrated table lookup or anchor model failed.
    Model(String),
}

impl fmt::Display for DvfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteInput => f.write_str("non-finite DVFS input"),
            Self::InvalidFrequencyRange(msg) => write!(f, "invalid DVFS frequency range: {msg}"),
            Self::InvalidGridSize(msg) => write!(f, "invalid DVFS grid size: {msg}"),
            Self::InvalidVoltage(v) => write!(
                f,
                "invalid supply voltage {v} V (must lie in [{MIN_VDD_V}, {MAX_VDD_V}] V)"
            ),
            Self::InvalidTemperature(t) => write!(
                f,
                "invalid temperature {t} K (must lie in [{MIN_TEMP_K}, {MAX_TEMP_K}] K)"
            ),
            Self::InvalidTankQ(q) => write!(
                f,
                "invalid tank quality factor Q={q} (must lie in (0, {MAX_TANK_Q}])"
            ),
            Self::InvalidRcTimeConst(rc) => write!(
                f,
                "invalid RC time constant {rc} s (must lie in (0, {MAX_RC_TIME_CONST_S}] s)"
            ),
            Self::EmptyCorners => f.write_str("DVFS corner list must not be empty"),
            Self::Model(msg) => write!(f, "DVFS calibrated anchor error: {msg}"),
        }
    }
}

impl std::error::Error for DvfsError {}

/// Single evaluated DVFS operating point in SI units with explicit provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsPoint {
    /// Hardware architecture evaluated.
    pub arch: DvfsArch,
    /// Clock frequency, hertz.
    pub frequency_hz: f64,
    /// Adiabatic resistive ramp dissipation per op, joules (`0.0` for CMOS).
    pub ramp_energy_j: f64,
    /// Resonant LC tank recovery loss per op, joules (`0.0` for CMOS).
    pub tank_loss_j: f64,
    /// Conventional irreversible `C_cmos * Vdd^2` switching energy per op, joules (`0.0` for adiabatic).
    pub cmos_switching_j: f64,
    /// Subthreshold and junction leakage energy per cycle `P_leak / f`, joules.
    pub leakage_energy_j: f64,
    /// Total electrical energy per op (`ramp + tank + cmos_switching + leakage`), joules.
    pub total_energy_j: f64,
    /// Energy-Delay Product `E * (1 / f)`, joule-seconds.
    pub edp_js: f64,
    /// Average electrical power `E * f`, watts.
    pub power_w: f64,
    /// Total dynamic charge-recovery efficiency `1 - (E_ramp + E_tank) / D` in `[0.0, 1.0]` (`0.0` for CMOS).
    pub recovery_eta: f64,
    /// Energy savings multiplier `E_cmos(f) / total_energy_j` at the same corner and frequency.
    pub savings_vs_cmos: f64,
    /// `true` ONLY at the exact stage-2 `10 MHz, 0.7 V, 298.15 K, TT, Q=120` 2LAL anchor.
    pub calibrated: bool,
    /// Provenance tag (`"[S]"` at exact stage-2 anchor; `"[I]"` for all analytical projections).
    pub provenance_tag: &'static str,
    /// Concise provenance and calibration boundary note.
    pub provenance_note: String,
}

/// Continuous frequency window over `[f_min_hz, f_max_hz]` where `E_arch(f) <= E_cmos(f)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BreakevenWindow {
    /// Architecture matches or beats CMOS across the entire swept frequency domain.
    Always,
    /// Architecture matches or beats CMOS inside `[f_min_hz, f_max_hz]`.
    Window {
        /// Low-frequency leakage-side breakeven boundary, hertz.
        f_min_hz: f64,
        /// High-frequency non-adiabatic ramp-side breakeven boundary, hertz.
        f_max_hz: f64,
    },
    /// Architecture exceeds CMOS energy across the entire swept frequency domain.
    Never,
}

impl BreakevenWindow {
    /// Returns `true` if `freq_hz` lies inside this breakeven window.
    ///
    /// For [`Self::Always`], dominance was verified over the evaluated sweep interval
    /// `[f_min_hz, f_max_hz]`; callers querying arbitrary frequencies should ensure
    /// `freq_hz` lies within that swept range.
    pub fn contains(self, freq_hz: f64) -> bool {
        if !(freq_hz.is_finite() && freq_hz > 0.0) {
            return false;
        }
        match self {
            Self::Always => true,
            Self::Window { f_min_hz, f_max_hz } => freq_hz >= f_min_hz && freq_hz <= f_max_hz,
            Self::Never => false,
        }
    }
}

/// Aggregated DVFS optimization and breakeven summary for one architecture at one corner.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsCurveSummary {
    /// Architecture summarized.
    pub arch: DvfsArch,
    /// Best frequency on the discrete log-spaced grid minimizing total energy, hertz.
    pub grid_best_f_opt_hz: f64,
    /// Minimum total energy observed on the discrete grid, joules.
    pub grid_best_energy_j: f64,
    /// High-precision refined minimum-energy frequency `f_opt` over the sweep domain, hertz.
    pub f_opt_hz: f64,
    /// Total energy per op at `f_opt_hz`, joules.
    pub min_energy_j: f64,
    /// Energy savings ratio `E_cmos(f_opt_hz) / min_energy_j` at `f_opt_hz`.
    pub savings_vs_cmos_at_f_opt: f64,
    /// Best frequency on the discrete grid minimizing `EDP = E / f`, hertz.
    pub grid_best_f_edp_opt_hz: f64,
    /// Minimum EDP observed on the discrete grid, joule-seconds.
    pub grid_best_edp_js: f64,
    /// High-precision refined minimum-EDP frequency `f_edp_opt >= f_opt`, hertz.
    ///
    /// At fixed `Vdd`, total energy `E(f)` grows sublinearly in `f`, so `EDP(f) = E(f) / f`
    /// is strictly decreasing on `(0, +inf)` and pins `f_edp_opt_hz` to `f_max_hz`.
    pub f_edp_opt_hz: f64,
    /// Energy-Delay Product `E / f` at `f_edp_opt_hz`, joule-seconds.
    pub min_edp_js: f64,
    /// Exact continuous breakeven frequency window against RV32I CMOS at this corner.
    pub breakeven_vs_cmos: BreakevenWindow,
    /// Count of grid points marked `calibrated = true` (zero for all off-pick projections).
    pub calibrated_points: usize,
    /// Evaluated grid points in strictly increasing frequency order.
    pub points: Vec<DvfsPoint>,
}

/// Complete multi-architecture DVFS summary at one thermal/voltage/process corner.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsCornerSummary {
    /// Corner definition.
    pub corner: DvfsCorner,
    /// Effective stage RC time constant used for this corner, seconds.
    pub effective_rc_time_const_s: f64,
    /// Whether this corner matches the exact stage-2 anchor parameters.
    pub is_stage2_anchor_corner: bool,
    /// Dual-rail 2LAL adiabatic sweep summary.
    pub lal2: DvfsCurveSummary,
    /// Quad-rail S2LAL adiabatic sweep summary.
    pub s2lal: DvfsCurveSummary,
    /// Conventional RV32I CMOS reference sweep summary.
    pub cmos: DvfsCurveSummary,
}

impl DvfsCornerSummary {
    /// Retrieve the curve summary for a specific [`DvfsArch`].
    pub const fn curve(&self, arch: DvfsArch) -> &DvfsCurveSummary {
        match arch {
            DvfsArch::Adiabatic2Lal => &self.lal2,
            DvfsArch::AdiabaticS2lal => &self.s2lal,
            DvfsArch::Rv32iCmos => &self.cmos,
        }
    }
}

/// Complete multi-corner DVFS and thermal-corner energy-envelope report.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsSweepReport {
    /// Output JSON schema version string.
    pub schema_version: &'static str,
    /// Global calibration and provenance disclaimer banner.
    pub provenance_banner: String,
    /// Frequency grid configuration evaluated for every corner.
    pub config: DvfsSweepConfig,
    /// Per-corner evaluation summaries in deterministic input order.
    pub corners: Vec<DvfsCornerSummary>,
}
