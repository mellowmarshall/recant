//! Post-layout `ngspice 45.2` schedule-comparison signoff harness for 4-phase
//! 2LAL and 8-phase S2LAL resonant clock and phase-load verification (#2506).
//!
//! Separates fast analytical `[I] UNCALIBRATED` estimates ([`analytical`]) from
//! live `[S] SPICE-SIMULATED (ngspice 45.2)` transient measurements
//! ([`runner`], [`parse`]), emits structurally validated deterministic decks
//! ([`deck`], [`deck_validate`]), and exports canonical RFC 8259 JSON and
//! Markdown signoff reports ([`report`], [`report_md`]).

pub mod analytical;
pub mod benchmarks;
pub mod deck;
pub mod deck_validate;
pub mod model;
pub mod parse;
pub mod report;
pub mod report_md;
pub mod runner;

use std::fmt;

pub use analytical::{AnalyticalMetrics, analyze_candidate};
pub use benchmarks::{
    canonical_benchmarks, fft8_q15_butterfly_2lal, fft8_q15_butterfly_s2lal,
    multi_island_hybrid_bond, ripple_carry_adder_2lal,
};
pub use deck::{EmittedDeck, emit_deck};
pub use deck_validate::{DeckSummary, validate_deck};
pub use model::{
    ClockFamily, HTreeSpec, HybridBondBridgeSpec, ResonantTankSpec, ScheduleCandidate,
    ScheduleKind, SignoffBenchmark,
};
pub use parse::{SpiceMetrics, parse_spice_measurements};
pub use report::suite_to_json;
pub use report_md::suite_to_markdown;
pub use runner::{
    BenchmarkSignoffReport, CandidateSignoff, RankingAgreement, SpiceTools, SuiteSignoffReport,
    locate_ngspice, locate_ngspice_in, run_benchmark_analytical, run_benchmark_spice,
    run_suite_analytical, run_suite_spice,
};

/// Canonical RFC 8259 JSON schema version for schedule signoff reports.
pub const SCHEMA_VERSION: &str = "1.0.0";

/// Provenance tag attached to analytical Elmore and resonant tank estimates.
pub const ANALYTICAL_PROVENANCE: &str = "[I] UNCALIBRATED";

/// Provenance tag attached to live `ngspice 45.2` transient measurements.
pub const SPICE_PROVENANCE: &str = "[S] SPICE-SIMULATED (ngspice 45.2)";

/// Maximum distributed RC pi-ladder stages permitted per H-tree phase.
pub const MAX_HTREE_STAGES: usize = 16;

/// Maximum transient simulation cycles permitted per signoff deck.
pub const MAX_SIM_CYCLES: usize = 256;

/// Maximum transient time steps per clock cycle permitted per signoff deck.
pub const MAX_STEPS_PER_CYCLE: usize = 2048;

/// Hard upper bound on total transient time steps (`sim_cycles * steps_per_cycle`).
pub const MAX_TOTAL_SIM_STEPS: usize = 131_072;

/// Maximum schedule candidates allowed in a single benchmark comparison.
pub const MAX_CANDIDATES: usize = 32;

/// Fail-closed error taxonomy for post-layout schedule signoff.
#[derive(Debug, Clone, PartialEq)]
pub enum SignoffError {
    /// A physical, timing, or configuration parameter was non-finite or out of range.
    InvalidParameter {
        /// Offending field name.
        field: &'static str,
        /// Human-readable validation detail.
        detail: String,
    },
    /// Phase-load vector length did not match the clock family phase count.
    PhaseCountMismatch {
        /// Island label (`"primary"` or `"secondary"`).
        island: &'static str,
        /// Expected number of phases (`4` for 2LAL, `8` for S2LAL).
        expected: usize,
        /// Observed length of `c_phase_f`.
        actual: usize,
    },
    /// Benchmark contained zero schedule candidates.
    EmptySchedule,
    /// Benchmark exceeded [`MAX_CANDIDATES`].
    TooManyCandidates {
        /// Supplied candidate count.
        count: usize,
        /// Allowed maximum.
        max: usize,
    },
    /// Two candidates shared the same name.
    DuplicateCandidate(String),
    /// A phase switching load capacitance was negative or non-finite.
    NegativePhaseLoad {
        /// Candidate name.
        candidate: String,
        /// Zero-based phase index.
        phase: usize,
        /// Invalid capacitance value in farads.
        value: f64,
    },
    /// Sum of phase switching loads on an island was zero.
    ZeroTotalPhaseLoad {
        /// Candidate name.
        candidate: String,
    },
    /// Emitted or supplied SPICE deck failed structural integrity validation.
    DeckValidation(String),
    /// Required `ngspice` binary could not be located.
    ToolUnavailable(String),
    /// Live `ngspice` execution failed, timed out, or failed to converge.
    SimulationFailed {
        /// Candidate name.
        candidate: String,
        /// Subprocess or solver diagnostic.
        detail: String,
    },
    /// Expected `.meas` telemetry key was missing from `ngspice` output.
    MissingMeasurement {
        /// Candidate name.
        candidate: String,
        /// Missing measurement identifier.
        metric: String,
    },
    /// Measured or derived SPICE value was non-finite or physically invalid.
    NonFiniteMeasurement {
        /// Candidate name.
        candidate: String,
        /// Offending metric identifier.
        metric: String,
    },
}

impl fmt::Display for SignoffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParameter { field, detail } => {
                write!(f, "invalid parameter `{field}`: {detail}")
            }
            Self::PhaseCountMismatch {
                island,
                expected,
                actual,
            } => write!(
                f,
                "{island} island phase count mismatch: expected {expected}, got {actual}"
            ),
            Self::EmptySchedule => write!(f, "benchmark schedule candidate list is empty"),
            Self::TooManyCandidates { count, max } => {
                write!(f, "benchmark has {count} candidates, exceeding limit {max}")
            }
            Self::DuplicateCandidate(name) => write!(f, "duplicate schedule candidate `{name}`"),
            Self::NegativePhaseLoad {
                candidate,
                phase,
                value,
            } => write!(
                f,
                "candidate `{candidate}` phase {phase} has invalid load capacitance {value}"
            ),
            Self::ZeroTotalPhaseLoad { candidate } => {
                write!(
                    f,
                    "candidate `{candidate}` has zero total phase switching capacitance"
                )
            }
            Self::DeckValidation(msg) => write!(f, "SPICE deck validation failed: {msg}"),
            Self::ToolUnavailable(msg) => write!(f, "ngspice tool unavailable: {msg}"),
            Self::SimulationFailed { candidate, detail } => {
                write!(f, "ngspice simulation failed for `{candidate}`: {detail}")
            }
            Self::MissingMeasurement { candidate, metric } => {
                write!(
                    f,
                    "missing ngspice measurement `{metric}` for `{candidate}`"
                )
            }
            Self::NonFiniteMeasurement { candidate, metric } => {
                write!(
                    f,
                    "non-finite or invalid ngspice measurement `{metric}` for `{candidate}`"
                )
            }
        }
    }
}

impl std::error::Error for SignoffError {}
