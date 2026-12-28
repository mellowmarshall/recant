#![doc = "Structured metrics and fail-closed signoff evaluation for R4LAL-v2."]

use super::cmos_cells::CmosRefSpec;
use super::orbit::same_orbit;
use super::spec::{ProcessNode, V2Spec};
use super::{OFFLINE_PROVENANCE, R4lalV2Error, READINESS_STATUS, SCHEMA, SPICE_PROVENANCE};

#[doc = "Maximum permitted deviation from 90 degrees for settled measurement-window rising-edge phase spacing."]
pub const MAX_SETTLED_QUADRATURE_ERR_DEG: f64 = 15.0;

#[doc = "Explicit hardware maturity caveats carried into every R4LAL-v2 report."]
pub const HARDWARE_READINESS_CAVEATS: [&str; 5] = [
    "Pre-layout schematic simulation only; extracted layout PEX parasitics and coupling are not yet included.",
    "GF180MCU inductor Q, inductance, and 25 MHz SRF values are modeled targets pending physical coil VNA bench verification.",
    "ASAP7 7 nm BSIM-CMG OSDI cards are predictive academic models without foundry silicon calibration; 107-to-111 conversion drops undeclared parameters (capmod, coremod, etaqm, nseg, version) and GHz ratios are pre-silicon projections.",
    "The canonical signoff suite executes the Typical (TT) corner only; cold SS (-40 C) and hot FF (125 C) autonomous sweeps are not certified by this suite.",
    "Single-inductor star topology removes third-harmonic branches; this harness verifies edge ordering, period bounds, and settled phase-gap bounds, not harmonic distortion (THD).",
];

#[doc = "Measured electrical, timing, logic, and energy-ledger metrics for one R4LAL-v2 run."]
#[derive(Clone, Debug, PartialEq)]
pub struct V2Metrics {
    #[doc = "Measured steady-state oscillation or drive frequency in Hz."]
    pub measured_freq_hz: f64,
    #[doc = "Total energy drawn from the single DC battery per useful operation in fJ."]
    pub battery_fj_per_op: f64,
    #[doc = "Active circuit dissipation (core, pilot, launch, assist) per useful op in fJ."]
    pub active_fj_per_op: f64,
    #[doc = "Passive inductor copper and core loss per useful op in fJ."]
    pub rf_loss_fj_per_op: f64,
    #[doc = "Star divider DC bias loss per useful op in fJ."]
    pub divider_fj_per_op: f64,
    #[doc = "Signed net star bypass capacitor stored-energy change per useful op in fJ."]
    pub delta_star_fj_per_op: f64,
    #[doc = "Signed net LC tank stored-energy change per useful op in fJ."]
    pub delta_lc_fj_per_op: f64,
    #[doc = "Relative energy conservation ledger discrepancy in percent."]
    pub energy_residual_pct: f64,
    #[doc = "Number of phase-order or period-bound slips observed after launch release."]
    pub phase_slips: usize,
    #[doc = "Minimum inter-phase rising-edge gap across all complete post-release intervals in degrees."]
    pub all_min_gap_deg: f64,
    #[doc = "Maximum inter-phase rising-edge gap across all complete post-release intervals in degrees."]
    pub all_max_gap_deg: f64,
    #[doc = "Minimum inter-phase rising-edge gap inside the settled measurement window in degrees."]
    pub settled_min_gap_deg: f64,
    #[doc = "Maximum inter-phase rising-edge gap inside the settled measurement window in degrees."]
    pub settled_max_gap_deg: f64,
    #[doc = "Minimum clock rail voltage in the settled measurement window in volts."]
    pub clk_min_v: f64,
    #[doc = "Maximum clock rail voltage in the settled measurement window in volts."]
    pub clk_max_v: f64,
    #[doc = "Worst absolute dual-rail voltage deviation across all sampled symbols in mV."]
    pub worst_rail_err_mv: f64,
    #[doc = "Count of sampled dual-rail symbols exceeding tolerance."]
    pub bad_checks: usize,
    #[doc = "Total sampled dual-rail checks in the settled measurement window (`4 * symbols * cycles`)."]
    pub total_checks: usize,
    #[doc = "Number of MOS instances in the emitted deck (parallel copies scale via GF180 `m` or ASAP7 `nfin`)."]
    pub mos_instances: usize,
}

#[doc = "Measured metrics for one matched static CMOS control run."]
#[derive(Clone, Debug, PartialEq)]
pub struct CmosRefMetrics {
    #[doc = "Total energy (VDD plus clock driver) per useful op in fJ."]
    pub energy_fj_per_op: f64,
    #[doc = "Worst sampled output deviation in mV."]
    pub worst_rail_err_mv: f64,
    #[doc = "Number of MOS instances in the emitted static CMOS control deck."]
    pub mos_instances: usize,
}

#[doc = "One evaluated R4LAL-v2 case paired with its spec and optional live metrics."]
#[derive(Clone, Debug, PartialEq)]
pub struct V2CaseResult {
    #[doc = "Validated simulation specification."]
    pub spec: V2Spec,
    #[doc = "Measured live metrics (`None` for offline deck-only reports)."]
    pub metrics: Option<V2Metrics>,
}

#[doc = "One evaluated matched static CMOS control paired with its spec and optional live metrics."]
#[derive(Clone, Debug, PartialEq)]
pub struct CmosRefResult {
    #[doc = "Validated static CMOS control specification."]
    pub spec: CmosRefSpec,
    #[doc = "Measured live metrics (`None` for offline deck-only reports)."]
    pub metrics: Option<CmosRefMetrics>,
}

#[doc = "Whether a suite carries unambiguous matched CMOS controls for all cases, some cases, or standalone V2 cases only."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComparisonMode {
    #[doc = "Every V2 case has exactly one unambiguous control matched on node, cell, corner, frequency, wire load, and whole data orbit."]
    Matched,
    #[doc = "Some V2 cases have an unambiguous matched control and others do not."]
    Partial,
    #[doc = "No matched CMOS controls are present; standalone V2 evaluation only."]
    Standalone,
}

impl ComparisonMode {
    #[doc = "Stable slug emitted in JSON and Markdown reports."]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Matched => "matched_cmos_controls",
            Self::Partial => "partial_cmos_controls",
            Self::Standalone => "standalone_no_cmos_controls",
        }
    }
}

#[doc = "Fail-closed suite evaluation verdict."]
#[derive(Clone, Debug, PartialEq)]
pub struct R4lalV2Verdict {
    #[doc = "True only when every live case passes logic, phase, swing, and energy conservation checks."]
    pub passed: bool,
    #[doc = "True when live metrics are present for every case in the suite."]
    pub live_measured: bool,
    #[doc = "Explicit classification distinguishing standalone analysis from matched CMOS comparisons."]
    pub comparison_mode: ComparisonMode,
    #[doc = "Human-readable failure diagnostics (empty on pass)."]
    pub failures: Vec<String>,
}

#[doc = "Complete dual-node R4LAL-v2 signoff suite report."]
#[derive(Clone, Debug, PartialEq)]
pub struct R4lalV2Suite {
    #[doc = "Stable schema identifier."]
    pub schema: &'static str,
    #[doc = "Provenance badge (`[S]` live SPICE or `[D]` deck-only)."]
    pub provenance: &'static str,
    #[doc = "Explicit hardware maturity classification."]
    pub readiness: &'static str,
    #[doc = "Evaluated R4LAL-v2 cases."]
    pub cases: Vec<V2CaseResult>,
    #[doc = "Evaluated matched static CMOS controls."]
    pub cmos_refs: Vec<CmosRefResult>,
    #[doc = "Suite verdict."]
    pub verdict: R4lalV2Verdict,
}

#[doc = "Locate the single unambiguous static CMOS control matching `spec` on node, cell, corner, target frequency, wire load, and whole data orbit."]
pub fn find_matched_cmos_ref<'a>(
    cmos_refs: &'a [CmosRefResult],
    spec: &V2Spec,
) -> Option<&'a CmosRefResult> {
    let meas_cycles = spec
        .measure_end_cycle
        .saturating_sub(spec.measure_start_cycle);
    if meas_cycles == 0 || !meas_cycles.is_multiple_of(spec.cell.orbit_period()) {
        return None;
    }
    if !same_orbit(spec.cell, spec.init_word, spec.cell.default_word()) {
        return None;
    }
    let mut found: Option<&'a CmosRefResult> = None;
    for r in cmos_refs {
        let same = r.spec.node == spec.node
            && r.spec.cell == spec.cell
            && r.spec.corner == spec.corner
            && (r.spec.freq_hz - spec.freq_hz).abs() <= spec.freq_hz * 1.0e-6
            && (r.spec.c_wire_ff - spec.c_wire_ff).abs() <= 1.0e-6;
        if same {
            if found.is_some() {
                return None;
            }
            found = Some(r);
        }
    }
    found
}

#[doc = "Evaluate a set of R4LAL-v2 cases and matched static CMOS controls with strict fail-closed checks."]
pub fn evaluate_suite(
    cases: Vec<V2CaseResult>,
    cmos_refs: Vec<CmosRefResult>,
) -> Result<R4lalV2Suite, R4lalV2Error> {
    if cases.is_empty() || cases.len() + cmos_refs.len() > super::MAX_SWEEP_CASES {
        return Err(R4lalV2Error::InvalidParameter("suite_size"));
    }
    for c in &cases {
        c.spec.validate()?;
    }
    for r in &cmos_refs {
        r.spec.validate()?;
    }
    let all_live =
        cases.iter().all(|c| c.metrics.is_some()) && cmos_refs.iter().all(|r| r.metrics.is_some());
    let any_live =
        cases.iter().any(|c| c.metrics.is_some()) || cmos_refs.iter().any(|r| r.metrics.is_some());
    if any_live && !all_live {
        return Err(R4lalV2Error::InvalidParameter("mixed_live_and_offline"));
    }

    let matched_count = cases
        .iter()
        .filter(|c| find_matched_cmos_ref(&cmos_refs, &c.spec).is_some())
        .count();
    let comparison_mode = if cmos_refs.is_empty() || matched_count == 0 {
        ComparisonMode::Standalone
    } else if matched_count == cases.len() {
        ComparisonMode::Matched
    } else {
        ComparisonMode::Partial
    };

    let mut failures = Vec::new();
    if all_live {
        for c in &cases {
            if let Some(m) = &c.metrics {
                validate_v2_metrics(&c.spec, m, &mut failures);
            }
        }
        for r in &cmos_refs {
            if let Some(m) = &r.metrics {
                if !m.energy_fj_per_op.is_finite() || m.energy_fj_per_op <= 0.0 {
                    failures.push(format!("{}: non-positive CMOS energy", r.spec.label));
                }
                if !m.worst_rail_err_mv.is_finite()
                    || m.worst_rail_err_mv < 0.0
                    || m.worst_rail_err_mv >= r.spec.vdd_v * 50.0
                {
                    failures.push(format!(
                        "{}: CMOS rail error {:.3} mV outside [0, {:.3}) mV",
                        r.spec.label,
                        m.worst_rail_err_mv,
                        r.spec.vdd_v * 50.0
                    ));
                }
                if m.mos_instances == 0 {
                    failures.push(format!("{}: zero CMOS MOS instances", r.spec.label));
                }
            }
        }
    }

    let passed = all_live && failures.is_empty();
    let provenance = if all_live {
        SPICE_PROVENANCE
    } else {
        OFFLINE_PROVENANCE
    };
    Ok(R4lalV2Suite {
        schema: SCHEMA,
        provenance,
        readiness: READINESS_STATUS,
        cases,
        cmos_refs,
        verdict: R4lalV2Verdict {
            passed,
            live_measured: all_live,
            comparison_mode,
            failures,
        },
    })
}

fn validate_v2_metrics(spec: &V2Spec, m: &V2Metrics, failures: &mut Vec<String>) {
    let tag = &spec.label;
    let all_finite = [
        m.active_fj_per_op,
        m.rf_loss_fj_per_op,
        m.divider_fj_per_op,
        m.delta_star_fj_per_op,
        m.delta_lc_fj_per_op,
        m.all_min_gap_deg,
        m.all_max_gap_deg,
        m.settled_min_gap_deg,
        m.settled_max_gap_deg,
        m.worst_rail_err_mv,
    ]
    .into_iter()
    .all(f64::is_finite);
    if !all_finite
        || m.worst_rail_err_mv < 0.0
        || m.bad_checks > m.total_checks
        || m.mos_instances == 0
    {
        failures.push(format!("{tag}: malformed or non-finite metric fields"));
    }
    if m.active_fj_per_op < 0.0 || m.rf_loss_fj_per_op < 0.0 || m.divider_fj_per_op < 0.0 {
        failures.push(format!("{tag}: negative dissipation term in energy ledger"));
    }
    if !m.measured_freq_hz.is_finite()
        || m.measured_freq_hz < spec.freq_hz * 0.70
        || m.measured_freq_hz > spec.freq_hz * 1.35
    {
        failures.push(format!(
            "{tag}: measured frequency {:.6e} Hz outside 0.70..1.35x target",
            m.measured_freq_hz
        ));
    }
    if !m.battery_fj_per_op.is_finite() || m.battery_fj_per_op <= 0.0 {
        failures.push(format!("{tag}: non-positive battery energy"));
    } else {
        let ledger_sum = m.active_fj_per_op
            + m.rf_loss_fj_per_op
            + m.divider_fj_per_op
            + m.delta_star_fj_per_op
            + m.delta_lc_fj_per_op;
        let derived_res_pct =
            100.0 * (m.battery_fj_per_op - ledger_sum).abs() / m.battery_fj_per_op;
        if !derived_res_pct.is_finite()
            || derived_res_pct > 0.25
            || !m.energy_residual_pct.is_finite()
            || m.energy_residual_pct < 0.0
            || m.energy_residual_pct > 0.25
            || (derived_res_pct - m.energy_residual_pct).abs() > 1.0e-3
        {
            failures.push(format!(
                "{tag}: inconsistent or excessive energy residual (derived {:.4}%, reported {:.4}%)",
                derived_res_pct, m.energy_residual_pct
            ));
        }
    }
    if m.phase_slips != 0 {
        failures.push(format!("{tag}: {} phase slips", m.phase_slips));
    }
    let gap_sum_ok = |lo: f64, hi: f64| -> bool {
        lo + 3.0 * hi >= 360.0 - 1.0e-4 && hi + 3.0 * lo <= 360.0 + 1.0e-4
    };
    let all_gap_ok = m.all_min_gap_deg > 0.0
        && m.all_min_gap_deg <= 90.0 + 1.0e-6
        && m.all_max_gap_deg >= 90.0 - 1.0e-6
        && m.all_max_gap_deg < 360.0
        && m.all_min_gap_deg <= m.all_max_gap_deg
        && gap_sum_ok(m.all_min_gap_deg, m.all_max_gap_deg);
    let settled_lo = 90.0 - MAX_SETTLED_QUADRATURE_ERR_DEG;
    let settled_hi = 90.0 + MAX_SETTLED_QUADRATURE_ERR_DEG;
    let settled_gap_ok = m.settled_min_gap_deg >= settled_lo
        && m.settled_min_gap_deg <= 90.0 + 1.0e-6
        && m.settled_max_gap_deg >= 90.0 - 1.0e-6
        && m.settled_max_gap_deg <= settled_hi
        && m.settled_min_gap_deg <= m.settled_max_gap_deg
        && m.settled_min_gap_deg >= m.all_min_gap_deg - 1.0e-6
        && m.settled_max_gap_deg <= m.all_max_gap_deg + 1.0e-6
        && gap_sum_ok(m.settled_min_gap_deg, m.settled_max_gap_deg);
    if !all_gap_ok || !settled_gap_ok {
        failures.push(format!(
            "{tag}: phase-gap bounds failed (settled {:.2}..{:.2} deg, all {:.2}..{:.2} deg)",
            m.settled_min_gap_deg, m.settled_max_gap_deg, m.all_min_gap_deg, m.all_max_gap_deg
        ));
    }
    let expected_checks = spec
        .measure_end_cycle
        .saturating_sub(spec.measure_start_cycle)
        .saturating_mul(spec.cell.symbol_count())
        .saturating_mul(4);
    let rail_limit_mv = spec.vdd_v * 120.0;
    if m.total_checks != expected_checks
        || m.bad_checks != 0
        || m.worst_rail_err_mv >= rail_limit_mv
    {
        failures.push(format!(
            "{tag}: logic checks failed ({}/{} bad, expected {} checks, worst {:.3} mV vs {:.1} mV limit)",
            m.bad_checks, m.total_checks, expected_checks, m.worst_rail_err_mv, rail_limit_mv
        ));
    }
    let overshoot = match spec.node {
        ProcessNode::Gf180mcu => 0.35,
        ProcessNode::Asap7 => 0.15,
    };
    if !m.clk_min_v.is_finite()
        || !m.clk_max_v.is_finite()
        || m.clk_min_v > m.clk_max_v
        || m.clk_min_v < -overshoot
        || m.clk_max_v > spec.vdd_v + overshoot
    {
        failures.push(format!(
            "{tag}: clock swing [{:.3}, {:.3}] V outside safety bounds",
            m.clk_min_v, m.clk_max_v
        ));
    }
}
