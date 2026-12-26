//! Pairwise architectural breakeven solvers across CMOS, Adiabatic 2LAL, and Photonic Clements MZI.

use recant_sim::optical_budget::{
    MAX_SYMBOL_RATE_HZ, OpticalBudgetConfig, OpticalBudgetError, clements_mzi_count,
    evaluate_optical_budget,
};
use recant_sim::tank_sweep::{ResonantClockConfig, evaluate_resonant_point};

use crate::pareto::{BreakevenValue, ParetoError};

/// Closed-form optical symbol rate `f_sym*` (Hz) where Photonic Clements MZI matches `adiabatic_e_op_j`.
pub fn photonic_vs_adiabatic_symbol_rate_breakeven(
    cfg: &OpticalBudgetConfig,
    adiabatic_e_op_j: f64,
) -> Result<BreakevenValue, ParetoError> {
    if !(adiabatic_e_op_j.is_finite() && adiabatic_e_op_j > 0.0) {
        return Err(ParetoError::InvalidPoint(
            "adiabatic_e_op_j must be finite and positive".into(),
        ));
    }
    let m = evaluate_optical_budget(cfg)?;
    let mzi_f = m.mzi_count as f64;
    let e_floor = (cfg.transceiver_energy_per_mode_j * (cfg.num_modes as f64)) / mzi_f;
    let p_static = m.p_laser_wallplug_w + m.p_tuning_w;
    if e_floor >= adiabatic_e_op_j {
        return Ok(BreakevenValue::Never);
    }
    if p_static == 0.0 {
        return Ok(BreakevenValue::Always);
    }
    let f_star = p_static / (mzi_f * (adiabatic_e_op_j - e_floor));
    if f_star == 0.0 {
        return Ok(BreakevenValue::Always);
    }
    if !f_star.is_finite() || f_star > MAX_SYMBOL_RATE_HZ {
        return Ok(BreakevenValue::Never);
    }
    Ok(BreakevenValue::At(f_star))
}

/// Largest optical depth `D in 1..=max_search_depth` where Photonic beats `adiabatic_e_op_j` with `fidelity >= min_fidelity`.
pub fn photonic_vs_adiabatic_max_depth(
    base: &OpticalBudgetConfig,
    max_search_depth: usize,
    adiabatic_e_op_j: f64,
    min_fidelity: f64,
) -> Result<Option<usize>, ParetoError> {
    if !(adiabatic_e_op_j.is_finite() && adiabatic_e_op_j > 0.0) {
        return Err(ParetoError::InvalidPoint(
            "adiabatic_e_op_j must be finite and positive".into(),
        ));
    }
    if !(min_fidelity.is_finite() && (0.0..=1.0).contains(&min_fidelity)) {
        return Err(ParetoError::InvalidPoint(
            "min_fidelity must lie in [0.0, 1.0]".into(),
        ));
    }
    let mut probe = *base;
    probe.optical_depth = 1;
    probe.validate()?;
    if max_search_depth == 0 {
        return Ok(None);
    }
    let mut best = None;
    for depth in 1..=max_search_depth {
        let mut cfg = *base;
        cfg.optical_depth = depth;
        match evaluate_optical_budget(&cfg) {
            Ok(m) => {
                if m.unitary_fidelity < min_fidelity {
                    break;
                }
                if m.e_op_j <= adiabatic_e_op_j {
                    best = Some(depth);
                }
            }
            Err(OpticalBudgetError::LossBudgetOverflow | OpticalBudgetError::InvalidDepth) => {
                break;
            }
            Err(err) => return Err(err.into()),
        }
    }
    Ok(best)
}

/// Minimum continuous symbols per mesh reconfiguration so amortized optical energy beats `target_e_op_j`.
pub fn photonic_amortized_batch_breakeven(
    cfg: &OpticalBudgetConfig,
    reconfig_time_s: f64,
    target_e_op_j: f64,
) -> Result<BreakevenValue, ParetoError> {
    if !(reconfig_time_s.is_finite() && reconfig_time_s >= 0.0) {
        return Err(ParetoError::InvalidPoint(
            "reconfig_time_s must be finite and non-negative".into(),
        ));
    }
    if !(target_e_op_j.is_finite() && target_e_op_j > 0.0) {
        return Err(ParetoError::InvalidPoint(
            "target_e_op_j must be finite and positive".into(),
        ));
    }
    let m = evaluate_optical_budget(cfg)?;
    if m.e_op_j >= target_e_op_j {
        return Ok(BreakevenValue::Never);
    }
    let reconfig_j = (m.p_tuning_w + m.p_laser_wallplug_w) * reconfig_time_s;
    if !reconfig_j.is_finite() {
        return Ok(BreakevenValue::Never);
    }
    if reconfig_j == 0.0 {
        return Ok(BreakevenValue::Always);
    }
    let mzi_count = clements_mzi_count(cfg.num_modes, cfg.optical_depth)? as f64;
    let margin_per_symbol_j = mzi_count * (target_e_op_j - m.e_op_j);
    if !(margin_per_symbol_j.is_finite() && margin_per_symbol_j > 0.0) {
        return Ok(BreakevenValue::Never);
    }
    let batch = (reconfig_j / margin_per_symbol_j).ceil();
    if !batch.is_finite() {
        return Ok(BreakevenValue::Never);
    }
    Ok(BreakevenValue::At(batch.max(1.0)))
}

/// Minimum resonant tank quality factor `Q*` where adiabatic energy/op beats `cmos_e_op_j`.
pub fn adiabatic_vs_cmos_tank_q_breakeven(
    base: &ResonantClockConfig,
    circulated_j_per_op: f64,
    cell_loss_j_per_op: f64,
    cmos_e_op_j: f64,
) -> Result<BreakevenValue, ParetoError> {
    base.validate()?;
    if !(circulated_j_per_op.is_finite()
        && circulated_j_per_op > 0.0
        && cell_loss_j_per_op.is_finite()
        && cell_loss_j_per_op >= 0.0
        && cmos_e_op_j.is_finite()
        && cmos_e_op_j > 0.0)
    {
        return Err(ParetoError::InvalidPoint(
            "breakeven energy parameters must be finite and valid".into(),
        ));
    }
    let eval_at = |q: f64| -> Result<f64, ParetoError> {
        let mut cfg = *base;
        cfg.q_tank = q;
        let pt = evaluate_resonant_point(&cfg, cfg.nominal_frequency_hz, 0.0, 0.0, true)?;
        Ok(cell_loss_j_per_op + (1.0 - pt.charge_recovery_efficiency) * circulated_j_per_op)
    };
    let (mut lo, mut hi) = (0.1_f64, 50_000.0_f64);
    if eval_at(lo)? <= cmos_e_op_j {
        return Ok(BreakevenValue::Always);
    }
    if eval_at(hi)? > cmos_e_op_j {
        return Ok(BreakevenValue::Never);
    }
    for _ in 0..64 {
        let mid = 0.5 * (lo + hi);
        if eval_at(mid)? <= cmos_e_op_j {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Ok(BreakevenValue::At(hi))
}
