use super::SiliconCodesignReport;
use super::asta_types::AstaInput;
use super::asta_validate::ASTA_MAX_RC_TO_TRAMP;
use crate::Result;
use crate::osc_screen::{CornerResult, MIN_STARTUP_MARGIN};
use recant_em3d::{Geometry, ReferencePlane, evaluate_with_plane};

#[doc = "Maximum permitted operating adiabatic ramp ratio tau_node / T_ramp_op."]
pub const MAX_OPERATING_RC_TO_TRAMP: f64 = ASTA_MAX_RC_TO_TRAMP;
#[doc = "Maximum permitted absolute fractional frequency pull |f_osc - f_target| / f_target."]
pub const MAX_OPERATING_FREQ_PULL: f64 = 0.05;

#[doc = "Size array capacity N_macros = floor(C_res / C_macro_phase) with ULP decrement guard."]
pub fn size_macro_array(c_res_f: f64, c_macro_phase_f: f64) -> Result<u64> {
    if !c_res_f.is_finite()
        || c_res_f <= 0.0
        || !c_macro_phase_f.is_finite()
        || c_macro_phase_f <= 0.0
        || c_res_f < c_macro_phase_f
    {
        return Err(format!(
            "array sizing failed closed: tank C_res {:.3e} F cannot fit one macro (C_macro_phase {:.3e} F, N_macros=0)",
            c_res_f, c_macro_phase_f
        ));
    }
    let mut count = (c_res_f / c_macro_phase_f).floor();
    if !(1.0..=9_007_199_254_740_991.0).contains(&count) {
        return Err(
            "array sizing failed closed: N_macros outside representable integer range".into(),
        );
    }
    if c_res_f - count * c_macro_phase_f < 0.0 {
        if count > 1.0 {
            count -= 1.0;
        } else {
            return Err(
                "array sizing failed closed: single macro exceeds tank capacitance (N_macros=0)"
                    .into(),
            );
        }
    }
    if c_res_f - count * c_macro_phase_f < 0.0 {
        return Err("array sizing failed closed: array load exceeds tank capacitance".into());
    }
    Ok(count as u64)
}

pub(super) struct CornerGateEval {
    pub rc_to_tramp_op: f64,
    pub recovery_slack_op_s: f64,
    pub timing_ok: bool,
    pub em3d_f_srf_at_osc_hz: Option<f64>,
    pub srf_pull_ok: bool,
    pub srf_pull_reason: Option<String>,
}

pub(super) fn evaluate_corner_gates(
    asta: &AstaInput,
    corner_idx: usize,
    osc_c: &CornerResult,
    coil_geom: Geometry,
    coil_f_srf_hz: f64,
    f_target_hz: u64,
    plane: ReferencePlane,
) -> CornerGateEval {
    let asta_c = asta.corners[corner_idx];
    let t_ramp_op = 1.0 / (4.0 * osc_c.f_osc_hz);
    let t_ramp_target = 1.0 / (4.0 * f_target_hz as f64);
    let rc_op = asta_c.worst_tau_node_s / t_ramp_op;
    let rc_target = asta_c.worst_tau_node_s / t_ramp_target;
    let rc_to_tramp_op = rc_op.max(rc_target);
    let rec_op = t_ramp_op - 3.0 * asta_c.worst_tau_node_s - asta.phase_skew_s;
    let rec_target = t_ramp_target - 3.0 * asta_c.worst_tau_node_s - asta.phase_skew_s;
    let recovery_slack_op_s = rec_op.min(rec_target);
    let timing_ok = rc_to_tramp_op.is_finite()
        && rc_to_tramp_op <= MAX_OPERATING_RC_TO_TRAMP
        && recovery_slack_op_s.is_finite()
        && recovery_slack_op_s >= 0.0;

    let mut reasons = Vec::new();
    if !osc_c.freq_pull.is_finite() || osc_c.freq_pull.abs() > MAX_OPERATING_FREQ_PULL {
        reasons.push(format!(
            "{}: frequency pull {:.2}% exceeds {:.1}% limit",
            osc_c.corner.as_str(),
            osc_c.freq_pull_pct,
            MAX_OPERATING_FREQ_PULL * 100.0
        ));
    }
    if osc_c.f_osc_hz * 2.0 > coil_f_srf_hz {
        reasons.push(format!(
            "{}: pulled f_osc {:.3e} Hz violates 2x SRF guard (coil f_srf {:.3e} Hz)",
            osc_c.corner.as_str(),
            osc_c.f_osc_hz,
            coil_f_srf_hz
        ));
    }
    let em3d_f_srf_at_osc_hz = match evaluate_with_plane(coil_geom, osc_c.f_osc_hz, plane) {
        Ok(perf_osc) => {
            if !perf_osc.f_srf_hz.is_finite() || osc_c.f_osc_hz * 2.0 > perf_osc.f_srf_hz {
                reasons.push(format!(
                    "{}: re-evaluated EM3D f_srf {:.3e} Hz at f_osc {:.3e} Hz violates 2x SRF guard",
                    osc_c.corner.as_str(),
                    perf_osc.f_srf_hz,
                    osc_c.f_osc_hz
                ));
            }
            Some(perf_osc.f_srf_hz)
        }
        Err(msg) => {
            reasons.push(format!(
                "{}: EM3D invalid at pulled f_osc {:.3e} Hz ({msg})",
                osc_c.corner.as_str(),
                osc_c.f_osc_hz
            ));
            None
        }
    };
    let srf_pull_ok = reasons.is_empty();
    let srf_pull_reason = (!reasons.is_empty()).then(|| reasons.join("; "));
    CornerGateEval {
        rc_to_tramp_op,
        recovery_slack_op_s,
        timing_ok,
        em3d_f_srf_at_osc_hz,
        srf_pull_ok,
        srf_pull_reason,
    }
}

pub(super) fn enforce_fail_closed_gates(report: &SiliconCodesignReport) -> Result<()> {
    if !report.lock_passed {
        return Err(format!(
            "phase-lock gate failed closed (FAIL_PHASE_LOCK): post_trim_delta_c_over_c {:.6} >= 2/Q_eff {:.6} (Q_eff={:.3}, lock_margin_unloaded={:.6})",
            report.asta.balance.post_trim_delta_c_over_c,
            report.lock_limit_unloaded,
            report.coil.q_eff,
            report.lock_margin_unloaded
        ));
    }
    if !report.timing_passed {
        let worst = report
            .corners
            .iter()
            .find(|c| !c.timing_ok)
            .unwrap_or(&report.corners[0]);
        return Err(format!(
            "asta timing gate failed closed (FAIL_ASTA_TIMING): corner {} worst_rc_to_tramp_op={:.4} (limit {:.2}), recovery_slack_op_s={:.3e} s",
            worst.osc.corner.as_str(),
            worst.rc_to_tramp_op,
            MAX_OPERATING_RC_TO_TRAMP,
            worst.recovery_slack_op_s
        ));
    }
    if !report.coil_srf_pull_passed {
        let detail = report.srf_pull_reasons.join(" | ");
        return Err(format!(
            "coil SRF or frequency-pull gate failed closed (FAIL_COIL_SRF_OR_PULL): {detail}"
        ));
    }
    if !report.osc.startup_passed {
        return Err(format!(
            "barkhausen startup margin failed closed (FAIL_STARTUP_MARGIN): corner {} M_start={:.4} < {:.1}",
            report.osc.worst_startup_corner.as_str(),
            report.osc.min_startup_margin,
            MIN_STARTUP_MARGIN
        ));
    }
    Ok(())
}
