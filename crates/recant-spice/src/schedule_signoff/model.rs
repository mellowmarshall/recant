//! Post-layout schedule-variant electrical model types and fail-closed validation.

use std::collections::BTreeSet;
use std::f64::consts::PI;

use super::{
    MAX_CANDIDATES, MAX_HTREE_STAGES, MAX_SIM_CYCLES, MAX_STEPS_PER_CYCLE, MAX_TOTAL_SIM_STEPS,
    SignoffError,
};

/// Adiabatic resonant clock family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClockFamily {
    /// Four-phase 2LAL resonant power clock (`ph0..ph3`).
    Lal2,
    /// Eight-phase S2LAL resonant power clock (`ph0..ph7`).
    S2lal,
}

impl ClockFamily {
    /// Exact number of clock phases (`4` for 2LAL, `8` for S2LAL).
    pub const fn phase_count(self) -> usize {
        match self {
            Self::Lal2 => 4,
            Self::S2lal => 8,
        }
    }

    /// Canonical lowercase family token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lal2 => "lal2_4phase",
            Self::S2lal => "s2lal_8phase",
        }
    }

    /// Human-readable display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Lal2 => "4-Phase 2LAL",
            Self::S2lal => "8-Phase S2LAL",
        }
    }
}

/// Compiler schedule classification used in signoff comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScheduleKind {
    /// Baseline unbalanced schedule with uneven phase-load concentration.
    Unbalanced,
    /// Closed-loop phase-load-balanced schedule (#2503).
    PhaseBalanced,
    /// Adversarial worst-skew schedule stressing detuning and H-tree skew.
    WorstSkew,
}

impl ScheduleKind {
    /// Canonical lowercase token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unbalanced => "unbalanced",
            Self::PhaseBalanced => "phase_balanced",
            Self::WorstSkew => "worst_skew",
        }
    }

    /// Human-readable title.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unbalanced => "Unbalanced",
            Self::PhaseBalanced => "PhaseBalanced",
            Self::WorstSkew => "WorstSkew",
        }
    }
}

/// Resonant LC tank electrical parameters shared across one island's phases.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResonantTankSpec {
    /// Per-phase tank inductance `L_tank`, henries.
    pub l_tank_h: f64,
    /// Per-phase inductor coil ESR `R_coil`, ohms.
    pub r_coil_ohm: f64,
    /// Per-phase fixed ballast and grid capacitance `C_ballast`, farads.
    pub c_ballast_f: f64,
    /// Power-clock rail swing `V_dd`, volts.
    pub vdd_v: f64,
    /// Nominal resonant clock frequency `f_clk`, hertz.
    pub freq_hz: f64,
    /// Nominal per-phase adiabatic logic switch resistance `R_switch`, ohms.
    pub r_switch_ohm: f64,
}

impl ResonantTankSpec {
    /// Construct a tank tuned to `freq_hz` for nominal mean phase load `c_phase_mean_f`.
    pub fn tuned(
        freq_hz: f64,
        vdd_v: f64,
        c_ballast_f: f64,
        c_wire_f: f64,
        c_phase_mean_f: f64,
        q_tank: f64,
        r_switch_ohm: f64,
    ) -> Result<Self, SignoffError> {
        check_pos("freq_hz", freq_hz)?;
        check_pos("vdd_v", vdd_v)?;
        check_pos("c_ballast_f", c_ballast_f)?;
        check_pos("c_wire_f", c_wire_f)?;
        check_pos("c_phase_mean_f", c_phase_mean_f)?;
        check_pos("q_tank", q_tank)?;
        check_pos("r_switch_ohm", r_switch_ohm)?;
        let c_nom = c_ballast_f + c_wire_f + c_phase_mean_f;
        let omega = 2.0 * PI * freq_hz;
        let l_tank_h = 1.0 / (omega * omega * c_nom);
        let z0 = (l_tank_h / c_nom).sqrt();
        let r_coil_ohm = z0 / q_tank;
        let spec = Self {
            l_tank_h,
            r_coil_ohm,
            c_ballast_f,
            vdd_v,
            freq_hz,
            r_switch_ohm,
        };
        spec.validate("tank")?;
        Ok(spec)
    }

    /// Validate strictly positive, finite tank electrical parameters.
    pub fn validate(&self, prefix: &'static str) -> Result<(), SignoffError> {
        check_pos_prefixed(prefix, "l_tank_h", self.l_tank_h)?;
        check_pos_prefixed(prefix, "r_coil_ohm", self.r_coil_ohm)?;
        check_pos_prefixed(prefix, "c_ballast_f", self.c_ballast_f)?;
        check_pos_prefixed(prefix, "vdd_v", self.vdd_v)?;
        check_pos_prefixed(prefix, "freq_hz", self.freq_hz)?;
        check_pos_prefixed(prefix, "r_switch_ohm", self.r_switch_ohm)?;
        Ok(())
    }

    /// Sustainer on-resistance scaled to the characteristic impedance of `c_nom_f`.
    pub(crate) fn sustainer_ron(&self, c_nom_f: f64) -> f64 {
        let z0 = (self.l_tank_h / c_nom_f).sqrt();
        (0.05 * z0).max(4.0)
    }
}

/// Extracted per-phase distributed H-tree RC wire parasitic parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HTreeSpec {
    /// Number of uniform distributed RC pi-ladder stages (`1..=MAX_HTREE_STAGES`).
    pub stages: usize,
    /// Total root-to-leaf H-tree wire and via resistance `R_tree`, ohms.
    pub r_tree_ohm: f64,
    /// Total H-tree wire capacitance `C_wire`, farads.
    pub c_wire_f: f64,
}

impl HTreeSpec {
    /// Validate strictly positive wire RC and bounded pi-ladder stage count.
    pub fn validate(&self, prefix: &'static str) -> Result<(), SignoffError> {
        if self.stages == 0 || self.stages > MAX_HTREE_STAGES {
            return Err(SignoffError::InvalidParameter {
                field: "htree.stages",
                detail: format!(
                    "{prefix} stages {} outside 1..={MAX_HTREE_STAGES}",
                    self.stages
                ),
            });
        }
        check_pos_prefixed(prefix, "r_tree_ohm", self.r_tree_ohm)?;
        check_pos_prefixed(prefix, "c_wire_f", self.c_wire_f)?;
        Ok(())
    }

    /// Exact distributed pi-ladder Elmore delay in seconds for terminal capacitance `c_load_f`.
    pub fn elmore_delay_s(&self, c_load_f: f64) -> f64 {
        let r_seg = self.r_tree_ohm / self.stages as f64;
        let half_c = 0.5 * (self.c_wire_f / self.stages as f64);
        let mut c_down = c_load_f;
        let mut tau = 0.0_f64;
        for _ in 0..self.stages {
            let c_node = c_down + half_c;
            tau += r_seg * c_node;
            c_down = c_node + half_c;
        }
        tau
    }
}

/// Edition `"2028"` cross-island vertical hybrid-bond RC bridge and coupled
/// secondary resonant clock island.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HybridBondBridgeSpec {
    /// Extracted vertical Cu-Cu micro-bump, TSV, and RDL resistance per bridge link, ohms.
    pub r_bridge_ohm: f64,
    /// Extracted vertical hybrid-bond shunt capacitance per bridge link, farads.
    pub c_bridge_f: f64,
    /// Clock family of the coupled secondary silicon tier.
    pub secondary_family: ClockFamily,
    /// Resonant LC tank parameters for the coupled secondary island.
    pub secondary_tank: ResonantTankSpec,
    /// Extracted H-tree wire RC parameters for the coupled secondary island.
    pub secondary_htree: HTreeSpec,
}

impl HybridBondBridgeSpec {
    /// Validate bridge parasitics, secondary island parameters, and synchronous alignment.
    pub fn validate(
        &self,
        primary_family: ClockFamily,
        primary_tank: &ResonantTankSpec,
    ) -> Result<(), SignoffError> {
        check_pos("r_bridge_ohm", self.r_bridge_ohm)?;
        check_pos("c_bridge_f", self.c_bridge_f)?;
        self.secondary_tank.validate("secondary_tank")?;
        self.secondary_htree.validate("secondary_htree")?;
        let p_cnt = primary_family.phase_count();
        let s_cnt = self.secondary_family.phase_count();
        if s_cnt < p_cnt || !s_cnt.is_multiple_of(p_cnt) {
            return Err(SignoffError::InvalidParameter {
                field: "secondary_family",
                detail: format!(
                    "secondary phase count {s_cnt} must be a positive multiple of primary {p_cnt}"
                ),
            });
        }
        if (self.secondary_tank.vdd_v - primary_tank.vdd_v).abs() > 1e-9 {
            return Err(SignoffError::InvalidParameter {
                field: "secondary_tank.vdd_v",
                detail: "coupled islands must share identical rail Vdd".into(),
            });
        }
        if (self.secondary_tank.freq_hz - primary_tank.freq_hz).abs() > 1e-6 * primary_tank.freq_hz
        {
            return Err(SignoffError::InvalidParameter {
                field: "secondary_tank.freq_hz",
                detail: "coupled islands must share synchronous resonant frequency".into(),
            });
        }
        Ok(())
    }
}

/// One candidate compiler schedule represented by its per-phase gate/latch load capacitances.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleCandidate {
    /// Unique candidate identifier within a benchmark.
    pub name: String,
    /// Schedule category (`Unbalanced`, `PhaseBalanced`, or `WorstSkew`).
    pub kind: ScheduleKind,
    /// Per-phase gate and latch switching capacitance `C_phase[p]` on the primary island, farads.
    pub c_phase_f: Vec<f64>,
    /// Per-phase gate and latch switching capacitance on the secondary island (empty if single-island).
    pub secondary_c_phase_f: Vec<f64>,
}

/// Complete post-layout schedule comparison benchmark specification.
#[derive(Debug, Clone, PartialEq)]
pub struct SignoffBenchmark {
    /// Canonical benchmark identifier.
    pub id: String,
    /// Placed kernel name.
    pub kernel: String,
    /// Recant language/architecture edition (`"2026"` or `"2028"`).
    pub edition: String,
    /// Primary resonant clock family.
    pub family: ClockFamily,
    /// Primary island resonant tank parameters.
    pub tank: ResonantTankSpec,
    /// Primary island H-tree wire RC parameters.
    pub htree: HTreeSpec,
    /// Optional Edition `"2028"` cross-island vertical hybrid-bond coupling.
    pub hybrid_bridge: Option<HybridBondBridgeSpec>,
    /// Candidate schedules to compare under identical physical tank and H-tree hardware.
    pub candidates: Vec<ScheduleCandidate>,
    /// Total simulated clock cycles.
    pub sim_cycles: usize,
    /// Trailing steady-state measurement window length in cycles.
    pub steady_window_cycles: usize,
    /// Maximum transient steps per clock period.
    pub steps_per_cycle: usize,
}

impl SignoffBenchmark {
    /// Validate all benchmark parameters, timing bounds, and candidate schedules fail-closed.
    pub fn validate(&self) -> Result<(), SignoffError> {
        if self.id.trim().is_empty() {
            return Err(SignoffError::InvalidParameter {
                field: "id",
                detail: "benchmark id must not be empty".into(),
            });
        }
        if self.kernel.trim().is_empty() {
            return Err(SignoffError::InvalidParameter {
                field: "kernel",
                detail: "kernel name must not be empty".into(),
            });
        }
        if self.edition.trim().is_empty() {
            return Err(SignoffError::InvalidParameter {
                field: "edition",
                detail: "edition must not be empty".into(),
            });
        }
        self.tank.validate("tank")?;
        self.htree.validate("htree")?;
        if let Some(hb) = &self.hybrid_bridge {
            hb.validate(self.family, &self.tank)?;
        }
        if self.sim_cycles < 3 || self.sim_cycles > MAX_SIM_CYCLES {
            return Err(SignoffError::InvalidParameter {
                field: "sim_cycles",
                detail: format!(
                    "sim_cycles {} outside 3..={MAX_SIM_CYCLES}",
                    self.sim_cycles
                ),
            });
        }
        if self.steady_window_cycles < 2 || self.steady_window_cycles >= self.sim_cycles {
            return Err(SignoffError::InvalidParameter {
                field: "steady_window_cycles",
                detail: format!(
                    "steady_window_cycles {} must be in 2..{}",
                    self.steady_window_cycles, self.sim_cycles
                ),
            });
        }
        if self.steps_per_cycle < 16 || self.steps_per_cycle > MAX_STEPS_PER_CYCLE {
            return Err(SignoffError::InvalidParameter {
                field: "steps_per_cycle",
                detail: format!(
                    "steps_per_cycle {} outside 16..={MAX_STEPS_PER_CYCLE}",
                    self.steps_per_cycle
                ),
            });
        }
        let total_steps = self.sim_cycles.saturating_mul(self.steps_per_cycle);
        if total_steps > MAX_TOTAL_SIM_STEPS {
            return Err(SignoffError::InvalidParameter {
                field: "steps_per_cycle",
                detail: format!(
                    "total transient steps {total_steps} exceed limit {MAX_TOTAL_SIM_STEPS}"
                ),
            });
        }
        if self.candidates.is_empty() {
            return Err(SignoffError::EmptySchedule);
        }
        if self.candidates.len() > MAX_CANDIDATES {
            return Err(SignoffError::TooManyCandidates {
                count: self.candidates.len(),
                max: MAX_CANDIDATES,
            });
        }
        let mut names = BTreeSet::new();
        for cand in &self.candidates {
            self.validate_candidate(cand)?;
            if !names.insert(cand.name.as_str()) {
                return Err(SignoffError::DuplicateCandidate(cand.name.clone()));
            }
        }
        Ok(())
    }

    /// Validate one schedule candidate against this benchmark's island phase counts.
    pub fn validate_candidate(&self, cand: &ScheduleCandidate) -> Result<(), SignoffError> {
        if cand.name.trim().is_empty() {
            return Err(SignoffError::InvalidParameter {
                field: "candidate.name",
                detail: "candidate name must not be empty".into(),
            });
        }
        validate_phase_loads(
            &cand.name,
            "primary",
            self.family.phase_count(),
            &cand.c_phase_f,
        )?;
        match &self.hybrid_bridge {
            Some(hb) => validate_phase_loads(
                &cand.name,
                "secondary",
                hb.secondary_family.phase_count(),
                &cand.secondary_c_phase_f,
            )?,
            None => {
                if !cand.secondary_c_phase_f.is_empty() {
                    return Err(SignoffError::PhaseCountMismatch {
                        island: "secondary",
                        expected: 0,
                        actual: cand.secondary_c_phase_f.len(),
                    });
                }
            }
        }
        Ok(())
    }
}

fn check_pos(field: &'static str, v: f64) -> Result<(), SignoffError> {
    if !v.is_finite() || v <= 0.0 {
        return Err(SignoffError::InvalidParameter {
            field,
            detail: format!("must be finite and > 0, got {v}"),
        });
    }
    Ok(())
}

fn check_pos_prefixed(
    prefix: &'static str,
    field: &'static str,
    v: f64,
) -> Result<(), SignoffError> {
    if !v.is_finite() || v <= 0.0 {
        return Err(SignoffError::InvalidParameter {
            field,
            detail: format!("{prefix}.{field} must be finite and > 0, got {v}"),
        });
    }
    Ok(())
}

fn validate_phase_loads(
    candidate: &str,
    island: &'static str,
    expected: usize,
    loads: &[f64],
) -> Result<(), SignoffError> {
    if loads.len() != expected {
        return Err(SignoffError::PhaseCountMismatch {
            island,
            expected,
            actual: loads.len(),
        });
    }
    let mut sum = 0.0_f64;
    for (idx, &val) in loads.iter().enumerate() {
        if !val.is_finite() || val < 0.0 {
            return Err(SignoffError::NegativePhaseLoad {
                candidate: candidate.to_string(),
                phase: idx,
                value: val,
            });
        }
        sum += val;
    }
    if !sum.is_finite() || sum <= 0.0 {
        return Err(SignoffError::ZeroTotalPhaseLoad {
            candidate: candidate.to_string(),
        });
    }
    Ok(())
}
