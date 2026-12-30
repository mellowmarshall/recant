use super::asta_types::AstaInput;
use crate::Result;
use std::f64::consts::PI;

#[doc = "Maximum permitted adiabatic ramp ratio tau_node / T_ramp matching recant-netlist A-STA."]
pub const ASTA_MAX_RC_TO_TRAMP: f64 = 0.12;
const ASTA_RC_TO_TRAMP_TOL: f64 = 0.120_000_1;
const MAX_RESONATOR_Q: f64 = 2_000.0;
const MAX_SUSTAINER_FRAC: f64 = 2.0;
const REL_TOL: f64 = 1e-3;
const V_REF_REL_TOL: f64 = 1e-2;

fn rel_close(actual: f64, expected: f64, tol: f64) -> bool {
    actual.is_finite()
        && expected.is_finite()
        && expected > 0.0
        && (actual - expected).abs() / expected <= tol
}

fn validate_corner_timing_and_f_ref(asta: &AstaInput) -> Result<()> {
    let mut implied_f: Option<f64> = None;
    for c in &asta.corners {
        if c.worst_rc_to_tramp > ASTA_RC_TO_TRAMP_TOL {
            return Err(format!(
                "A-STA report claims passed=true but corner {} worst_rc_to_tramp {:.6} exceeds 0.12",
                c.corner.as_str(),
                c.worst_rc_to_tramp
            ));
        }
        if c.worst_hold_slack_s < 0.0 {
            return Err(format!(
                "A-STA report claims passed=true but corner {} worst_hold_slack_s {:.3e} s < 0",
                c.corner.as_str(),
                c.worst_hold_slack_s
            ));
        }
        if c.worst_recovery_slack_s < 0.0 {
            return Err(format!(
                "A-STA report claims passed=true but corner {} worst_recovery_slack_s {:.3e} s < 0",
                c.corner.as_str(),
                c.worst_recovery_slack_s
            ));
        }
        if (c.worst_tau_node_s > 0.0) != (c.worst_rc_to_tramp > 0.0) {
            return Err(format!(
                "A-STA corner {} has inconsistent worst_tau_node_s={:.3e} and worst_rc_to_tramp={:.3e}",
                c.corner.as_str(),
                c.worst_tau_node_s,
                c.worst_rc_to_tramp
            ));
        }
        if c.worst_rc_to_tramp > 0.0 {
            let t_ramp_ref = c.worst_tau_node_s / c.worst_rc_to_tramp;
            let f_ref_i = 1.0 / (4.0 * t_ramp_ref);
            if !t_ramp_ref.is_finite()
                || t_ramp_ref <= 0.0
                || !f_ref_i.is_finite()
                || f_ref_i <= 0.0
            {
                return Err(format!(
                    "A-STA corner {} implies non-finite characterization frequency",
                    c.corner.as_str()
                ));
            }
            if c.worst_recovery_slack_s > t_ramp_ref * 1.001 {
                return Err(format!(
                    "A-STA corner {} recovery slack {:.3e} s exceeds implied T_ramp_ref {:.3e} s",
                    c.corner.as_str(),
                    c.worst_recovery_slack_s,
                    t_ramp_ref
                ));
            }
            if let Some(first) = implied_f {
                if !rel_close(f_ref_i, first, REL_TOL) {
                    return Err(format!(
                        "A-STA corners disagree on implied reference frequency ({:.3e} Hz vs {:.3e} Hz)",
                        f_ref_i, first
                    ));
                }
            } else {
                implied_f = Some(f_ref_i);
            }
        }
    }
    let f_ref_implied =
        implied_f.ok_or("A-STA report has no positive corner worst_rc_to_tramp to derive f_ref")?;
    let f_nom = asta.node.ref_freq_hz() as f64;
    if !rel_close(f_ref_implied, f_nom, REL_TOL) {
        return Err(format!(
            "A-STA implied characterization frequency {:.3e} Hz disagrees with {} nominal reference {:.3e} Hz; supply a nominal-frequency A-STA report",
            f_ref_implied,
            asta.node.as_str(),
            f_nom
        ));
    }
    Ok(())
}

fn validate_gals_cdc(asta: &AstaInput) -> Result<()> {
    for g in &asta.gals_cdc {
        if !g.passed || g.sync_slack_s < 0.0 || g.configured_fifo_depth < g.required_fifo_depth {
            return Err(format!(
                "A-STA report claims passed=true but gals_cdc link {:?} fails signoff (passed={}, sync_slack_s={:.3e}, fifo={}<{})",
                g.name, g.passed, g.sync_slack_s, g.configured_fifo_depth, g.required_fifo_depth
            ));
        }
    }
    Ok(())
}

fn validate_resonant_q_consistency(asta: &AstaInput) -> Result<()> {
    let rq = &asta.resonant_q;
    let sum_trimmed: f64 = asta.balance.trimmed_cap_f.iter().sum();
    if rq.loaded_resonance_hz.is_none() {
        if !rel_close(rq.total_tank_cap_f, sum_trimmed, REL_TOL) {
            return Err(format!(
                "A-STA resonant_q.total_tank_cap_f {:.4e} F disagrees with sum(trimmed_cap_f) {:.4e} F",
                rq.total_tank_cap_f, sum_trimmed
            ));
        }
    } else if rq.total_tank_cap_f < sum_trimmed * (1.0 - REL_TOL) {
        return Err(format!(
            "A-STA resonant_q.total_tank_cap_f {:.4e} F is smaller than sum(trimmed_cap_f) {:.4e} F",
            rq.total_tank_cap_f, sum_trimmed
        ));
    }
    let sum_e = rq.logic_energy_j_per_op + rq.tank_loss_j_per_op + rq.sustainer_overhead_j_per_op;
    if !rel_close(rq.total_energy_j_per_op, sum_e, REL_TOL) {
        return Err(format!(
            "A-STA resonant_q.total_energy_j_per_op {:.4e} disagrees with logic+tank+sustainer sum {:.4e}",
            rq.total_energy_j_per_op, sum_e
        ));
    }
    let sust_frac = if rq.tank_loss_j_per_op == 0.0 {
        if rq.sustainer_overhead_j_per_op != 0.0 {
            return Err(
                "A-STA resonant_q has non-zero sustainer_overhead_j_per_op with zero tank_loss_j_per_op"
                    .into(),
            );
        }
        0.0
    } else {
        let frac = rq.sustainer_overhead_j_per_op / rq.tank_loss_j_per_op;
        if !frac.is_finite() || !(0.0..=MAX_SUSTAINER_FRAC).contains(&frac) {
            return Err(format!(
                "A-STA sustainer overhead fraction {frac:.4} outside [0, {MAX_SUSTAINER_FRAC}]"
            ));
        }
        frac
    };
    let tt_dyn = asta.corners[0].dynamic_energy_j_per_cycle;
    let worst_leak = asta
        .corners
        .iter()
        .map(|c| c.leakage_energy_j_per_cycle)
        .fold(0.0_f64, f64::max);
    let logic_macro = tt_dyn + worst_leak;
    let useful_ops = if logic_macro == 0.0 {
        if rq.logic_energy_j_per_op != 0.0 || rq.worst_corner_leakage_j_per_op != 0.0 {
            return Err(
                "A-STA resonant_q reports non-zero per-op logic energy with zero corner energies"
                    .into(),
            );
        }
        None
    } else {
        if rq.logic_energy_j_per_op <= 0.0 {
            return Err(
                "A-STA resonant_q.logic_energy_j_per_op must be > 0 when corner logic energy > 0"
                    .into(),
            );
        }
        let ops = logic_macro / rq.logic_energy_j_per_op;
        if !ops.is_finite() || ops < 1.0 - REL_TOL {
            return Err(format!(
                "A-STA resonant_q.logic_energy_j_per_op implies invalid useful_ops={ops:.4}"
            ));
        }
        if worst_leak == 0.0 {
            if rq.worst_corner_leakage_j_per_op != 0.0 {
                return Err(
                    "A-STA resonant_q.worst_corner_leakage_j_per_op != 0 with zero corner leakage"
                        .into(),
                );
            }
        } else {
            let expected_leak_op = worst_leak / ops;
            if !rel_close(rq.worst_corner_leakage_j_per_op, expected_leak_op, REL_TOL) {
                return Err(format!(
                    "A-STA resonant_q.worst_corner_leakage_j_per_op {:.4e} disagrees with corners {:.4e}",
                    rq.worst_corner_leakage_j_per_op, expected_leak_op
                ));
            }
        }
        Some(ops)
    };
    let cmos_ref_per_op = rq.total_energy_j_per_op * rq.cmos_advantage_x;
    let expected_cmos_ref = asta.node.cmos_ref_j_per_op();
    if !rel_close(cmos_ref_per_op, expected_cmos_ref, V_REF_REL_TOL) {
        return Err(format!(
            "A-STA resonant_q implies cmos_ref {:.3e} J/op, inconsistent with {} reference {:.3e} J/op",
            cmos_ref_per_op,
            asta.node.as_str(),
            expected_cmos_ref
        ));
    }
    if cmos_ref_per_op <= rq.logic_energy_j_per_op {
        return Err(
            "A-STA resonant_q logic_energy_j_per_op meets or exceeds CMOS reference energy".into(),
        );
    }
    if let Some(ops) = useful_ops {
        let v_sq = 2.0 * ops * rq.q_breakeven * (cmos_ref_per_op - rq.logic_energy_j_per_op)
            / (PI * rq.total_tank_cap_f * (1.0 + sust_frac));
        let v_implied = v_sq.sqrt();
        let v_nom = asta.node.ref_vdd_v();
        if !rel_close(v_implied, v_nom, V_REF_REL_TOL) {
            return Err(format!(
                "A-STA resonant_q implies V_ref={v_implied:.4} V, disagreeing with {} nominal V_ref={v_nom:.4} V",
                asta.node.as_str()
            ));
        }
        if rq.tank_loss_j_per_op > 0.0 {
            let reactive_per_op = (PI / 2.0) * rq.total_tank_cap_f * v_nom * v_nom / ops;
            let q_asta = reactive_per_op / rq.tank_loss_j_per_op;
            if !q_asta.is_finite()
                || q_asta <= 0.0
                || q_asta > MAX_RESONATOR_Q
                || q_asta < rq.q_breakeven * (1.0 - REL_TOL)
            {
                return Err(format!(
                    "A-STA resonant_q implies invalid tank Q={q_asta:.2} (q_breakeven={:.2})",
                    rq.q_breakeven
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_asta_consistency(asta: &AstaInput) -> Result<()> {
    validate_corner_timing_and_f_ref(asta)?;
    validate_gals_cdc(asta)?;
    validate_resonant_q_consistency(asta)?;
    Ok(())
}
