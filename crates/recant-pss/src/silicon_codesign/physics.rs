use super::gates::evaluate_corner_gates;
use super::lab::compute_asta_fingerprint;
use super::{AstaInput, SiliconCodesignInput, SiliconCodesignReport};
use crate::Result;
use crate::osc_screen::{
    CornerKind, CornerLoad, CornerResult, OscFamily, OscPlane, OscScreenSpec, TankInput,
    analyze as osc_analyze,
};
use recant_em3d::{Geometry, Performance, ReferencePlane};
use std::f64::consts::{PI, TAU};

const GM_CORNER_SCALE: [f64; 3] = [1.00, 0.78, 1.18];
#[doc = "Data-modulation fraction of unloaded lock bandwidth above which a warning is emitted."]
pub const DATA_MODULATION_WARN_RATIO: f64 = 0.5;
#[doc = "Explicit tank-loss and sustainer energy convention string emitted in reports."]
pub const TANK_LOSS_CONVENTION: &str = "exact_sinusoidal_peak_half_vdd_pi_over_4_cv2_over_q_plus_asta_sustainer_frac (A-STA resonant_q uses 2x conservative pi/2*C*V^2/Q)";

fn positive(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

#[doc = "Optimized EM3D coil geometry and exact port parameters for one coupled point."]
#[derive(Clone, Debug)]
pub struct CoilSummary {
    #[doc = "Resonator fabrication family."]
    pub family: OscFamily,
    #[doc = "Magnetic reference plane mode."]
    pub plane: OscPlane,
    #[doc = "Exact copper plane separation height in micrometres when solid copper is active."]
    pub plane_height_um: Option<f64>,
    #[doc = "Exact copper plane thickness in micrometres when solid copper is active."]
    pub plane_thickness_um: Option<f64>,
    #[doc = "Selected EM3D winding geometry."]
    pub geometry: Geometry,
    #[doc = "Series port inductance in henries."]
    pub l_h: f64,
    #[doc = "Effective parallel port inductance in henries."]
    pub l_eff_h: f64,
    #[doc = "Effective parallel port inductance in nanohenries."]
    pub l_eff_nh: f64,
    #[doc = "Unshunted winding quality factor."]
    pub q_winding: f64,
    #[doc = "Effective unloaded port quality factor including plane and shunt losses."]
    pub q_eff: f64,
    #[doc = "Total series resistance R_s in ohms."]
    pub r_s_ohm: f64,
    #[doc = "AC copper winding resistance in ohms."]
    pub r_ac_cu_ohm: f64,
    #[doc = "Eddy-current plane resistance R_plane in ohms (zero for keepout)."]
    pub r_plane_ohm: f64,
    #[doc = "Self-resonance frequency in hertz."]
    pub f_srf_hz: f64,
    #[doc = "Self-resonance frequency in megahertz."]
    pub srf_mhz: f64,
    #[doc = "Total tuned per-phase tank capacitance C_res in farads."]
    pub c_res_f: f64,
    #[doc = "Total tuned per-phase tank capacitance C_res in picofarads."]
    pub c_res_pf: f64,
    #[doc = "Lossless external shunt tuning capacitance per phase C_res - N_macros * C_macro in farads."]
    pub c_shunt_f: f64,
}

#[doc = "Per-corner coupled silicon-to-coil electrical load, oscillator margin, timing, and energy."]
#[derive(Clone, Debug, PartialEq)]
pub struct SiliconCornerResult {
    #[doc = "Underlying osc_screen corner analysis metrics."]
    pub osc: CornerResult,
    #[doc = "Derived per-macro effective series switch resistance in ohms."]
    pub r_on_macro_ohm: f64,
    #[doc = "Derived parallel-array effective series switch resistance R_on_macro / N_macros in ohms."]
    pub r_on_eff_ohm: f64,
    #[doc = "Total array core capacitance N_macros * C_macro_phase per tank phase in farads."]
    pub c_core_f: f64,
    #[doc = "Derived per-macro static leakage current in amperes."]
    pub i_leak_macro_a: f64,
    #[doc = "Derived total array static leakage current in amperes."]
    pub i_leak_array_a: f64,
    #[doc = "Operating peak-to-peak clock voltage swing in volts."]
    pub v_swing_v: f64,
    #[doc = "Loaded phase-lock headroom (2 / Q_loaded) - post_trim_delta_c_over_c."]
    pub lock_margin_loaded: f64,
    #[doc = "Operating-frequency adiabatic ramp ratio max(tau / T_ramp_op, tau / T_ramp_target)."]
    pub rc_to_tramp_op: f64,
    #[doc = "Recomputed operating charge-recovery timing slack in seconds."]
    pub recovery_slack_op_s: f64,
    #[doc = "True when operating-frequency A-STA timing checks pass for this corner."]
    pub timing_ok: bool,
    #[doc = "Re-evaluated EM3D self-resonance frequency at pulled f_osc_hz, if valid."]
    pub em3d_f_srf_at_osc_hz: Option<f64>,
    #[doc = "True when pulled f_osc_hz satisfies EM3D validity, 2x SRF guard, and <= 5% pull."]
    pub srf_pull_ok: bool,
    #[doc = "Diagnostic reason when srf_pull_ok is false."]
    pub srf_pull_reason: Option<String>,
    #[doc = "Coupled per-macro dynamic ohmic energy per cycle in fJ."]
    pub e_macro_dynamic_fj: f64,
    #[doc = "Coupled per-macro static leakage energy per cycle in fJ."]
    pub e_macro_leakage_fj: f64,
    #[doc = "Coupled passive tank 1/Q energy share per macro per cycle in fJ."]
    pub e_tank_per_macro_fj: f64,
    #[doc = "Active sustainer overhead per macro per cycle matching A-STA fraction, in fJ."]
    pub e_sustainer_per_macro_fj: f64,
    #[doc = "Coupled total energy (dynamic + leakage + tank + sustainer) per macro per cycle in fJ."]
    pub e_total_per_macro_fj: f64,
    #[doc = "Source A-STA dynamic energy per cycle at (f_ref, V_ref) in fJ."]
    pub asta_ref_dynamic_fj: f64,
    #[doc = "Source A-STA static leakage energy per cycle at (f_ref, V_ref) in fJ."]
    pub asta_ref_leakage_fj: f64,
}

pub(super) struct CoupledSetup {
    pub coil: CoilSummary,
    pub plane: ReferencePlane,
    pub f_target_hz: u64,
    pub v_swing_v: f64,
    pub gm_start_tt_s: f64,
    pub gm_source: String,
    pub asta_fingerprint: String,
    pub n_macros: u64,
    pub spec: OscScreenSpec,
    pub r_on_macro_ohm: [f64; 3],
    pub i_leak_macro_a: [f64; 3],
}

#[doc = "Size array capacity N_macros = floor(C_res / C_macro_phase) with ULP decrement guard."]
pub fn size_macro_array(c_res_f: f64, c_macro_phase_f: f64) -> Result<u64> {
    if !positive(c_res_f) || !positive(c_macro_phase_f) || c_res_f < c_macro_phase_f {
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

#[doc = "Invert exact 4-phase sinusoidal RC dissipation E = pi*C*V^2 * alpha/(1+alpha^2) at (f_ref, V_ref)."]
pub fn derive_r_on_macro_ohm(
    e_dyn_ref_j: f64,
    f_ref_hz: u64,
    v_ref_v: f64,
    c_macro_phase_f: f64,
) -> Result<f64> {
    if !e_dyn_ref_j.is_finite()
        || e_dyn_ref_j < 0.0
        || f_ref_hz == 0
        || !positive(v_ref_v)
        || !positive(c_macro_phase_f)
    {
        return Err("invalid A-STA reference energy or capacitance parameters".into());
    }
    if e_dyn_ref_j == 0.0 {
        return Ok(0.0);
    }
    let denom = PI * c_macro_phase_f * v_ref_v * v_ref_v;
    let k = e_dyn_ref_j / denom;
    if !k.is_finite() || k >= 0.5 {
        return Err(format!(
            "A-STA dynamic energy {:.3e} J exceeds passive 4-phase sinusoidal RC ceiling {:.3e} J",
            e_dyn_ref_j,
            0.5 * denom
        ));
    }
    let disc = (1.0 - 4.0 * k * k).sqrt();
    let alpha_ref = (2.0 * k) / (1.0 + disc);
    let r_on = alpha_ref / (TAU * f_ref_hz as f64 * c_macro_phase_f);
    if !r_on.is_finite() || r_on < 0.0 {
        return Err("derived non-finite macro switch resistance".into());
    }
    Ok(r_on)
}

fn infer_cmos_ref_per_macro_fj(asta: &AstaInput) -> Result<(f64, f64)> {
    let rq = &asta.resonant_q;
    let cmos_ref_j_per_op = rq.total_energy_j_per_op * rq.cmos_advantage_x;
    if !positive(cmos_ref_j_per_op) {
        return Err("invalid A-STA CMOS reference energy per op".into());
    }
    let tt_dyn = asta.corners[0].dynamic_energy_j_per_cycle;
    let worst_leak = asta
        .corners
        .iter()
        .map(|c| c.leakage_energy_j_per_cycle)
        .fold(0.0_f64, f64::max);
    let logic_macro_j = tt_dyn + worst_leak;
    let useful_ops = if positive(logic_macro_j) && positive(rq.logic_energy_j_per_op) {
        logic_macro_j / rq.logic_energy_j_per_op
    } else if positive(rq.tank_loss_j_per_op) {
        let sust_frac = asta.sustainer_overhead_frac();
        let v_ref = asta.node.ref_vdd_v();
        let reactive_macro = (PI / 2.0) * rq.total_tank_cap_f * v_ref * v_ref;
        let denom = rq.q_breakeven * (cmos_ref_j_per_op - rq.logic_energy_j_per_op);
        if !positive(denom) {
            return Err("cannot infer A-STA useful_ops from zero-logic resonant_q summary".into());
        }
        reactive_macro * (1.0 + sust_frac) / denom
    } else {
        return Err("cannot infer A-STA useful_ops from resonant_q summary".into());
    };
    let cmos_ref_macro_fj = useful_ops * cmos_ref_j_per_op * 1e15;
    if !positive(useful_ops) || !positive(cmos_ref_macro_fj) {
        return Err("inferred non-positive A-STA useful_ops or CMOS macro reference".into());
    }
    Ok((useful_ops, cmos_ref_macro_fj))
}

fn resolved_plane_um(input: &SiliconCodesignInput) -> (OscPlane, Option<f64>, Option<f64>) {
    match input.plane {
        ReferencePlane::KeepOut => (OscPlane::KeepOut, None, None),
        ReferencePlane::SolidCopper {
            height_m,
            thickness_m,
        } => {
            let (h_um, t_um) = match input.exact_plane_um {
                Some((hb, hu, tb, tu))
                    if hb == height_m.to_bits() && tb == thickness_m.to_bits() =>
                {
                    (hu, tu)
                }
                _ => (height_m * 1e6, thickness_m * 1e6),
            };
            (OscPlane::Solid, Some(h_um), Some(t_um))
        }
    }
}

pub(super) fn build_coupled_setup(
    input: &SiliconCodesignInput,
    perf: &Performance,
) -> Result<CoupledSetup> {
    if !positive(input.gm_start_tt_s) {
        return Err("explicit gm_start_tt_s must be positive finite".into());
    }
    if input.gm_source.trim().is_empty() {
        return Err("gm_source label must not be empty".into());
    }
    let perf_family = OscFamily::try_from_em3d(perf.design.family)?;
    if perf_family != input.family {
        return Err(format!(
            "EM3D performance family {} does not match requested family {}",
            perf_family.as_str(),
            input.family.as_str()
        ));
    }
    let v_swing_v = input.resolved_v_swing_v()?;
    let unit_tank = TankInput::from_em3d(perf, 4, 1)?;
    if unit_tank.f_target_hz != input.f_target_hz {
        return Err(format!(
            "EM3D performance frequency {} Hz does not match target {} Hz",
            unit_tank.f_target_hz, input.f_target_hz
        ));
    }
    let c_macro_phase_f = input.asta.c_macro_phase_f();
    let n_macros = size_macro_array(unit_tank.c_total_f, c_macro_phase_f)?;
    let n_f = n_macros as f64;
    let c_shunt_f = unit_tank.c_total_f - n_f * c_macro_phase_f;
    if !c_shunt_f.is_finite() || c_shunt_f < 0.0 {
        return Err("array sizing exceeded tank capacitance".into());
    }
    let tank = TankInput {
        n_cores: n_macros,
        ..unit_tank
    };
    let f_ref = input.asta.node.ref_freq_hz();
    let v_ref = input.asta.node.ref_vdd_v();
    let mut r_on_macro_ohm = [0.0_f64; 3];
    let mut i_leak_macro_a = [0.0_f64; 3];
    let mut loads = Vec::with_capacity(3);
    for (idx, c) in input.asta.corners.iter().enumerate() {
        let r_macro =
            derive_r_on_macro_ohm(c.dynamic_energy_j_per_cycle, f_ref, v_ref, c_macro_phase_f)?;
        let p_leak_macro = c.leakage_energy_j_per_cycle * f_ref as f64;
        let i_leak_macro = p_leak_macro / v_swing_v;
        if !i_leak_macro.is_finite() || i_leak_macro < 0.0 {
            return Err(format!(
                "invalid derived leakage current at corner {}",
                c.corner.as_str()
            ));
        }
        r_on_macro_ohm[idx] = r_macro;
        i_leak_macro_a[idx] = i_leak_macro;
        loads.push(CornerLoad {
            corner: c.corner,
            temp_c: c.temp_c.round() as i32,
            r_on_eff_ohm: r_macro / n_f,
            c_core_f: c_macro_phase_f * n_f,
            v_swing_v,
            gm_start_s: input.gm_start_tt_s * GM_CORNER_SCALE[idx],
            i_leak_a: i_leak_macro * n_f,
        });
    }
    let corners: [CornerLoad; 3] = loads
        .try_into()
        .map_err(|_| "expected exactly 3 A-STA corners")?;
    let (plane_label, plane_height_um, plane_thickness_um) = resolved_plane_um(input);
    let coil = CoilSummary {
        family: input.family,
        plane: plane_label,
        plane_height_um,
        plane_thickness_um,
        geometry: perf.design,
        l_h: perf.l_h,
        l_eff_h: tank.l_eff_h,
        l_eff_nh: tank.l_eff_h * 1e9,
        q_winding: perf.q_winding,
        q_eff: perf.q_eff,
        r_s_ohm: perf.r_ac_ohm,
        r_ac_cu_ohm: perf.r_ac_cu_ohm,
        r_plane_ohm: perf.r_plane_ohm,
        f_srf_hz: perf.f_srf_hz,
        srf_mhz: perf.f_srf_hz / 1e6,
        c_res_f: tank.c_total_f,
        c_res_pf: tank.c_total_f * 1e12,
        c_shunt_f,
    };
    let spec = OscScreenSpec {
        node: input.asta.node.osc_node(),
        family: Some(input.family),
        plane: Some(plane_label),
        gm_source: input.gm_source.clone(),
        load_provenance: format!("ASTA:{}", input.asta.provenance),
        tank,
        corners,
        exact_l_nh: None,
        exact_c_pf: None,
    };
    let asta_fingerprint = compute_asta_fingerprint(&input.asta, &input.gm_source, v_swing_v)?;
    Ok(CoupledSetup {
        coil,
        plane: input.plane,
        f_target_hz: input.f_target_hz,
        v_swing_v,
        gm_start_tt_s: input.gm_start_tt_s,
        gm_source: input.gm_source.clone(),
        asta_fingerprint,
        n_macros,
        spec,
        r_on_macro_ohm,
        i_leak_macro_a,
    })
}

pub(super) fn evaluate_from_setup(
    asta: &AstaInput,
    setup: &CoupledSetup,
) -> Result<SiliconCodesignReport> {
    let osc = osc_analyze(&setup.spec)?;
    let delta_c = asta.balance.post_trim_delta_c_over_c;
    let lock_limit_unloaded = 2.0 / setup.coil.q_eff;
    let lock_margin_unloaded = lock_limit_unloaded - delta_c;
    let lock_passed = delta_c < lock_limit_unloaded;
    let data_mod = asta.balance.data_modulation_frac;
    let data_modulation_ratio_unloaded = data_mod / lock_limit_unloaded;
    let data_modulation_warning = data_modulation_ratio_unloaded >= DATA_MODULATION_WARN_RATIO;
    let mut warnings = Vec::new();
    if data_modulation_warning {
        warnings.push(format!(
            "data_modulation_frac {:.4}% is {:.2}x of unloaded lock bandwidth 2/Q_eff ({:.4}%)",
            data_mod * 100.0,
            data_modulation_ratio_unloaded,
            lock_limit_unloaded * 100.0
        ));
    }
    let sustainer_overhead_frac = asta.sustainer_overhead_frac();
    let mut corners = Vec::with_capacity(3);
    let mut min_lock_margin_loaded = f64::INFINITY;
    let mut worst_rc_to_tramp_op = 0.0_f64;
    let mut min_recovery_slack_op_s = f64::INFINITY;
    let mut timing_passed = true;
    let mut coil_srf_pull_passed = true;
    let mut srf_pull_reasons = Vec::new();
    let mut worst_total_fj = 0.0_f64;
    let mut worst_energy_corner = CornerKind::Tt;

    for (idx, osc_c) in osc.corners.iter().enumerate() {
        let load = setup.spec.corners[idx];
        let asta_c = asta.corners[idx];
        let lock_margin_loaded = (2.0 / osc_c.q_loaded) - delta_c;
        min_lock_margin_loaded = min_lock_margin_loaded.min(lock_margin_loaded);
        let gate = evaluate_corner_gates(
            asta,
            idx,
            osc_c,
            setup.coil.geometry,
            setup.coil.f_srf_hz,
            setup.f_target_hz,
            setup.plane,
        );
        worst_rc_to_tramp_op = worst_rc_to_tramp_op.max(gate.rc_to_tramp_op);
        min_recovery_slack_op_s = min_recovery_slack_op_s.min(gate.recovery_slack_op_s);
        timing_passed &= gate.timing_ok;
        coil_srf_pull_passed &= gate.srf_pull_ok;
        if let Some(ref reason) = gate.srf_pull_reason {
            srf_pull_reasons.push(reason.clone());
        }
        let e_sustainer = osc_c.e_tank_1q_fj * sustainer_overhead_frac;
        let e_total = osc_c.e_core_ohmic_fj + osc_c.e_leakage_fj + osc_c.e_tank_1q_fj + e_sustainer;
        if e_total >= worst_total_fj {
            worst_total_fj = e_total;
            worst_energy_corner = osc_c.corner;
        }
        corners.push(SiliconCornerResult {
            osc: osc_c.clone(),
            r_on_macro_ohm: setup.r_on_macro_ohm[idx],
            r_on_eff_ohm: load.r_on_eff_ohm,
            c_core_f: load.c_core_f,
            i_leak_macro_a: setup.i_leak_macro_a[idx],
            i_leak_array_a: load.i_leak_a,
            v_swing_v: load.v_swing_v,
            lock_margin_loaded,
            rc_to_tramp_op: gate.rc_to_tramp_op,
            recovery_slack_op_s: gate.recovery_slack_op_s,
            timing_ok: gate.timing_ok,
            em3d_f_srf_at_osc_hz: gate.em3d_f_srf_at_osc_hz,
            srf_pull_ok: gate.srf_pull_ok,
            srf_pull_reason: gate.srf_pull_reason,
            e_macro_dynamic_fj: osc_c.e_core_ohmic_fj,
            e_macro_leakage_fj: osc_c.e_leakage_fj,
            e_tank_per_macro_fj: osc_c.e_tank_1q_fj,
            e_sustainer_per_macro_fj: e_sustainer,
            e_total_per_macro_fj: e_total,
            asta_ref_dynamic_fj: asta_c.dynamic_energy_j_per_cycle * 1e15,
            asta_ref_leakage_fj: asta_c.leakage_energy_j_per_cycle * 1e15,
        });
    }
    let (useful_ops_inferred, cmos_ref_per_macro_fj) = infer_cmos_ref_per_macro_fj(asta)?;
    let cmos_advantage_recomputed_x = cmos_ref_per_macro_fj / worst_total_fj;
    if !positive(worst_total_fj) || !positive(cmos_advantage_recomputed_x) {
        return Err("invalid recomputed coupled energy or CMOS advantage".into());
    }
    let passed = lock_passed && osc.startup_passed && timing_passed && coil_srf_pull_passed;
    Ok(SiliconCodesignReport {
        asta: asta.clone(),
        asta_fingerprint: setup.asta_fingerprint.clone(),
        coil: setup.coil.clone(),
        f_target_hz: setup.f_target_hz,
        v_swing_v: setup.v_swing_v,
        gm_start_tt_s: setup.gm_start_tt_s,
        gm_source: setup.gm_source.clone(),
        n_macros: setup.n_macros,
        sustainer_overhead_frac,
        lock_limit_unloaded,
        lock_passed,
        lock_margin_unloaded,
        lock_margin_loaded: min_lock_margin_loaded,
        data_modulation_ratio_unloaded,
        data_modulation_warning,
        worst_rc_to_tramp_op,
        min_recovery_slack_op_s,
        timing_passed,
        coil_srf_pull_passed,
        srf_pull_reasons,
        useful_ops_inferred,
        cmos_ref_per_macro_fj,
        worst_energy_corner,
        worst_corner_total_per_macro_fj: worst_total_fj,
        cmos_advantage_recomputed_x,
        osc,
        corners,
        passed,
        warnings,
        lab_logged: None,
    })
}
