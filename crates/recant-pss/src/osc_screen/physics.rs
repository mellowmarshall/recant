use super::{
    CornerKind, CornerLoad, CornerResult, MARGINAL_STARTUP_WARNING, MAX_FREQ_PULL_RISK,
    MAX_LEAKAGE_FRACTION_RISK, MIN_LOADED_Q_RISK, MIN_STARTUP_MARGIN, OscScreenSpec, TankInput,
};
use crate::Result;
use recant_em3d::{Family, Performance, ReferencePlane, Search, evaluate_with_plane, optimize};
use std::f64::consts::{PI, TAU};

pub(super) fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

pub(super) fn non_negative(v: f64) -> bool {
    v.is_finite() && v >= 0.0
}

pub(super) fn solve_osc_omega(l_eff: f64, c_shunt: f64, c_core: f64, r_on: f64) -> Result<f64> {
    let tau = r_on * c_core;
    let tau2 = tau * tau;
    let a = l_eff * c_shunt * tau2;
    let b = l_eff * (c_shunt + c_core) - tau2;
    let omega2 = if a == 0.0 {
        if !positive(b) {
            return Err("overdamped RC core load prevents LC resonance".into());
        }
        1.0 / b
    } else {
        let disc = (b * b + 4.0 * a).sqrt();
        if !positive(disc) {
            return Err("non-finite oscillator discriminant".into());
        }
        if b >= 0.0 {
            2.0 / (b + disc)
        } else {
            (-b + disc) / (2.0 * a)
        }
    };
    let omega = omega2.sqrt();
    if !positive(omega) {
        return Err("non-positive oscillator angular frequency".into());
    }
    Ok(omega)
}

pub(super) fn evaluate_corner(
    tank: &TankInput,
    load: &CornerLoad,
    c_shunt: f64,
) -> Result<CornerResult> {
    let omega = solve_osc_omega(tank.l_eff_h, c_shunt, load.c_core_f, load.r_on_eff_ohm)?;
    let f_osc_hz = omega / TAU;
    let alpha = omega * load.r_on_eff_ohm * load.c_core_f;
    let denom = 1.0 + alpha * alpha;
    let c_eff_f = c_shunt + load.c_core_f / denom;
    let g_tank = (omega * tank.l_eff_h * tank.q_eff).recip();
    let g_core = omega * omega * load.r_on_eff_ohm * load.c_core_f * load.c_core_f / denom;
    let g_eff = g_tank + g_core;
    if !positive(c_eff_f) || !positive(g_tank) || !positive(g_eff) {
        return Err(format!(
            "invalid loaded admittance at corner {}",
            load.corner.as_str()
        ));
    }
    let r_p_tank_ohm = g_tank.recip();
    let r_p_eff_ohm = g_eff.recip();
    let q_loaded = r_p_eff_ohm / (omega * tank.l_eff_h);
    let g_m_crit_s = g_eff;
    let m_start = load.g_m_start_s * r_p_eff_ohm;
    let startup_ok = m_start >= MIN_STARTUP_MARGIN;
    let hb_amplitude_ratio = if m_start > 1.0 {
        (1.0 - 1.0 / m_start).sqrt()
    } else {
        0.0
    };
    let hb_residual =
        ((omega * c_eff_f) - (omega * tank.l_eff_h).recip()).abs() / (omega * c_eff_f);
    let freq_pull = (f_osc_hz - tank.f_target_hz) / tank.f_target_hz;
    let freq_pull_ppm = freq_pull * 1e6;
    let amp = 0.5 * load.v_swing_v;
    let phases = tank.phases as f64;
    let cores = tank.n_cores as f64;
    let scale_fj = 1e15 / cores;
    let e_tank_1q_fj = phases * PI * c_eff_f * amp * amp / tank.q_eff * scale_fj;
    let e_core_ohmic_fj = phases * PI * g_core * amp * amp / omega * scale_fj;
    let e_leakage_fj = load.v_swing_v * load.i_leak_a / f_osc_hz * scale_fj;
    let e_total_fj = e_core_ohmic_fj + e_leakage_fj + e_tank_1q_fj;
    if ![
        f_osc_hz,
        r_p_tank_ohm,
        r_p_eff_ohm,
        q_loaded,
        g_m_crit_s,
        m_start,
        e_tank_1q_fj,
        e_total_fj,
    ]
    .into_iter()
    .all(positive)
        || ![
            freq_pull,
            hb_amplitude_ratio,
            hb_residual,
            e_core_ohmic_fj,
            e_leakage_fj,
        ]
        .into_iter()
        .all(|v| v.is_finite())
        || hb_residual > 1e-9
    {
        return Err(format!(
            "harmonic-balance evaluation failed at corner {}",
            load.corner.as_str()
        ));
    }
    let mut risk_reasons = Vec::new();
    if !startup_ok {
        risk_reasons.push(format!(
            "{}: startup margin {:.3} < {:.1}",
            load.corner.as_str(),
            m_start,
            MIN_STARTUP_MARGIN
        ));
    } else if m_start < MARGINAL_STARTUP_WARNING {
        risk_reasons.push(format!(
            "{}: marginal startup loop gain {:.3} < {:.1}",
            load.corner.as_str(),
            m_start,
            MARGINAL_STARTUP_WARNING
        ));
    }
    if q_loaded < MIN_LOADED_Q_RISK {
        risk_reasons.push(format!(
            "{}: loaded Q {:.3} < {:.1}",
            load.corner.as_str(),
            q_loaded,
            MIN_LOADED_Q_RISK
        ));
    }
    if freq_pull.abs() > MAX_FREQ_PULL_RISK {
        risk_reasons.push(format!(
            "{}: frequency pull {:.2}% exceeds 5%",
            load.corner.as_str(),
            freq_pull * 100.0
        ));
    }
    if e_leakage_fj > MAX_LEAKAGE_FRACTION_RISK * e_total_fj {
        risk_reasons.push(format!(
            "{}: leakage accounts for {:.1}% of total energy",
            load.corner.as_str(),
            100.0 * e_leakage_fj / e_total_fj
        ));
    }
    Ok(CornerResult {
        corner: load.corner,
        temp_c: load.temp_c,
        f_osc_hz,
        freq_pull,
        freq_pull_ppm,
        c_eff_f,
        r_p_tank_ohm,
        r_p_eff_ohm,
        q_loaded,
        g_m_crit_s,
        m_start,
        startup_ok,
        hb_amplitude_ratio,
        hb_residual,
        e_core_ohmic_fj,
        e_leakage_fj,
        e_tank_1q_fj,
        e_total_fj,
        corner_collapse_risk: !risk_reasons.is_empty(),
        risk_reasons,
    })
}

#[doc = "Couple an evaluated recant-em3d performance record to calibrated GF180 or 22FDX loads."]
pub fn calibrated_spec_from_perf(
    node: &str,
    perf: &Performance,
    plane: ReferencePlane,
    g_m_start_override_s: Option<f64>,
) -> Result<OscScreenSpec> {
    if perf.design.family == Family::Chip {
        return Err("calibrated osc-screen supports Air, Pcb or Package families".into());
    }
    let (v_swing, c_core_per_core_tt, r_on_per_core_tt, i_leak_tt_per_core) =
        match node.to_ascii_lowercase().as_str() {
            "gf180" | "gf180mcu" => (1.9, 81.4e-15, 220.0, 2.2e-9),
            "gf22fdx" | "22nm" | "22fdx" => (0.80, 18.0e-15, 310.0, 35.0e-9),
            _ => {
                return Err(format!(
                    "unsupported calibrated node {node}, use gf180 or gf22fdx"
                ));
            }
        };
    let f_hz = perf.f_hz;
    let unit_tank = TankInput::from_em3d(perf, 4, 1)?;
    let max_c_per_core = c_core_per_core_tt * 1.04;
    let n_cores = (unit_tank.c_total_f / max_c_per_core).floor().max(1.0) as u64;
    let tank = TankInput {
        n_cores,
        ..unit_tank
    };
    let w = TAU * f_hz;
    let g_tank_nom = (w * tank.l_eff_h * tank.q_eff).recip();
    let r_on_tt = r_on_per_core_tt / n_cores as f64;
    let c_core_tt = c_core_per_core_tt * n_cores as f64;
    let g_core_tt =
        w * w * r_on_tt * c_core_tt * c_core_tt / (1.0 + (w * r_on_tt * c_core_tt).powi(2));
    let gm_base = g_m_start_override_s.unwrap_or(3.0 * (g_tank_nom + g_core_tt));
    let corners = [
        (CornerKind::Tt, 27, 1.00, 1.00, 1.00, 1.00),
        (CornerKind::Ss, -40, 1.38, 1.04, 0.78, 0.25),
        (
            CornerKind::Ff,
            125,
            0.74,
            0.96,
            1.18,
            4.00 * ((125.0 - 27.0) / 35.0_f64).exp(),
        ),
    ]
    .map(
        |(corner, temp_c, r_mul, c_mul, gm_mul, leak_mul)| CornerLoad {
            corner,
            temp_c,
            r_on_eff_ohm: r_on_tt * r_mul,
            c_core_f: c_core_tt * c_mul,
            v_swing_v: v_swing,
            g_m_start_s: gm_base * gm_mul,
            i_leak_a: i_leak_tt_per_core * n_cores as f64 * leak_mul,
        },
    );
    let family_label = match perf.design.family {
        Family::Air => "Air",
        Family::Pcb => "Pcb",
        Family::Package => "Package",
        Family::Chip => "Chip",
    };
    let plane_label = match plane {
        ReferencePlane::KeepOut => "keepout",
        ReferencePlane::SolidCopper { .. } => "solid",
    };
    Ok(OscScreenSpec {
        node: if node.to_ascii_lowercase().starts_with("gf180") {
            "gf180".into()
        } else {
            "gf22fdx".into()
        },
        family: Some(family_label.into()),
        plane: Some(plane_label.into()),
        tank,
        corners,
    })
}

#[doc = "Couple a qualified winding from a precomputed EM3D search grid to GF180 or 22FDX loads."]
pub fn calibrated_spec_from_grid(
    node: &str,
    f_hz: f64,
    family: Family,
    plane: ReferencePlane,
    grid: &[Search],
    g_m_start_override_s: Option<f64>,
) -> Result<OscScreenSpec> {
    if family == Family::Chip {
        return Err("calibrated osc-screen supports Air, Pcb or Package families".into());
    }
    let best = grid
        .iter()
        .find(|s| s.family == family)
        .and_then(|s| s.best.as_ref())
        .ok_or_else(|| format!("no qualified {family:?} coil at {f_hz} Hz"))?;
    let perf = match plane {
        ReferencePlane::KeepOut => evaluate_with_plane(best.design, f_hz, ReferencePlane::KeepOut)?,
        ReferencePlane::SolidCopper { .. } => evaluate_with_plane(best.design, f_hz, plane)?,
    };
    calibrated_spec_from_perf(node, &perf, plane, g_m_start_override_s)
}

#[doc = "Couple a qualified recant-em3d winding to calibrated GF180 or 22FDX three-corner loads."]
pub fn calibrated_spec(
    node: &str,
    f_hz: f64,
    family: Family,
    plane: ReferencePlane,
    g_m_start_override_s: Option<f64>,
) -> Result<OscScreenSpec> {
    let grid = optimize(f_hz)?;
    calibrated_spec_from_grid(node, f_hz, family, plane, &grid, g_m_start_override_s)
}
