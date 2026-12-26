//! Verified-kernel DVFS and thermal-corner breakeven report for `recant-baseline`.
//!
//! Evaluates the matched verified reversible kernel suite ([`crate::crossover::KERNELS`] via
//! [`crate::crossover::compare`]) across standard thermal and voltage corners (`Cryo 77 K`,
//! `Room 300 K TT 0.7 V`, `Low-V 300 K TT 0.55 V`, `Hot 358 K FF 0.75 V`) using the exact
//! stage-2 calibrated anchor and DVFS physics model of `recant-energy::dvfs`.
//!
//! All kernel-level DVFS corner sweeps are explicitly tagged `UNCALIBRATED` analytical
//! projections (`[I]`) and make no measured silicon claims.

mod model;
mod render;

use std::fmt;

use crate::codesign::kernel_logical_ops_per_pair;
use crate::crossover::{BATCH, KERNELS, Kernel, Profile, compare};

pub use render::{render_json, render_markdown};

/// Canonical JSON schema version emitted by [`render_json`].
pub const DVFS_REPORT_SCHEMA_VERSION: &str = "1.0.0";

/// Default deterministic PRNG seed passed to [`crate::crossover::compare`].
pub const DEFAULT_SEED: u32 = 2434;

/// Maximum frequency grid samples accepted in a verified-kernel DVFS sweep.
pub const MAX_DVFS_POINTS: usize = 16_384;

const MIN_VDD_V: f64 = 0.20;
const MAX_VDD_V: f64 = 2.00;
const MIN_TEMP_K: f64 = 4.0;
const MAX_TEMP_K: f64 = 500.0;
const MAX_FREQ_HZ: f64 = 1.0e13;
const MAX_TANK_Q: f64 = 1.0e6;

/// Semiconductor manufacturing process corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessCorner {
    /// Typical-Typical nominal silicon corner.
    Tt,
    /// Slow-Slow corner (higher on-resistance, lower subthreshold leakage).
    Ss,
    /// Fast-Fast corner (lower on-resistance, higher subthreshold leakage).
    Ff,
}

impl ProcessCorner {
    /// Canonical lowercase key used in JSON output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Tt => "tt",
            Self::Ss => "ss",
            Self::Ff => "ff",
        }
    }

    /// Uppercase display label used in Markdown tables.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tt => "TT",
            Self::Ss => "SS",
            Self::Ff => "FF",
        }
    }
}

/// Operating thermal, voltage, process, and resonant-tank corner.
#[derive(Debug, Clone, PartialEq)]
pub struct ThermalCorner {
    /// Stable lowercase identifier for JSON output.
    pub id: String,
    /// Human-readable display label for Markdown output.
    pub label: String,
    /// Silicon process corner.
    pub process: ProcessCorner,
    /// Supply / power-clock voltage swing, volts.
    pub vdd_v: f64,
    /// Operating temperature, kelvin.
    pub temperature_k: f64,
    /// Unloaded resonant LC tank quality factor `Q`.
    pub tank_q: f64,
}

impl ThermalCorner {
    /// Cryogenic liquid-nitrogen projection (`77 K`, `TT`, `0.55 V`, `Q = 250`, `[I]`).
    pub fn cryo_77k() -> Self {
        Self {
            id: "cryo_77k".into(),
            label: "Cryo 77 K (TT, 0.55 V, Q=250)".into(),
            process: ProcessCorner::Tt,
            vdd_v: 0.55,
            temperature_k: 77.0,
            tank_q: 250.0,
        }
    }

    /// Room-temperature nominal corner (`300 K`, `TT`, `0.70 V`, `Q = 120`, `[I]`).
    pub fn room_300k_tt() -> Self {
        Self {
            id: "room_300k_tt_0p7v".into(),
            label: "Room 300 K TT 0.7 V (Q=120)".into(),
            process: ProcessCorner::Tt,
            vdd_v: 0.70,
            temperature_k: 300.0,
            tank_q: 120.0,
        }
    }

    /// Low-voltage room-temperature corner (`300 K`, `TT`, `0.55 V`, `Q = 120`, `[I]`).
    pub fn low_v_300k_tt() -> Self {
        Self {
            id: "low_v_300k_tt_0p55v".into(),
            label: "Low-V 300 K TT 0.55 V (Q=120)".into(),
            process: ProcessCorner::Tt,
            vdd_v: 0.55,
            temperature_k: 300.0,
            tank_q: 120.0,
        }
    }

    /// Hot fast-silicon corner (`358.15 K` / `85 C`, `FF`, `0.75 V`, `Q = 100`, `[I]`).
    pub fn hot_358k_ff() -> Self {
        Self {
            id: "hot_358k_ff_0p75v".into(),
            label: "Hot 358 K FF 0.75 V (Q=100)".into(),
            process: ProcessCorner::Ff,
            vdd_v: 0.75,
            temperature_k: 358.15,
            tank_q: 100.0,
        }
    }

    /// Standard four thermal/voltage corners in deterministic report order.
    pub fn standard_corners() -> Vec<Self> {
        vec![
            Self::cryo_77k(),
            Self::room_300k_tt(),
            Self::low_v_300k_tt(),
            Self::hot_358k_ff(),
        ]
    }

    /// Validate finiteness and physical domain bounds of this thermal corner.
    pub fn validate(&self) -> Result<(), DvfsReportError> {
        if !(self.vdd_v.is_finite() && self.temperature_k.is_finite() && self.tank_q.is_finite()) {
            return Err(DvfsReportError::NonFiniteInput);
        }
        if !(MIN_VDD_V..=MAX_VDD_V).contains(&self.vdd_v) {
            return Err(DvfsReportError::InvalidParameter(format!(
                "vdd_v ({}) must lie in [{MIN_VDD_V}, {MAX_VDD_V}] V",
                self.vdd_v
            )));
        }
        if !(MIN_TEMP_K..=MAX_TEMP_K).contains(&self.temperature_k) {
            return Err(DvfsReportError::InvalidParameter(format!(
                "temperature_k ({}) must lie in [{MIN_TEMP_K}, {MAX_TEMP_K}] K",
                self.temperature_k
            )));
        }
        if !(self.tank_q > 0.0 && self.tank_q <= MAX_TANK_Q) {
            return Err(DvfsReportError::InvalidParameter(format!(
                "tank_q ({}) must lie in (0, {MAX_TANK_Q}]",
                self.tank_q
            )));
        }
        Ok(())
    }
}

/// Continuous breakeven frequency window where adiabatic 2LAL beats RV32I CMOS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BreakevenWindow {
    /// Adiabatic 2LAL matches or beats RV32I CMOS across the entire swept frequency range.
    Always,
    /// Adiabatic 2LAL matches or beats RV32I CMOS inside `[f_min_hz, f_max_hz]`.
    Window {
        /// Low-frequency leakage crossover boundary, hertz.
        f_min_hz: f64,
        /// High-frequency non-adiabatic ramp crossover boundary, hertz.
        f_max_hz: f64,
    },
    /// Adiabatic 2LAL exceeds RV32I CMOS across the entire swept frequency range.
    Never,
}

impl BreakevenWindow {
    /// Returns `true` when `freq_hz` lies inside this breakeven window.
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

/// Configuration for verified-kernel DVFS thermal-corner breakeven evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsReportConfig {
    /// Deterministic PRNG seed passed to [`crate::crossover::compare`].
    pub seed: u32,
    /// Minimum swept adiabatic frequency, hertz.
    pub f_min_hz: f64,
    /// Maximum swept adiabatic frequency, hertz.
    pub f_max_hz: f64,
    /// Number of log-spaced grid points used to seed optimization (`>= 2`).
    pub num_points: usize,
    /// Thermal/voltage corners evaluated for every verified kernel.
    pub corners: Vec<ThermalCorner>,
}

impl DvfsReportConfig {
    /// Default deterministic analytical configuration across the four standard thermal corners.
    pub fn default_analytical() -> Self {
        Self {
            seed: DEFAULT_SEED,
            f_min_hz: 1.0,
            f_max_hz: 1.0e10,
            num_points: 101,
            corners: ThermalCorner::standard_corners(),
        }
    }

    /// Validate sweep frequency bounds, grid size, and all configured thermal corners.
    pub fn validate(&self) -> Result<(), DvfsReportError> {
        if !(self.f_min_hz.is_finite() && self.f_max_hz.is_finite()) {
            return Err(DvfsReportError::NonFiniteInput);
        }
        if self.f_min_hz <= 0.0 || self.f_max_hz <= 0.0 || self.f_min_hz >= self.f_max_hz {
            return Err(DvfsReportError::InvalidParameter(format!(
                "invalid frequency sweep [{}, {}]",
                self.f_min_hz, self.f_max_hz
            )));
        }
        if self.f_max_hz > MAX_FREQ_HZ {
            return Err(DvfsReportError::InvalidParameter(format!(
                "f_max_hz ({}) exceeds physical bound ({MAX_FREQ_HZ})",
                self.f_max_hz
            )));
        }
        if self.num_points < 2 || self.num_points > MAX_DVFS_POINTS {
            return Err(DvfsReportError::InvalidParameter(format!(
                "num_points ({}) must lie in 2..={MAX_DVFS_POINTS}",
                self.num_points
            )));
        }
        if self.corners.is_empty() {
            return Err(DvfsReportError::EmptyCorners);
        }
        for corner in &self.corners {
            corner.validate()?;
        }
        Ok(())
    }
}

/// Error returned when verified-kernel DVFS evaluation fails validation or execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DvfsReportError {
    /// A floating-point input was NaN or infinite.
    NonFiniteInput,
    /// A configuration parameter lay outside valid physical bounds.
    InvalidParameter(String),
    /// No thermal corners were configured.
    EmptyCorners,
    /// Underlying verified kernel execution failed.
    KernelFailure(String),
}

impl fmt::Display for DvfsReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteInput => f.write_str("non-finite DVFS report parameter"),
            Self::InvalidParameter(msg) => write!(f, "invalid DVFS report parameter: {msg}"),
            Self::EmptyCorners => f.write_str("DVFS report corner list must not be empty"),
            Self::KernelFailure(msg) => write!(f, "verified kernel execution failed: {msg}"),
        }
    }
}

impl std::error::Error for DvfsReportError {}

/// DVFS optimal operating point and breakeven window for one verified kernel at one corner.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelCornerDvfs {
    /// Stable corner identifier.
    pub corner_id: String,
    /// Human-readable corner label.
    pub corner_label: String,
    /// Process corner (`Tt`, `Ss`, `Ff`).
    pub process: ProcessCorner,
    /// Corner supply voltage, volts.
    pub vdd_v: f64,
    /// Corner operating temperature, kelvin.
    pub temperature_k: f64,
    /// Corner unloaded resonant tank quality factor `Q`.
    pub tank_q: f64,
    /// Effective stage RC time constant at this corner, seconds.
    pub effective_rc_time_const_s: f64,
    /// Voltage/process/temperature-scaled RV32I CMOS clock frequency, hertz.
    pub cmos_clock_hz: f64,
    /// RV32I CMOS energy per logical op for the verified batch at this corner, joules.
    pub cmos_energy_per_op_j: f64,
    /// Refined minimum-energy adiabatic frequency `f_opt`, hertz.
    pub f_opt_hz: f64,
    /// Minimum adiabatic 2LAL energy per logical op at `f_opt_hz`, joules.
    pub min_adiabatic_energy_per_op_j: f64,
    /// Peak energy savings ratio `cmos_energy_per_op_j / min_adiabatic_energy_per_op_j` at `f_opt`.
    pub peak_savings_vs_cmos: f64,
    /// Refined minimum-EDP adiabatic frequency `f_edp_opt >= f_opt`, hertz.
    ///
    /// At fixed `Vdd`, total energy `E(f)` grows sublinearly in `f`, so `EDP` is strictly
    /// decreasing on `(0, +inf)` and pins `f_edp_opt_hz` to `f_max_hz`.
    pub f_edp_opt_hz: f64,
    /// Minimum adiabatic 2LAL Energy-Delay Product per logical op
    /// `E_per_op * ((lal2_cycles / batch_logical_ops) / f)`, joule-seconds.
    pub min_edp_per_op_js: f64,
    /// Exact continuous breakeven frequency window where adiabatic 2LAL beats RV32I CMOS.
    pub breakeven_window: BreakevenWindow,
    /// Always `false` for analytical off-pick kernel DVFS projections.
    pub calibrated: bool,
    /// Provenance tag (`"[I]"`).
    pub provenance_tag: &'static str,
}

/// Verified reversible kernel counts and per-corner DVFS breakeven summaries.
#[derive(Debug, Clone, PartialEq)]
pub struct KernelDvfsSummary {
    /// Verified kernel enum identifier.
    pub kernel: Kernel,
    /// Stable kernel label matching [`crate::crossover::KERNELS`].
    pub label: &'static str,
    /// Exact logical reversible lane/word operations across the verified `BATCH` inputs.
    pub batch_logical_ops: u64,
    /// Verified scalar RV32I instruction cycles for `BATCH` inputs.
    pub rv32i_cycles: u64,
    /// Verified adiabatic 2LAL power-clock cycles for `BATCH` inputs.
    pub lal2_cycles: u64,
    /// Verified issued 2LAL stage equivalents (including scratch cleanup) for `BATCH` inputs.
    pub lal2_stages: u64,
    /// Evaluated DVFS corner summaries in configured corner order.
    pub corners: Vec<KernelCornerDvfs>,
}

/// Complete verified-kernel DVFS and thermal-corner breakeven report.
#[derive(Debug, Clone, PartialEq)]
pub struct DvfsKernelReport {
    /// Output JSON schema version string.
    pub schema_version: &'static str,
    /// Explicit `UNCALIBRATED` analytical `[I]` provenance banner.
    pub provenance_banner: String,
    /// Configuration evaluated.
    pub config: DvfsReportConfig,
    /// Per-kernel verified DVFS reports in [`crate::crossover::KERNELS`] order.
    pub kernels: Vec<KernelDvfsSummary>,
}

/// Evaluate the verified reversible kernel suite across all configured thermal/voltage corners.
pub fn evaluate_dvfs_report(cfg: &DvfsReportConfig) -> Result<DvfsKernelReport, DvfsReportError> {
    cfg.validate()?;
    let profile = Profile {
        rv32i_cycle: 32,
        hold_cycle: 1,
        rc_over_t_milli: 40,
    };
    let mut kernels = Vec::with_capacity(KERNELS.len());
    for (kernel, label) in KERNELS {
        let cmp = compare(kernel, cfg.seed, profile).map_err(DvfsReportError::KernelFailure)?;
        let batch_logical_ops = (BATCH as u64) * kernel_logical_ops_per_pair(kernel);
        let rv32i_cycles = cmp.cycles.rv32i;
        let lal2_cycles = cmp.cycles.lal2.get();
        let lal2_stages = cmp.stages;
        let mut corners = Vec::with_capacity(cfg.corners.len());
        for corner in &cfg.corners {
            corners.push(model::evaluate_kernel_corner(
                corner,
                cfg,
                batch_logical_ops,
                rv32i_cycles,
                lal2_cycles,
                lal2_stages,
            )?);
        }
        kernels.push(KernelDvfsSummary {
            kernel,
            label,
            batch_logical_ops,
            rv32i_cycles,
            lal2_cycles,
            lal2_stages,
            corners,
        });
    }
    Ok(DvfsKernelReport {
        schema_version: DVFS_REPORT_SCHEMA_VERSION,
        provenance_banner: "UNCALIBRATED analytical DVFS and thermal-corner breakeven report [I] across verified reversible kernels (exact forward+inverse verified cycle/stage counts from recant-baseline::crossover; energy curves anchored to the stage-2 10 MHz TT 298.15 K 0.70 V model and scaled analytically across thermal/voltage corners). No measured silicon claims.".into(),
        config: cfg.clone(),
        kernels,
    })
}
