use super::{
    SiliconCodesignInput, SiliconCodesignReport, SiliconCornerResult, TANK_LOSS_CONVENTION,
    read_asta_input, screen_and_log,
};
use crate::Result;
use crate::osc_screen::{
    FREQ_PULL_MODEL, OscFamily, OscPlane, parse_mhz_to_exact_hz, parse_scaled_decimal,
};
use recant_em3d::ReferencePlane;
use serde_json::{Value, json};
use std::{env, path::PathBuf};

const USAGE: &str = "recant-pss silicon-codesign --asta-json FILE|- --ref-freq-mhz R --gm-start-ms G [--freq-mhz F]
  [--family air|pcb|package] [--plane keepout|solid] [--height-um H] [--thickness-um T]
  [--v-swing-v V] [--lab-root DIR] [--log-lab]
  Couple post-layout recant.asta.v1 silicon reports directly into exact Dodd-Deeds EM3D coils,
  phase-lock (DeltaC/C < 2/Q_eff), operating A-STA timing (tau/T_ramp_op <= 0.12), pulled-f_osc
  EM3D/SRF/pull checks (<= 5%), Barkhausen startup closure (M_start >= 1.5), and recant-lab.
  Requires explicit --asta-json, --ref-freq-mhz (A-STA characterization clock), and --gm-start-ms.
  --height-um and --thickness-um require --plane solid.
  --v-swing-v must match the A-STA characterized V_ref within 1e-6 V.
  Uses the local lab.db when present. An explicit DIR must contain lab.db unless --log-lab initializes a clean cold directory.";

impl SiliconCornerResult {
    fn json(&self) -> Value {
        json!({
            "corner": self.osc.corner.as_str(),
            "temp_c": self.osc.temp_c,
            "f_osc_hz": self.osc.f_osc_hz,
            "freq_pull": self.osc.freq_pull,
            "freq_pull_pct": self.osc.freq_pull_pct,
            "freq_pull_ppm": self.osc.freq_pull_ppm,
            "c_eff_f": self.osc.c_eff_f,
            "r_p_tank_ohm": self.osc.r_p_tank_ohm,
            "r_p_eff_ohm": self.osc.r_p_eff_ohm,
            "q_loaded": self.osc.q_loaded,
            "gm_start_s": self.osc.gm_start_s,
            "gm_crit_s": self.osc.gm_crit_s,
            "m_start": self.osc.m_start,
            "startup_ok": self.osc.startup_ok,
            "low_q_collapse_risk": self.osc.low_q_collapse_risk,
            "hb_amplitude_ratio": self.osc.hb_amplitude_ratio,
            "hb_residual": self.osc.hb_residual,
            "r_on_macro_ohm": self.r_on_macro_ohm,
            "r_on_eff_ohm": self.r_on_eff_ohm,
            "c_core_f": self.c_core_f,
            "i_leak_macro_a": self.i_leak_macro_a,
            "i_leak_array_a": self.i_leak_array_a,
            "v_swing_v": self.v_swing_v,
            "lock_margin_loaded": self.lock_margin_loaded,
            "rc_to_tramp_op": self.rc_to_tramp_op,
            "recovery_slack_op_s": self.recovery_slack_op_s,
            "timing_ok": self.timing_ok,
            "em3d_f_srf_at_osc_hz": self.em3d_f_srf_at_osc_hz,
            "srf_pull_ok": self.srf_pull_ok,
            "srf_pull_reason": self.srf_pull_reason,
            "e_macro_dynamic_fj": self.e_macro_dynamic_fj,
            "e_macro_leakage_fj": self.e_macro_leakage_fj,
            "e_tank_per_macro_fj": self.e_tank_per_macro_fj,
            "e_sustainer_per_macro_fj": self.e_sustainer_per_macro_fj,
            "e_total_per_macro_fj": self.e_total_per_macro_fj,
            "asta_ref_dynamic_fj": self.asta_ref_dynamic_fj,
            "asta_ref_leakage_fj": self.asta_ref_leakage_fj,
            "corner_collapse_risk": self.osc.corner_collapse_risk,
            "risk_reasons": self.osc.risk_reasons
        })
    }
}

impl SiliconCodesignReport {
    #[doc = "Return deterministic JSON for this coupled silicon-to-coil co-design report."]
    pub fn json(&self) -> Value {
        let mut out = json!({
            "schema_version": "recant.silicon_codesign.v1",
            "macro": {
                "name": self.asta.name,
                "node": self.asta.node.as_str(),
                "pdk": self.asta.node.pdk_str(),
                "provenance": self.asta.provenance,
                "arithmetic": self.asta.arithmetic,
                "asta_fingerprint": self.asta_fingerprint,
                "f_ref_hz": self.ref_freq_hz,
                "t_ramp_ref_s": self.t_ramp_ref_s,
                "v_ref_v": self.v_swing_v,
                "c_macro_phase_f": self.asta.c_macro_phase_f(),
                "trimmed_cap_f": self.asta.balance.trimmed_cap_f,
                "post_trim_delta_c_over_c": self.asta.balance.post_trim_delta_c_over_c,
                "data_modulation_frac": self.asta.balance.data_modulation_frac,
                "useful_ops_inferred": self.useful_ops_inferred,
                "cmos_ref_per_macro_fj": self.cmos_ref_per_macro_fj,
                "asta_cmos_advantage_x": self.asta.resonant_q.cmos_advantage_x
            },
            "coil": {
                "family": self.coil.family.as_str(),
                "plane": self.coil.plane.as_str(),
                "plane_height_um": self.coil.plane_height_um,
                "plane_thickness_um": self.coil.plane_thickness_um,
                "geometry": self.coil.geometry,
                "l_h": self.coil.l_h,
                "l_eff_h": self.coil.l_eff_h,
                "l_eff_nh": self.coil.l_eff_nh,
                "q_winding": self.coil.q_winding,
                "q_eff": self.coil.q_eff,
                "r_s_ohm": self.coil.r_s_ohm,
                "r_ac_cu_ohm": self.coil.r_ac_cu_ohm,
                "r_plane_ohm": self.coil.r_plane_ohm,
                "f_srf_hz": self.coil.f_srf_hz,
                "srf_mhz": self.coil.srf_mhz,
                "c_res_f": self.coil.c_res_f,
                "c_res_pf": self.coil.c_res_pf,
                "c_shunt_f": self.coil.c_shunt_f
            },
            "f_target_hz": self.f_target_hz,
            "v_swing_v": self.v_swing_v,
            "gm_start_tt_s": self.gm_start_tt_s,
            "gm_source": self.gm_source,
            "freq_pull_model": FREQ_PULL_MODEL,
            "tank_loss_convention": TANK_LOSS_CONVENTION,
            "sustainer_overhead_frac": self.sustainer_overhead_frac,
            "n_macros": self.n_macros,
            "lock_limit_unloaded": self.lock_limit_unloaded,
            "lock_passed": self.lock_passed,
            "lock_margin_unloaded": self.lock_margin_unloaded,
            "lock_margin_loaded": self.lock_margin_loaded,
            "data_modulation_frac": self.asta.balance.data_modulation_frac,
            "data_modulation_ratio_unloaded": self.data_modulation_ratio_unloaded,
            "data_modulation_warning": self.data_modulation_warning,
            "worst_rc_to_tramp_op": self.worst_rc_to_tramp_op,
            "min_recovery_slack_op_s": self.min_recovery_slack_op_s,
            "timing_passed": self.timing_passed,
            "coil_srf_pull_passed": self.coil_srf_pull_passed,
            "srf_pull_reasons": self.srf_pull_reasons,
            "startup_passed": self.osc.startup_passed,
            "passed": self.passed,
            "min_startup_margin": self.osc.min_startup_margin,
            "worst_startup_corner": self.osc.worst_startup_corner.as_str(),
            "worst_energy_corner": self.worst_energy_corner.as_str(),
            "max_abs_freq_pull": self.osc.max_abs_freq_pull,
            "corner_freq_spread": self.osc.corner_freq_spread,
            "low_q_collapse_risk": self.osc.low_q_collapse_risk,
            "corner_collapse_risk": self.osc.corner_collapse_risk,
            "collapse_reasons": self.osc.collapse_reasons,
            "warnings": self.warnings,
            "worst_corner_total_per_macro_fj": self.worst_corner_total_per_macro_fj,
            "cmos_advantage_recomputed_x": self.cmos_advantage_recomputed_x,
            "corners": self.corners.iter().map(SiliconCornerResult::json).collect::<Vec<_>>()
        });
        if let Some(ref receipt) = self.lab_logged {
            out["lab_logged"] = json!({
                "run_id": receipt.run_id,
                "changed": receipt.changed,
                "preserved": receipt.preserved
            });
        }
        out
    }
}

fn parse_pos_scaled(raw: &str, exp10: i32, flag: &str) -> Result<f64> {
    let base: f64 = raw
        .trim()
        .parse()
        .map_err(|_| format!("invalid {flag} value"))?;
    if !base.is_finite() || base <= 0.0 {
        return Err(format!("{flag} must be positive finite"));
    }
    let scaled = parse_scaled_decimal(raw, exp10)?;
    if !scaled.is_finite() || scaled <= 0.0 {
        return Err(format!("{flag} must be positive finite"));
    }
    Ok(scaled)
}

pub(crate) fn cli(mut args: impl Iterator<Item = String>) -> Result<String> {
    let mut asta_path = None;
    let mut ref_freq_mhz_raw = None;
    let mut gm_start_ms_raw = None;
    let mut freq_mhz_raw = None;
    let mut family = None;
    let mut plane_kind = None;
    let mut height_um_raw = None;
    let mut thickness_um_raw = None;
    let mut v_swing_v_raw = None;
    let mut lab_root = None;
    let mut log_lab = false;

    while let Some(key) = args.next() {
        match key.as_str() {
            "-h" | "--help" => return Ok(USAGE.into()),
            "--log-lab" if !log_lab => log_lab = true,
            "--asta-json" | "--ref-freq-mhz" | "--gm-start-ms" | "--freq-mhz" | "--family"
            | "--plane" | "--height-um" | "--thickness-um" | "--v-swing-v" | "--lab-root" => {
                let allow_dash = key == "--asta-json";
                let value = args
                    .next()
                    .filter(|s| !s.is_empty() && ((allow_dash && s == "-") || !s.starts_with('-')))
                    .ok_or_else(|| format!("missing value for {key}"))?;
                match key.as_str() {
                    "--asta-json" if asta_path.is_none() => asta_path = Some(value),
                    "--ref-freq-mhz" if ref_freq_mhz_raw.is_none() => {
                        ref_freq_mhz_raw = Some(value);
                    }
                    "--gm-start-ms" if gm_start_ms_raw.is_none() => gm_start_ms_raw = Some(value),
                    "--freq-mhz" if freq_mhz_raw.is_none() => freq_mhz_raw = Some(value),
                    "--family" if family.is_none() => family = Some(OscFamily::parse(&value)?),
                    "--plane" if plane_kind.is_none() => {
                        plane_kind = Some(OscPlane::parse(&value)?);
                    }
                    "--height-um" if height_um_raw.is_none() => height_um_raw = Some(value),
                    "--thickness-um" if thickness_um_raw.is_none() => {
                        thickness_um_raw = Some(value);
                    }
                    "--v-swing-v" if v_swing_v_raw.is_none() => v_swing_v_raw = Some(value),
                    "--lab-root" if lab_root.is_none() => lab_root = Some(PathBuf::from(value)),
                    _ => return Err(format!("unknown or repeated option {key}")),
                }
            }
            _ => return Err(format!("unknown or repeated option {key}")),
        }
    }

    let path = asta_path.ok_or("missing required --asta-json FILE|-")?;
    let ref_freq_raw = ref_freq_mhz_raw.ok_or(
        "missing required --ref-freq-mhz <MHz> specifying A-STA characterization frequency",
    )?;
    let ref_freq_hz = parse_mhz_to_exact_hz(&ref_freq_raw)?;
    let gm_raw = gm_start_ms_raw.ok_or("missing required --gm-start-ms <mS>")?;
    let gm_start_tt_s = parse_pos_scaled(&gm_raw, -3, "--gm-start-ms")?;
    let f_target_hz = match freq_mhz_raw.as_deref() {
        Some(raw) => parse_mhz_to_exact_hz(raw)?,
        None => 10_000_000,
    };
    let fam = family.unwrap_or(OscFamily::Package);
    let plane_mode = plane_kind.unwrap_or(OscPlane::KeepOut);
    if plane_mode != OscPlane::Solid && (height_um_raw.is_some() || thickness_um_raw.is_some()) {
        return Err("--height-um and --thickness-um require --plane solid".into());
    }
    let (plane, exact_plane_um) = match plane_mode {
        OscPlane::KeepOut => (ReferencePlane::KeepOut, None),
        OscPlane::Solid => {
            let default_h_um = if fam == OscFamily::Package {
                250.0
            } else {
                1600.0
            };
            let (height_um, height_m) = match height_um_raw.as_deref() {
                Some(raw) => (
                    parse_pos_scaled(raw, 0, "--height-um")?,
                    parse_pos_scaled(raw, -6, "--height-um")?,
                ),
                None => (default_h_um, default_h_um / 1_000_000.0),
            };
            let (thickness_um, thickness_m) = match thickness_um_raw.as_deref() {
                Some(raw) => (
                    parse_pos_scaled(raw, 0, "--thickness-um")?,
                    parse_pos_scaled(raw, -6, "--thickness-um")?,
                ),
                None => (35.0, 35.0 / 1_000_000.0),
            };
            (
                ReferencePlane::SolidCopper {
                    height_m,
                    thickness_m,
                },
                Some((
                    height_m.to_bits(),
                    height_um,
                    thickness_m.to_bits(),
                    thickness_um,
                )),
            )
        }
    };
    let v_swing_v = match v_swing_v_raw.as_deref() {
        Some(raw) => Some(parse_pos_scaled(raw, 0, "--v-swing-v")?),
        None => None,
    };
    let asta = read_asta_input(&path)?;
    let input = SiliconCodesignInput {
        asta,
        ref_freq_hz,
        f_target_hz,
        family: fam,
        plane,
        gm_start_tt_s,
        v_swing_v,
        gm_source: "explicit_cli_gm_start_ms".into(),
        exact_plane_um,
    };
    let workspace = env::current_dir().map_err(|e| e.to_string())?;
    Ok(
        screen_and_log(&input, &workspace, lab_root.as_deref(), log_lab)?
            .json()
            .to_string(),
    )
}
