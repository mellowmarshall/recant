#![doc = "Structured metrics and fail-closed signoff evaluation for R4LAL-v2."]

use super::spec::{CmosRefSpec, ProcessNode, V2Spec};
use super::{OFFLINE_PROVENANCE, R4lalV2Error, READINESS_STATUS, SCHEMA, SPICE_PROVENANCE};

#[doc = "Explicit hardware maturity caveats carried into every R4LAL-v2 report."]
pub const HARDWARE_READINESS_CAVEATS: [&str; 4] = [
    "Pre-layout schematic simulation only; extracted layout PEX parasitics and coupling are not yet included.",
    "GF180MCU inductor Q, inductance, and 25 MHz SRF values are modeled targets pending physical coil VNA bench verification.",
    "ASAP7 7 nm BSIM-CMG OSDI cards are predictive academic models without foundry silicon calibration; GHz ratios are pre-silicon projections.",
    "ASAP7 autonomous 1.0 GHz SS (-40 C) launch currently exhibits startup phase slips; typical and FF corners pass with zero slips.",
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
    #[doc = "Net star bypass capacitor stored-energy change per useful op in fJ."]
    pub delta_star_fj_per_op: f64,
    #[doc = "Net LC tank stored-energy change per useful op in fJ."]
    pub delta_lc_fj_per_op: f64,
    #[doc = "Relative energy conservation ledger discrepancy in percent."]
    pub energy_residual_pct: f64,
    #[doc = "Number of phase-order or period-bound slips observed after launch release."]
    pub phase_slips: usize,
    #[doc = "Minimum inter-phase rising-edge gap in degrees."]
    pub min_gap_deg: f64,
    #[doc = "Maximum inter-phase rising-edge gap in degrees."]
    pub max_gap_deg: f64,
    #[doc = "Minimum clock rail voltage in the settled measurement window in volts."]
    pub clk_min_v: f64,
    #[doc = "Maximum clock rail voltage in the settled measurement window in volts."]
    pub clk_max_v: f64,
    #[doc = "Worst absolute dual-rail voltage deviation across all sampled symbols in mV."]
    pub worst_rail_err_mv: f64,
    #[doc = "Count of sampled dual-rail symbols exceeding tolerance."]
    pub bad_checks: usize,
    #[doc = "Total sampled dual-rail symbol checks in the settled measurement window."]
    pub total_checks: usize,
    #[doc = "Total MOS transistor count in the simulated netlist."]
    pub total_fets: usize,
}

#[doc = "Measured metrics for one matched static CMOS control run."]
#[derive(Clone, Debug, PartialEq)]
pub struct CmosRefMetrics {
    #[doc = "Total energy (VDD plus clock driver) per useful op in fJ."]
    pub energy_fj_per_op: f64,
    #[doc = "Worst sampled output deviation in mV."]
    pub worst_rail_err_mv: f64,
    #[doc = "Total MOS transistor count in the static CMOS control."]
    pub total_fets: usize,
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

#[doc = "Fail-closed suite evaluation verdict."]
#[derive(Clone, Debug, PartialEq)]
pub struct R4lalV2Verdict {
    #[doc = "True only when every live case passes logic, phase, swing, and energy conservation checks."]
    pub passed: bool,
    #[doc = "True when live metrics are present for every case in the suite."]
    pub live_measured: bool,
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
                if !m.worst_rail_err_mv.is_finite() || m.worst_rail_err_mv >= r.spec.vdd_v * 50.0 {
                    failures.push(format!(
                        "{}: CMOS rail error {:.3} mV exceeds bound",
                        r.spec.label, m.worst_rail_err_mv
                    ));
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
        m.min_gap_deg,
        m.max_gap_deg,
        m.worst_rail_err_mv,
    ]
    .into_iter()
    .all(f64::is_finite);
    if !all_finite
        || m.min_gap_deg > m.max_gap_deg
        || m.clk_min_v > m.clk_max_v
        || m.worst_rail_err_mv < 0.0
        || m.bad_checks > m.total_checks
    {
        failures.push(format!("{tag}: malformed or non-finite metric fields"));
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
    }
    if m.phase_slips != 0 {
        failures.push(format!("{tag}: {} phase slips", m.phase_slips));
    }
    if m.total_checks == 0 || m.bad_checks != 0 {
        failures.push(format!(
            "{tag}: logic checks failed ({}/{} bad, worst {:.3} mV)",
            m.bad_checks, m.total_checks, m.worst_rail_err_mv
        ));
    }
    if !m.energy_residual_pct.is_finite() || m.energy_residual_pct > 0.25 {
        failures.push(format!(
            "{tag}: energy residual {:.4}% exceeds 0.25%",
            m.energy_residual_pct
        ));
    }
    let overshoot = match spec.node {
        ProcessNode::Gf180mcu => 0.35,
        ProcessNode::Asap7 => 0.15,
    };
    if !m.clk_min_v.is_finite()
        || !m.clk_max_v.is_finite()
        || m.clk_min_v < -overshoot
        || m.clk_max_v > spec.vdd_v + overshoot
    {
        failures.push(format!(
            "{tag}: clock swing [{:.3}, {:.3}] V outside safety bounds",
            m.clk_min_v, m.clk_max_v
        ));
    }
}
