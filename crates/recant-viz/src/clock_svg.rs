//! Deterministic 8-phase S2LAL and 4-phase 2LAL resonant power-clock timing
//! diagram and tank charge-recovery SVG/JSON visualizer backed by `recant-sim`.

mod json;
mod render;
mod tank_panel;
mod validate;

use std::f64::consts::PI;
use std::fmt;

use recant_energy::{CALIBRATED, UNCALIBRATED};
use recant_sim::presets_asap7;
use recant_sim::tank_sweep::{
    ClockWaveform, ResonantClockConfig, ResonantSweepReport, sweep_frequency, sweep_phase_skew,
};
use recant_sim::waveform::{FLAT_TOP_SLOPE_RATIO, flat_top_droop, sine_droop};

pub use json::render_clock_json;
pub use render::{CLOCK_SVG_CSS, render_clock_svg};

/// Canonical JSON schema version for clock timing and tank recovery output.
pub const CLOCK_SVG_JSON_SCHEMA: &str = "recant.viz.clock_timing.v1";

/// Maximum samples per clock cycle accepted by the visualizer.
pub const MAX_CLOCK_SAMPLES: usize = 2_048;

/// Maximum resonant sweep points rendered in the tank overlay panel.
pub const MAX_SWEEP_PLOT_POINTS: usize = 2_048;

/// Adiabatic power-clock protocol family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockProtocol {
    /// Four-phase 2LAL power clock (`phi0`..`phi3`, 4 ticks per cycle).
    Lal2FourPhase,
    /// Eight-phase S2LAL power clock (`phi0`..`phi7`, 8 ticks per cycle).
    S2lalEightPhase,
}

impl ClockProtocol {
    /// Number of phases and ticks in one clock period.
    pub const fn phase_count(self) -> usize {
        match self {
            Self::Lal2FourPhase => 4,
            Self::S2lalEightPhase => 8,
        }
    }

    /// Canonical snake_case protocol token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lal2FourPhase => "2lal_4phase",
            Self::S2lalEightPhase => "s2lal_8phase",
        }
    }

    /// Human-readable protocol title.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lal2FourPhase => "4-Phase 2LAL",
            Self::S2lalEightPhase => "8-Phase S2LAL",
        }
    }

    /// Tick spans `(eval, hold_park, recover, idle)` for reference phase `phi0`.
    pub const fn reference_windows(self) -> [(ClockWindowKind, f64, f64); 4] {
        match self {
            Self::Lal2FourPhase => [
                (ClockWindowKind::Evaluate, 0.0, 1.0),
                (ClockWindowKind::HoldPark, 1.0, 2.0),
                (ClockWindowKind::Recover, 2.0, 3.0),
                (ClockWindowKind::Idle, 3.0, 4.0),
            ],
            Self::S2lalEightPhase => [
                (ClockWindowKind::Evaluate, 0.0, 1.0),
                (ClockWindowKind::HoldPark, 1.0, 4.0),
                (ClockWindowKind::Recover, 4.0, 5.0),
                (ClockWindowKind::Idle, 5.0, 8.0),
            ],
        }
    }
}

/// Power-clock waveform envelope family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockWaveShape {
    /// Piecewise-linear adiabatic trapezoidal clock with flat retention plateau.
    Trapezoidal,
    /// Single-tone sinusoidal resonant power clock `0.5 * (1 + sin(theta))`.
    Sinusoidal,
    /// First plus third harmonic flat-top resonant clock (`recant_sim::waveform::flat_top`).
    FlatTopHarmonic,
}

impl ClockWaveShape {
    /// Canonical snake_case shape token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trapezoidal => "trapezoidal",
            Self::Sinusoidal => "sinusoidal",
            Self::FlatTopHarmonic => "flat_top_harmonic",
        }
    }

    /// Human-readable waveform description.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Trapezoidal => "Trapezoidal",
            Self::Sinusoidal => "Sinusoidal",
            Self::FlatTopHarmonic => "Flat-Top (1st+3rd Harmonic)",
        }
    }

    /// Corresponding `recant_sim::tank_sweep::ClockWaveform`.
    pub const fn sim_waveform(self) -> ClockWaveform {
        match self {
            Self::Sinusoidal => ClockWaveform::Sine,
            Self::Trapezoidal | Self::FlatTopHarmonic => ClockWaveform::FlatTop,
        }
    }
}

/// Operating interval classification within one power-clock phase period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockWindowKind {
    /// Adiabatic ramp-up evaluation window.
    Evaluate,
    /// Peak hold / park-at-peak charge retention window.
    HoldPark,
    /// Adiabatic ramp-down charge recovery window.
    Recover,
    /// Low idle / null wait window.
    Idle,
}

impl ClockWindowKind {
    /// Canonical JSON key for this window kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Evaluate => "eval",
            Self::HoldPark => "hold_park",
            Self::Recover => "recover",
            Self::Idle => "idle",
        }
    }

    /// Short uppercase banner label printed over the highlighted window.
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Evaluate => "EVAL",
            Self::HoldPark => "HOLD / PARK",
            Self::Recover => "RECOVER",
            Self::Idle => "IDLE",
        }
    }

    /// CSS class for shaded timing-diagram bands.
    pub const fn css_class(self) -> &'static str {
        match self {
            Self::Evaluate => "win-eval",
            Self::HoldPark => "win-hold",
            Self::Recover => "win-recover",
            Self::Idle => "win-idle",
        }
    }
}

/// Highlighted operating window on the timing diagram timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockWindow {
    /// Phase index (`0` for reference phase `phi0`).
    pub phase: usize,
    /// Window operating mode.
    pub kind: ClockWindowKind,
    /// Start time in ticks.
    pub tick_start: f64,
    /// End time in ticks.
    pub tick_end: f64,
}

/// Explicit calibration provenance matching `recant-sim` and `recant-energy` discipline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockProvenance {
    /// Uncalibrated analytical model output (`[UNCALIBRATED / ANALYTICAL]`).
    UncalibratedAnalytical {
        /// Citation or preset source string.
        source: String,
    },
    /// Gate-closed SPICE-calibrated output (`[CALIBRATED]`).
    Calibrated {
        /// Citation or calibration pick identifier.
        source: String,
    },
}

impl ClockProvenance {
    /// Banner tag string matching `recant-energy` provenance words.
    pub fn banner_tag(&self) -> String {
        match self {
            Self::UncalibratedAnalytical { .. } => format!("[{UNCALIBRATED} / ANALYTICAL]"),
            Self::Calibrated { .. } => format!("[{CALIBRATED}]"),
        }
    }

    /// Source note text.
    pub fn source(&self) -> &str {
        match self {
            Self::UncalibratedAnalytical { source } | Self::Calibrated { source } => source,
        }
    }

    /// True when calibrated.
    pub fn is_calibrated(&self) -> bool {
        matches!(self, Self::Calibrated { .. })
    }
}

/// Complete specification for rendering a resonant power-clock timing & tank overlay diagram.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockDiagramSpec {
    /// Diagram title.
    pub title: String,
    /// 4-phase 2LAL or 8-phase S2LAL protocol.
    pub protocol: ClockProtocol,
    /// Trapezoidal, sinusoidal, or flat-top harmonic envelope.
    pub shape: ClockWaveShape,
    /// Fraction of each transition tick held flat after a trapezoidal ramp (`[0.0, 0.9]`).
    pub flat_fraction: f64,
    /// Samples per full clock cycle (`1..=MAX_CLOCK_SAMPLES`).
    pub samples_per_cycle: usize,
    /// Resonant RLC tank configuration used for the overlay.
    pub config: ResonantClockConfig,
    /// Real `recant-sim::tank_sweep` evaluation report overlaid below the timing diagram.
    pub sweep: ResonantSweepReport,
    /// Calibration provenance banner classification.
    pub provenance: ClockProvenance,
}

/// Typed validation error returned when clock visualizer inputs are invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockSvgError {
    /// Title or provenance source was empty.
    EmptyLabel(&'static str),
    /// Sample count was zero or exceeded `MAX_CLOCK_SAMPLES`.
    InvalidSampleCount(usize),
    /// Trapezoidal `flat_fraction` was non-finite or outside `[0.0, 0.9]`.
    InvalidFlatFraction,
    /// Sweep report had zero points or exceeded `MAX_SWEEP_PLOT_POINTS`.
    InvalidSweepLength(usize),
    /// A numeric parameter or sweep datum was non-finite or physically invalid.
    NonFiniteOrInvalidMetric(String),
}

impl fmt::Display for ClockSvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyLabel(field) => write!(f, "clock diagram {field} must not be empty"),
            Self::InvalidSampleCount(n) => {
                write!(
                    f,
                    "samples_per_cycle {n} must be in 1..={MAX_CLOCK_SAMPLES}"
                )
            }
            Self::InvalidFlatFraction => {
                f.write_str("flat_fraction must be finite and in [0.0, 0.9]")
            }
            Self::InvalidSweepLength(n) => {
                write!(
                    f,
                    "tank sweep point count {n} must be in 1..={MAX_SWEEP_PLOT_POINTS}"
                )
            }
            Self::NonFiniteOrInvalidMetric(msg) => write!(f, "invalid clock metric: {msg}"),
        }
    }
}

impl std::error::Error for ClockSvgError {}

/// Sampled waveform timeline for one power-clock phase.
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseSeries {
    /// Zero-based phase index (`0..phase_count`).
    pub index: usize,
    /// Phase rail label (`phi0`..`phi7`).
    pub name: String,
    /// Normalized voltage samples `V / Vdd` in `[0.0, 1.0]` (`samples_per_cycle + 1` points).
    pub normalized: Vec<f64>,
    /// Physical voltage samples in volts (`V = normalized * Vdd`).
    pub volts: Vec<f64>,
}

/// Evaluated timeline and summary bundle backing both SVG and JSON output.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockTimelineData {
    /// Source specification.
    pub spec: ClockDiagramSpec,
    /// Highlighted reference-phase operating windows.
    pub windows: Vec<ClockWindow>,
    /// Sampled tick coordinates (`0.0..=phase_count`).
    pub ticks: Vec<f64>,
    /// Sampled phase series (`phi0`..).
    pub phases: Vec<PhaseSeries>,
    /// Reference peak droop at 5-degree phase offset from `recant_sim::waveform`
    /// (`Trapezoidal` uses the flat-top tank proxy `flat_top_droop`).
    pub reference_droop_5deg: f64,
    /// Waveform mean-square slope penalty relative to pure sine (`1.0` or `45/32`;
    /// `Trapezoidal` uses the flat-top tank proxy `FLAT_TOP_SLOPE_RATIO`).
    pub slope_ratio: f64,
}

/// Combined standalone SVG and canonical JSON export for a clock timing diagram.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockDiagramBundle {
    /// Evaluated timeline data.
    pub timeline: ClockTimelineData,
    /// Deterministic standalone SVG timing & tank-recovery diagram.
    pub svg: String,
    /// Deterministic RFC 8259 JSON timeline summary.
    pub json: String,
}

impl ClockDiagramSpec {
    /// Preset: 8-phase S2LAL ASAP7 resonant clock diagram backed by `recant-sim` frequency sweep.
    pub fn s2lal_8phase_asap7(
        nominal_freq_hz: f64,
        shape: ClockWaveShape,
    ) -> Result<Self, ClockSvgError> {
        let mut config = ResonantClockConfig::s2lal_asap7_nominal(nominal_freq_hz);
        config.vdd_v = presets_asap7::NOM_VOLTAGE_V;
        config.waveform = shape.sim_waveform();
        config
            .validate()
            .map_err(|e| ClockSvgError::NonFiniteOrInvalidMetric(e.to_string()))?;
        let freqs: Vec<f64> = (-6..=6)
            .map(|k| nominal_freq_hz * (1.0 + 0.015 * k as f64))
            .collect();
        let sweep = sweep_frequency(&config, &freqs, 0.0, 0.0)
            .map_err(|e| ClockSvgError::NonFiniteOrInvalidMetric(e.to_string()))?;
        Ok(Self {
            title: format!(
                "8-Phase S2LAL Resonant Power Clock ({:.1} MHz, ASAP7)",
                nominal_freq_hz * 1e-6
            ),
            protocol: ClockProtocol::S2lalEightPhase,
            shape,
            flat_fraction: 0.25,
            samples_per_cycle: 64,
            config,
            sweep,
            provenance: ClockProvenance::UncalibratedAnalytical {
                source: format!(
                    "recant-sim::tank_sweep + presets_asap7 (Vdd={:.2}V, Cin={:.3}fF)",
                    presets_asap7::NOM_VOLTAGE_V,
                    presets_asap7::INVX1_INPUT_F * 1e15
                ),
            },
        })
    }

    /// Preset: 4-phase 2LAL ASAP7 resonant clock diagram backed by `recant-sim` phase-skew sweep.
    pub fn lal2_4phase_asap7(
        nominal_freq_hz: f64,
        shape: ClockWaveShape,
    ) -> Result<Self, ClockSvgError> {
        let mut config = ResonantClockConfig::s2lal_asap7_nominal(nominal_freq_hz);
        config.vdd_v = presets_asap7::NOM_VOLTAGE_V;
        config.waveform = shape.sim_waveform();
        config
            .validate()
            .map_err(|e| ClockSvgError::NonFiniteOrInvalidMetric(e.to_string()))?;
        let skews: Vec<f64> = (0..=12).map(|k| k as f64 * (PI / 36.0)).collect();
        let sweep = sweep_phase_skew(&config, nominal_freq_hz, &skews, 0.0)
            .map_err(|e| ClockSvgError::NonFiniteOrInvalidMetric(e.to_string()))?;
        Ok(Self {
            title: format!(
                "4-Phase 2LAL Resonant Power Clock ({:.1} MHz, ASAP7)",
                nominal_freq_hz * 1e-6
            ),
            protocol: ClockProtocol::Lal2FourPhase,
            shape,
            flat_fraction: 0.25,
            samples_per_cycle: 64,
            config,
            sweep,
            provenance: ClockProvenance::UncalibratedAnalytical {
                source: format!(
                    "recant-sim::tank_sweep + presets_asap7 (Vdd={:.2}V, Pleak={:.1}pW)",
                    presets_asap7::NOM_VOLTAGE_V,
                    presets_asap7::INVX1_LEAKAGE_W * 1e12
                ),
            },
        })
    }

    /// Validate every numeric bound, finiteness invariant, and provenance label fail-closed.
    pub fn validate(&self) -> Result<(), ClockSvgError> {
        validate::validate_spec(self)
    }
}

impl ClockTimelineData {
    /// Validate spec, sampled ticks, operating windows, and phase voltages fail-closed.
    pub fn validate(&self) -> Result<(), ClockSvgError> {
        validate::validate_timeline(self)
    }
}

/// Evaluate all phase waveforms, operating windows, and tank metrics for `spec`.
pub fn build_clock_timeline(spec: &ClockDiagramSpec) -> Result<ClockTimelineData, ClockSvgError> {
    spec.validate()?;
    let count = spec.protocol.phase_count();
    let period = count as f64;
    let n = spec.samples_per_cycle;
    let ticks: Vec<f64> = (0..=n).map(|j| j as f64 * period / n as f64).collect();
    let windows = spec
        .protocol
        .reference_windows()
        .into_iter()
        .map(|(kind, tick_start, tick_end)| ClockWindow {
            phase: 0,
            kind,
            tick_start,
            tick_end,
        })
        .collect();
    let phases = (0..count)
        .map(|i| {
            let normalized: Vec<f64> = ticks
                .iter()
                .map(|&t| {
                    validate::eval_phase_norm(spec.protocol, spec.shape, spec.flat_fraction, i, t)
                })
                .collect();
            let volts = normalized.iter().map(|&v| v * spec.config.vdd_v).collect();
            PhaseSeries {
                index: i,
                name: format!("phi{i}"),
                normalized,
                volts,
            }
        })
        .collect();
    let delta_5deg = 5.0 * PI / 180.0;
    let (reference_droop_5deg, slope_ratio) = match spec.shape {
        ClockWaveShape::Sinusoidal => (sine_droop(delta_5deg), 1.0),
        ClockWaveShape::Trapezoidal | ClockWaveShape::FlatTopHarmonic => {
            (flat_top_droop(delta_5deg), FLAT_TOP_SLOPE_RATIO)
        }
    };
    Ok(ClockTimelineData {
        spec: spec.clone(),
        windows,
        ticks,
        phases,
        reference_droop_5deg,
        slope_ratio,
    })
}

/// Build the timeline, standalone SVG, and canonical JSON summary in one pass.
pub fn render_clock_bundle(spec: &ClockDiagramSpec) -> Result<ClockDiagramBundle, ClockSvgError> {
    let timeline = build_clock_timeline(spec)?;
    let svg = render_clock_svg(&timeline)?;
    let json = render_clock_json(&timeline)?;
    Ok(ClockDiagramBundle {
        timeline,
        svg,
        json,
    })
}
