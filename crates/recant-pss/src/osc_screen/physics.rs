use super::{
    CornerKind, CornerLoad, CornerResult, LOW_Q_PULL_SCOPE_WARNING, MARGINAL_STARTUP_WARNING,
    MAX_FREQ_PULL_RISK, MAX_LEAKAGE_FRACTION_RISK, MIN_LOADED_Q_RISK, MIN_STARTUP_MARGIN,
    OscFamily, OscNode, OscPlane, OscScreenSpec, TankInput,
};
use crate::Result;
use recant_em3d::{Performance, ReferencePlane, Search, evaluate_with_plane, optimize_family};
use std::f64::consts::{PI, TAU};

#[doc = "Explicit frequency-pull scope label emitted in reports to clarify low-Q limitations."]
pub const FREQ_PULL_MODEL: &str =
    "linear_small_signal_lc_pull_only_nonlinear_harmonic_pull_unmodeled_below_q5";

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

#[doc = "Evaluate linear small-signal LC pull, loaded Q, Barkhausen startup margin and energy."]
#[doc = "Reported frequency pull is linear small-signal LC pull only; below Q_loaded < 5 nonlinear"]
#[doc = "large-signal harmonic pulling can exceed -10% and triggers low_q_collapse_risk."]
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
    let gm_crit_s = g_eff;
    let m_start = load.gm_start_s * r_p_eff_ohm;
    let startup_ok = m_start >= MIN_STARTUP_MARGIN;
    let hb_amplitude_ratio = if m_start > 1.0 {
        (1.0 - 1.0 / m_start).sqrt()
    } else {
        0.0
    };
    let hb_residual =
        ((omega * c_eff_f) - (omega * tank.l_eff_h).recip()).abs() / (omega * c_eff_f);
    let f_target = tank.f_target_hz as f64;
    let freq_pull = (f_osc_hz - f_target) / f_target;
    let freq_pull_pct = freq_pull * 100.0;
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
        gm_crit_s,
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
    let low_q_collapse_risk = q_loaded < LOW_Q_PULL_SCOPE_WARNING;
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
            "{}: severe low-Q collapse risk (Q_loaded {:.3} < {:.1}; nonlinear harmonic pull unmodeled below Q 5)",
            load.corner.as_str(),
            q_loaded,
            MIN_LOADED_Q_RISK
        ));
    } else if low_q_collapse_risk {
        risk_reasons.push(format!(
            "{}: low-Q collapse risk (Q_loaded {:.3} < {:.1}; nonlinear harmonic pull unmodeled)",
            load.corner.as_str(),
            q_loaded,
            LOW_Q_PULL_SCOPE_WARNING
        ));
    }
    if freq_pull.abs() > MAX_FREQ_PULL_RISK {
        risk_reasons.push(format!(
            "{}: frequency pull {:.2}% exceeds 5%",
            load.corner.as_str(),
            freq_pull_pct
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
        freq_pull_pct,
        freq_pull_ppm,
        c_eff_f,
        r_p_tank_ohm,
        r_p_eff_ohm,
        q_loaded,
        gm_start_s: load.gm_start_s,
        gm_crit_s,
        m_start,
        startup_ok,
        low_q_collapse_risk,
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

struct NodePreset {
    provenance: &'static str,
    v_swing_v: f64,
    c_core_per_core_f: [f64; 3],
    r_on_per_core_ohm: [f64; 3],
    i_leak_per_core_a: [f64; 3],
    gm_corner_scale: [f64; 3],
}

fn node_preset(node: OscNode) -> Result<NodePreset> {
    match node {
        OscNode::Gf180 => Ok(NodePreset {
            provenance: "[S] GF180_PSS_FREDKIN_SEED5_PRESET",
            v_swing_v: 1.9,
            c_core_per_core_f: [77.832e-15, 75.564e-15, 81.390e-15],
            r_on_per_core_ohm: [5530.0, 8350.0, 3680.0],
            i_leak_per_core_a: [8.7e-9, 4.1e-9, 92.1e-9],
            gm_corner_scale: [1.00, 0.78, 1.18],
        }),
        OscNode::Gf22Fdx => Ok(NodePreset {
            provenance: "[I] ANALYTICAL_ESTIMATE_22FDX",
            v_swing_v: 0.80,
            c_core_per_core_f: [18.0e-15, 18.0e-15 * 1.04, 18.0e-15 * 0.96],
            r_on_per_core_ohm: [6000.0, 6000.0 * 1.38, 6000.0 * 0.74],
            i_leak_per_core_a: [
                79.2e-9,
                79.2e-9 * 0.25,
                79.2e-9 * 4.00 * ((125.0 - 27.0) / 35.0_f64).exp(),
            ],
            gm_corner_scale: [1.00, 0.78, 1.18],
        }),
        OscNode::Custom => {
            Err("calibrated preset requires gf180 or gf22fdx; use --spec for custom".into())
        }
    }
}

#[doc = "Couple an evaluated recant-em3d performance record to anchored GF180 or 22FDX loads."]
#[doc = "Requires an explicit TT startup transconductance gm_start_tt_s in siemens."]
pub fn calibrated_spec_from_perf(
    node: OscNode,
    perf: &Performance,
    plane: ReferencePlane,
    gm_start_tt_s: f64,
    gm_source: &str,
) -> Result<OscScreenSpec> {
    if !positive(gm_start_tt_s) {
        return Err("explicit gm_start_tt_s must be positive finite".into());
    }
    if gm_source.trim().is_empty() {
        return Err("gm_source label must not be empty".into());
    }
    let family = OscFamily::try_from_em3d(perf.design.family)?;
    let preset = node_preset(node)?;
    let unit_tank = TankInput::from_em3d(perf, 4, 1)?;
    let max_c_per_core = preset.c_core_per_core_f.into_iter().fold(0.0_f64, f64::max);
    let count = (unit_tank.c_total_f / max_c_per_core).floor();
    if !positive(count) {
        return Err("tank capacitance cannot fit one calibrated core across corners".into());
    }
    let n_cores = count as u64;
    let tank = TankInput {
        n_cores,
        ..unit_tank
    };
    let n_f = n_cores as f64;
    let meta = [
        (CornerKind::Tt, 27),
        (CornerKind::Ss, -40),
        (CornerKind::Ff, 125),
    ];
    let corners = std::array::from_fn(|i| {
        let (corner, temp_c) = meta[i];
        CornerLoad {
            corner,
            temp_c,
            r_on_eff_ohm: preset.r_on_per_core_ohm[i] / n_f,
            c_core_f: preset.c_core_per_core_f[i] * n_f,
            v_swing_v: preset.v_swing_v,
            gm_start_s: gm_start_tt_s * preset.gm_corner_scale[i],
            i_leak_a: preset.i_leak_per_core_a[i] * n_f,
        }
    });
    let plane_label = match plane {
        ReferencePlane::KeepOut => OscPlane::KeepOut,
        ReferencePlane::SolidCopper { .. } => OscPlane::Solid,
    };
    Ok(OscScreenSpec {
        node,
        family: Some(family),
        plane: Some(plane_label),
        gm_source: gm_source.to_owned(),
        load_provenance: preset.provenance.to_owned(),
        tank,
        corners,
        exact_l_nh: None,
        exact_c_pf: None,
    })
}

#[doc = "Couple a qualified winding from a precomputed EM3D search grid to GF180 or 22FDX loads."]
pub fn calibrated_spec_from_grid(
    node: OscNode,
    f_hz: u64,
    family: OscFamily,
    plane: ReferencePlane,
    grid: &[Search],
    gm_start_tt_s: f64,
) -> Result<OscScreenSpec> {
    let best = grid
        .iter()
        .find(|s| s.family == family.em3d())
        .and_then(|s| s.best.as_ref())
        .ok_or_else(|| format!("no qualified {} coil at {f_hz} Hz", family.as_str()))?;
    let perf = evaluate_with_plane(best.design, f_hz as f64, plane)?;
    calibrated_spec_from_perf(node, &perf, plane, gm_start_tt_s, "explicit_api")
}

#[doc = "Search one requested winding family and couple it to anchored GF180 or 22FDX loads."]
pub fn calibrated_spec(
    node: OscNode,
    f_hz: u64,
    family: OscFamily,
    plane: ReferencePlane,
    gm_start_tt_s: f64,
) -> Result<OscScreenSpec> {
    let search = optimize_family(family.em3d(), f_hz as f64)?;
    let best = search
        .best
        .ok_or_else(|| format!("no qualified {} coil at {f_hz} Hz", family.as_str()))?;
    let perf = evaluate_with_plane(best.design, f_hz as f64, plane)?;
    calibrated_spec_from_perf(node, &perf, plane, gm_start_tt_s, "explicit_api")
}
