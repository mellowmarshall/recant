//! Unified multi-architecture Pareto frontier and pairwise breakeven engine.
//!
//! Compares Adiabatic 2LAL/S2LAL CMOS, Photonic Clements MZI (`ThermoOpticSi` and
//! `ElectroOpticLiNbO3`), and Conventional RV32I CMOS across four operating regimes.
//! Every figure carries explicit provenance (`[S]`, `[SIM on I]`, or `[I]`) and
//! calibration state (`CALIBRATED` only at the stage-2 10 MHz TT 25 °C gate-closed
//! pick; every photonic, off-pick, and cryogenic figure is explicitly `UNCALIBRATED`
//! analytical `[I]` and never claims measured silicon numbers).

mod breakeven;
mod models;
mod regimes;

use std::cmp::Ordering;
use std::fmt;

use recant_sim::optical_budget::OpticalBudgetError;
use recant_sim::tank_sweep::ResonantSweepError;

pub use breakeven::{
    adiabatic_vs_cmos_tank_q_breakeven, photonic_amortized_batch_breakeven,
    photonic_vs_adiabatic_max_depth, photonic_vs_adiabatic_symbol_rate_breakeven,
};
pub use regimes::{evaluate_all_regimes, evaluate_regime};

/// JSON schema version emitted by [`crate::pareto_render`].
pub const PARETO_SCHEMA_VERSION: &str = "1.0.0";

/// Hardware architecture families evaluated by the unified Pareto co-design engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Architecture {
    /// Dual-rail 2LAL adiabatic CMOS driven by a resonant power-clock tank.
    Adiabatic2Lal,
    /// Quad-rail S2LAL adiabatic CMOS driven by a resonant power-clock tank.
    AdiabaticS2lal,
    /// Silicon-photonics Clements MZI mesh with thermo-optic phase shifters `[I]`.
    PhotonicClementsSi,
    /// Thin-film lithium niobate Clements MZI mesh with electro-optic Pockels phase shifters `[I]`.
    PhotonicClementsLn,
    /// Conventional irreversible RV32I CMOS reference (Baseline A PicoRV32 post-route simulation).
    Rv32iCmos,
}

impl Architecture {
    /// Canonical lowercase key used in JSON and CLI output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Adiabatic2Lal => "adiabatic_2lal",
            Self::AdiabaticS2lal => "adiabatic_s2lal",
            Self::PhotonicClementsSi => "photonic_clements_si",
            Self::PhotonicClementsLn => "photonic_clements_ln",
            Self::Rv32iCmos => "rv32i_cmos",
        }
    }

    /// Human-readable label for Markdown tables.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Adiabatic2Lal => "Adiabatic 2LAL",
            Self::AdiabaticS2lal => "Adiabatic S2LAL",
            Self::PhotonicClementsSi => "Photonic Clements (Si)",
            Self::PhotonicClementsLn => "Photonic Clements (LiNbO3)",
            Self::Rv32iCmos => "RV32I CMOS",
        }
    }

    /// Deterministic tie-breaking rank for canonical ordering.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Adiabatic2Lal => 0,
            Self::AdiabaticS2lal => 1,
            Self::PhotonicClementsLn => 2,
            Self::PhotonicClementsSi => 3,
            Self::Rv32iCmos => 4,
        }
    }
}

/// Deterministic physical operating regimes for multi-architecture evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatingRegime {
    /// Ultra-low-power edge envelope with slow ramps maximizing adiabatic charge recovery.
    EdgeMicroWatt,
    /// 300 K room-temperature general-purpose operating envelope.
    RoomTempBalanced,
    /// 77 K cryogenic analytical projection (`[I]`, `UNCALIBRATED`, reduced leakage and ESR).
    Cryo77K,
    /// GHz-rate linear-reversible unitary transform regime favoring photonic optical throughput.
    HighThroughputOptical,
}

impl OperatingRegime {
    /// All supported operating regimes in deterministic report order.
    pub const ALL: [OperatingRegime; 4] = [
        Self::EdgeMicroWatt,
        Self::RoomTempBalanced,
        Self::Cryo77K,
        Self::HighThroughputOptical,
    ];

    /// Canonical lowercase identifier.
    pub const fn key(self) -> &'static str {
        match self {
            Self::EdgeMicroWatt => "edge_microwatt",
            Self::RoomTempBalanced => "room_temp_balanced",
            Self::Cryo77K => "cryo_77k",
            Self::HighThroughputOptical => "high_throughput_optical",
        }
    }

    /// Human-readable title.
    pub const fn label(self) -> &'static str {
        match self {
            Self::EdgeMicroWatt => "Edge MicroWatt (300 K, <=100 uW budget)",
            Self::RoomTempBalanced => "RoomTemp Balanced (300 K)",
            Self::Cryo77K => "Cryo 77 K [I] (Analytical Projection)",
            Self::HighThroughputOptical => "High-Throughput Optical (GHz Unitary)",
        }
    }

    /// Parse CLI regime selector (`edge`, `room`, `cryo77k`, `optical`).
    pub fn parse_cli(name: &str) -> Option<Self> {
        match name {
            "edge" | "edge_microwatt" => Some(Self::EdgeMicroWatt),
            "room" | "room_temp_balanced" => Some(Self::RoomTempBalanced),
            "cryo" | "cryo77k" | "cryo_77k" => Some(Self::Cryo77K),
            "optical" | "high_throughput_optical" => Some(Self::HighThroughputOptical),
            _ => None,
        }
    }
}

/// Objective projection used for exact Pareto dominance filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParetoObjective {
    /// 2D Pareto frontier: minimize `energy_per_op_j` and `latency_s`.
    EnergyLatency2D,
    /// 3D Pareto frontier: minimize `energy_per_op_j`, minimize `latency_s`, maximize `fidelity`.
    EnergyLatencyFidelity3D,
    /// 3D Pareto frontier: minimize `energy_per_op_j`, minimize `latency_s`, minimize `area_proxy_mm2`.
    EnergyLatencyArea3D,
}

/// Error returned when Pareto candidates, optical inputs, or breakeven queries are invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParetoError {
    /// A numeric field was NaN, infinite, or outside its valid physical domain.
    InvalidPoint(String),
    /// An empty candidate slice was supplied where at least one point is required.
    EmptyCandidates,
    /// Underlying optical link budget validation failed.
    Optical(OpticalBudgetError),
    /// Underlying resonant tank sweep validation failed.
    Tank(ResonantSweepError),
    /// Internal table or calibration lookup failed.
    Model(String),
}

impl From<OpticalBudgetError> for ParetoError {
    fn from(err: OpticalBudgetError) -> Self {
        Self::Optical(err)
    }
}

impl From<ResonantSweepError> for ParetoError {
    fn from(err: ResonantSweepError) -> Self {
        Self::Tank(err)
    }
}

impl fmt::Display for ParetoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPoint(msg) => write!(f, "invalid Pareto candidate: {msg}"),
            Self::EmptyCandidates => f.write_str("Pareto candidate list must not be empty"),
            Self::Optical(err) => write!(f, "optical budget error: {err}"),
            Self::Tank(err) => write!(f, "resonant tank error: {err}"),
            Self::Model(msg) => write!(f, "energy model error: {msg}"),
        }
    }
}

impl std::error::Error for ParetoError {}

/// Single evaluated design point in SI base units with explicit provenance metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct ParetoPoint {
    /// Deterministic unique identifier within a regime.
    pub id: String,
    /// Hardware architecture family.
    pub architecture: Architecture,
    /// Operating regime under which this point was evaluated.
    pub regime: OperatingRegime,
    /// Descriptive label of the configuration (clock, Q, or mesh dimensions).
    pub label: String,
    /// Operating clock or optical symbol rate, hertz.
    pub frequency_hz: f64,
    /// Effective electrical energy per operation, joules.
    pub energy_per_op_j: f64,
    /// Operation or pass latency, seconds.
    pub latency_s: f64,
    /// Total electrical power draw, watts.
    pub power_w: f64,
    /// End-to-end logical/unitary fidelity in `[0.0, 1.0]` (`1.0` for deterministic digital CMOS/2LAL).
    pub fidelity: f64,
    /// Die area proxy, square millimeters.
    pub area_proxy_mm2: f64,
    /// Whether this figure meets the closed stage-2 simulation gate (`false` for all analytical `[I]` models).
    pub calibrated: bool,
    /// Provenance tag following `recant-energy` discipline (`[S]`, `[SIM on I]`, or `[I]`).
    pub provenance_tag: &'static str,
    /// Explicit calibration and model-boundary explanation.
    pub provenance_note: String,
}

impl ParetoPoint {
    /// Validate finiteness and physical domain of every objective metric.
    pub fn validate(&self) -> Result<(), ParetoError> {
        let check_pos = |v: f64, name: &str| {
            if v.is_finite() && v > 0.0 {
                Ok(())
            } else {
                Err(ParetoError::InvalidPoint(format!(
                    "{}: {name} must be finite and > 0 (got {v})",
                    self.id
                )))
            }
        };
        check_pos(self.frequency_hz, "frequency_hz")?;
        check_pos(self.energy_per_op_j, "energy_per_op_j")?;
        check_pos(self.latency_s, "latency_s")?;
        check_pos(self.power_w, "power_w")?;
        check_pos(self.area_proxy_mm2, "area_proxy_mm2")?;
        if !(self.fidelity.is_finite() && (0.0..=1.0).contains(&self.fidelity)) {
            return Err(ParetoError::InvalidPoint(format!(
                "{}: fidelity must lie in [0.0, 1.0] (got {})",
                self.id, self.fidelity
            )));
        }
        Ok(())
    }
}

/// Closed-form or bisected pairwise breakeven status.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BreakevenValue {
    /// Candidate already matches or beats the reference over the entire valid domain.
    Always,
    /// Crossover occurs at this finite threshold value.
    At(f64),
    /// Candidate beats the reference only inside a closed interval `[low, high]`.
    Band {
        /// Lower breakeven bound.
        low: f64,
        /// Upper breakeven bound.
        high: f64,
    },
    /// Candidate cannot match the reference over the valid physical domain.
    Never,
}

/// Documented pairwise architectural breakeven crossing.
#[derive(Debug, Clone, PartialEq)]
pub struct PairwiseBreakeven {
    /// Stable identifier for this breakeven query.
    pub name: String,
    /// Architecture crossing into advantage.
    pub challenger: Architecture,
    /// Reference architecture compared against.
    pub reference: Architecture,
    /// Physical parameter swept or solved (e.g., `tank_q`, `f_sym_hz`, `optical_depth`, `batch_size`).
    pub parameter: &'static str,
    /// Unit of `value` (`Hz`, `dimensionless`, `stages`, `symbols`).
    pub unit: &'static str,
    /// Solved crossover threshold or band.
    pub value: BreakevenValue,
    /// Provenance tag (`[I]` or `[SIM on I]`).
    pub provenance_tag: &'static str,
    /// Concise physical interpretation.
    pub note: String,
}

/// Complete Pareto and breakeven summary for one operating regime.
#[derive(Debug, Clone, PartialEq)]
pub struct RegimeReport {
    /// Operating regime evaluated.
    pub regime: OperatingRegime,
    /// All validated candidate points in canonical order.
    pub candidates: Vec<ParetoPoint>,
    /// Exact 2D Pareto frontier (`energy_per_op_j`, `latency_s`).
    pub frontier_2d: Vec<ParetoPoint>,
    /// Exact 3D Pareto frontier (`energy_per_op_j`, `latency_s`, `fidelity`).
    pub frontier_3d_fidelity: Vec<ParetoPoint>,
    /// Exact 3D Pareto frontier (`energy_per_op_j`, `latency_s`, `area_proxy_mm2`).
    pub frontier_3d_area: Vec<ParetoPoint>,
    /// Pairwise breakeven points computed for this regime.
    pub breakevens: Vec<PairwiseBreakeven>,
}

/// Unified multi-regime Pareto co-design report across all four operating regimes.
#[derive(Debug, Clone, PartialEq)]
pub struct ParetoReport {
    /// Output schema version string.
    pub schema_version: &'static str,
    /// Global provenance and calibration disclaimer banner.
    pub provenance_banner: String,
    /// Per-regime evaluations in deterministic order.
    pub regimes: Vec<RegimeReport>,
    /// Global 2D Pareto frontier pooled across all regimes.
    pub global_frontier_2d: Vec<ParetoPoint>,
    /// Global 3D fidelity Pareto frontier pooled across all regimes.
    pub global_frontier_3d_fidelity: Vec<ParetoPoint>,
    /// Global 3D area Pareto frontier pooled across all regimes.
    pub global_frontier_3d_area: Vec<ParetoPoint>,
}

fn norm_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// Exact strict Pareto dominance predicate over finite validated points.
///
/// Point `a` dominates `b` iff `a` is at least as good as `b` on every active objective
/// and strictly better on at least one objective.
pub fn dominates(a: &ParetoPoint, b: &ParetoPoint, objective: ParetoObjective) -> bool {
    let ae = norm_zero(a.energy_per_op_j);
    let be = norm_zero(b.energy_per_op_j);
    let al = norm_zero(a.latency_s);
    let bl = norm_zero(b.latency_s);
    match objective {
        ParetoObjective::EnergyLatency2D => ae <= be && al <= bl && (ae < be || al < bl),
        ParetoObjective::EnergyLatencyFidelity3D => {
            let af = norm_zero(a.fidelity);
            let bf = norm_zero(b.fidelity);
            ae <= be && al <= bl && af >= bf && (ae < be || al < bl || af > bf)
        }
        ParetoObjective::EnergyLatencyArea3D => {
            let aa = norm_zero(a.area_proxy_mm2);
            let ba = norm_zero(b.area_proxy_mm2);
            ae <= be && al <= bl && aa <= ba && (ae < be || al < bl || aa < ba)
        }
    }
}

/// Canonical deterministic total order over validated [`ParetoPoint`] values.
pub fn canonical_point_cmp(a: &ParetoPoint, b: &ParetoPoint) -> Ordering {
    norm_zero(a.energy_per_op_j)
        .total_cmp(&norm_zero(b.energy_per_op_j))
        .then_with(|| norm_zero(a.latency_s).total_cmp(&norm_zero(b.latency_s)))
        .then_with(|| norm_zero(b.fidelity).total_cmp(&norm_zero(a.fidelity)))
        .then_with(|| norm_zero(a.area_proxy_mm2).total_cmp(&norm_zero(b.area_proxy_mm2)))
        .then_with(|| a.architecture.rank().cmp(&b.architecture.rank()))
        .then_with(|| a.regime.key().cmp(b.regime.key()))
        .then_with(|| a.id.cmp(&b.id))
}

/// Compute the exact non-dominated Pareto frontier in deterministic canonical order.
pub fn pareto_frontier(
    points: &[ParetoPoint],
    objective: ParetoObjective,
) -> Result<Vec<ParetoPoint>, ParetoError> {
    if points.is_empty() {
        return Err(ParetoError::EmptyCandidates);
    }
    for pt in points {
        pt.validate()?;
    }
    let mut ordered = points.to_vec();
    ordered.sort_by(canonical_point_cmp);
    let mut frontier = Vec::with_capacity(ordered.len());
    for (idx, cand) in ordered.iter().enumerate() {
        let dominated = ordered
            .iter()
            .enumerate()
            .any(|(j, other)| j != idx && dominates(other, cand, objective));
        if !dominated {
            frontier.push(cand.clone());
        }
    }
    Ok(frontier)
}
