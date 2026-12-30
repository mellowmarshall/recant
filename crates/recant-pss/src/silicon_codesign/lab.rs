use super::physics::CoupledSetup;
use super::{AstaInput, SiliconCodesignReport};
use crate::{Result, search};
use recant_lab::RetryScreen;
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::Path;

#[doc = "Receipt returned when --log-lab atomically records a verified silicon-codesign run."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabLogReceipt {
    #[doc = "Deterministic recant-lab run identifier."]
    pub run_id: String,
    #[doc = "Whether the lab store changed on disk."]
    pub changed: bool,
    #[doc = "Whether an existing record was preserved unchanged."]
    pub preserved: bool,
}

pub(super) fn compute_asta_fingerprint(
    asta: &AstaInput,
    ref_freq_hz: u64,
    gm_source: &str,
    v_swing_v: f64,
) -> Result<String> {
    let corners: Vec<Value> = asta
        .corners
        .iter()
        .map(|c| {
            json!({
                "corner": c.corner.as_str(),
                "temp_c": c.temp_c,
                "worst_tau_node_s": c.worst_tau_node_s,
                "worst_rc_to_tramp": c.worst_rc_to_tramp,
                "dynamic_energy_j_per_cycle": c.dynamic_energy_j_per_cycle,
                "leakage_energy_j_per_cycle": c.leakage_energy_j_per_cycle,
            })
        })
        .collect();
    let rq = &asta.resonant_q;
    let payload = json!({
        "name": asta.name,
        "node": asta.node.as_str(),
        "provenance": asta.provenance,
        "arithmetic": asta.arithmetic,
        "ref_freq_hz": ref_freq_hz,
        "raw_delta_c_over_c": asta.balance.raw_delta_c_over_c,
        "trim_codes": asta.balance.trim_codes,
        "trimmed_cap_f": asta.balance.trimmed_cap_f,
        "post_trim_delta_c_over_c": asta.balance.post_trim_delta_c_over_c,
        "data_modulation_frac": asta.balance.data_modulation_frac,
        "phase_skew_s": asta.phase_skew_s,
        "resonant_q": {
            "total_tank_cap_f": rq.total_tank_cap_f,
            "logic_energy_j_per_op": rq.logic_energy_j_per_op,
            "worst_corner_leakage_j_per_op": rq.worst_corner_leakage_j_per_op,
            "tank_loss_j_per_op": rq.tank_loss_j_per_op,
            "sustainer_overhead_j_per_op": rq.sustainer_overhead_j_per_op,
            "total_energy_j_per_op": rq.total_energy_j_per_op,
            "q_breakeven": rq.q_breakeven,
            "cmos_advantage_x": rq.cmos_advantage_x,
            "loaded_resonance_hz": rq.loaded_resonance_hz,
        },
        "gm_source": gm_source,
        "v_swing_v": v_swing_v,
        "corners": corners,
    });
    recant_lab::compute_params_hash(&payload)
        .map_err(|e| format!("failed to compute asta_fingerprint: {e:#}"))
}

fn base_params(asta: &AstaInput, setup: &CoupledSetup) -> Value {
    let mut params = json!({
        "mode": "silicon_codesign",
        "macro_name": asta.name,
        "node": asta.node.pdk_str(),
        "pdk": asta.node.pdk_str(),
        "asta_node": asta.node.as_str(),
        "asta_fingerprint": setup.asta_fingerprint,
        "ref_freq_hz": setup.ref_freq_hz,
        "gm_source": setup.gm_source,
        "f_target_hz": setup.f_target_hz,
        "f_hz": setup.f_target_hz,
        "f_clk_hz": setup.f_target_hz,
        "coil_family": setup.coil.family.as_str(),
        "family": setup.coil.family.as_str(),
        "plane": setup.coil.plane.as_str(),
        "q_eff": setup.coil.q_eff,
        "l_eff_nh": setup.coil.l_eff_nh,
        "c_total_pf": setup.coil.c_res_pf,
        "phases": 4,
        "n_cores": setup.n_macros,
        "n_macros": setup.n_macros,
        "delta_c_over_c": asta.balance.post_trim_delta_c_over_c,
        "v_swing_v": setup.v_swing_v,
    });
    if let Some(h) = setup.coil.plane_height_um {
        params["plane_height_um"] = json!(h);
        params["height_um"] = json!(h);
    }
    if let Some(t) = setup.coil.plane_thickness_um {
        params["plane_thickness_um"] = json!(t);
        params["thickness_um"] = json!(t);
    }
    params
}

pub(super) fn corner_screen_params(
    asta: &AstaInput,
    setup: &CoupledSetup,
    corner_idx: usize,
) -> Value {
    let load = setup.spec.corners[corner_idx];
    let mut params = base_params(asta, setup);
    params["corner"] = json!(load.corner.as_str());
    params["temp_c"] = json!(load.temp_c);
    params["gm_start_s"] = json!(load.gm_start_s);
    params["r_on_ohm"] = json!(load.r_on_eff_ohm);
    params
}

fn osc_compat_screen_params(asta: &AstaInput, setup: &CoupledSetup, corner_idx: usize) -> Value {
    let load = setup.spec.corners[corner_idx];
    let mut params = json!({
        "mode": "osc_screen",
        "pdk": asta.node.pdk_str(),
        "node": asta.node.pdk_str(),
        "f_target_hz": setup.f_target_hz,
        "f_hz": setup.f_target_hz,
        "f_clk_hz": setup.f_target_hz,
        "corner": load.corner.as_str(),
        "temp_c": load.temp_c,
        "gm_start_s": load.gm_start_s,
        "q_eff": setup.coil.q_eff,
        "l_eff_nh": setup.coil.l_eff_nh,
        "c_total_pf": setup.coil.c_res_pf,
        "r_on_ohm": load.r_on_eff_ohm,
        "v_swing_v": load.v_swing_v,
        "phases": 4,
        "n_cores": setup.n_macros,
        "coil_family": setup.coil.family.as_str(),
        "family": setup.coil.family.as_str(),
        "plane": setup.coil.plane.as_str(),
    });
    if let Some(h) = setup.coil.plane_height_um {
        params["plane_height_um"] = json!(h);
        params["height_um"] = json!(h);
    }
    if let Some(t) = setup.coil.plane_thickness_um {
        params["plane_thickness_um"] = json!(t);
        params["thickness_um"] = json!(t);
    }
    params
}

pub(super) fn run_screen_params(asta: &AstaInput, setup: &CoupledSetup) -> Value {
    let mut params = base_params(asta, setup);
    params["corner"] = json!("TT,SS,FF");
    params["gm_start_s"] = json!(setup.gm_start_tt_s);
    params
}

pub(super) fn extra_screen_params(asta: &AstaInput, setup: &CoupledSetup) -> Vec<Value> {
    let mut out = Vec::with_capacity(6);
    for idx in 0..3 {
        out.push(corner_screen_params(asta, setup, idx));
        out.push(osc_compat_screen_params(asta, setup, idx));
    }
    out
}

pub(super) fn open_lab_screen(
    workspace: &Path,
    lab_root: Option<&Path>,
    log_lab: bool,
) -> Result<Option<RetryScreen>> {
    if !log_lab {
        let db = lab_root.map(|dir| dir.join("lab.db"));
        return search::retry_screen(db.as_deref(), workspace);
    }
    let root = lab_root.unwrap_or(workspace);
    let db = root.join("lab.db");
    match db.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            search::verify_clean_cold_dir(root)?;
            Ok(None)
        }
        _ => RetryScreen::open(&db)
            .map(Some)
            .map_err(|e| format!("lab screening failed: {e:#}")),
    }
}

pub(super) fn check_blocked(
    lab: Option<&RetryScreen>,
    asta: &AstaInput,
    setup: &CoupledSetup,
) -> Result<()> {
    let Some(lab) = lab else {
        return Ok(());
    };
    for idx in 0..3 {
        for params in [
            corner_screen_params(asta, setup, idx),
            osc_compat_screen_params(asta, setup, idx),
        ] {
            if lab
                .blocked(&params)
                .map_err(|e| format!("lab screening failed: {e:#}"))?
            {
                return Err(format!(
                    "lab screening blocked silicon-codesign {} {} {} Hz corner {}",
                    asta.name,
                    asta.node.pdk_str(),
                    setup.f_target_hz,
                    setup.spec.corners[idx].corner.as_str()
                ));
            }
        }
    }
    let summary_params = run_screen_params(asta, setup);
    if lab
        .blocked(&summary_params)
        .map_err(|e| format!("lab screening failed: {e:#}"))?
    {
        return Err(format!(
            "lab screening blocked silicon-codesign {} {} {} Hz",
            asta.name,
            asta.node.pdk_str(),
            setup.f_target_hz
        ));
    }
    Ok(())
}

fn sanitize_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(40));
    for ch in raw.chars() {
        if out.len() >= 40 {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() { "macro".into() } else { out }
}

pub(super) fn log_verified_run(
    root: &Path,
    report: &SiliconCodesignReport,
    run_params: &Value,
    extra_screens: &[Value],
) -> Result<LabLogReceipt> {
    let hash = recant_lab::compute_params_hash(run_params)
        .map_err(|e| format!("lab logging failed: {e:#}"))?;
    let run_id = format!(
        "silicon-codesign-{}-{}-{}-{}hz-{}-{}",
        sanitize_token(&report.asta.name),
        report.coil.family.as_str().to_ascii_lowercase(),
        report.coil.plane.as_str(),
        report.f_target_hz,
        &report.asta_fingerprint[..8],
        &hash[..12]
    );
    let metrics = json!({
        "n_macros": report.n_macros,
        "q_eff": report.coil.q_eff,
        "l_eff_nh": report.coil.l_eff_nh,
        "r_s_ohm": report.coil.r_s_ohm,
        "r_plane_ohm": report.coil.r_plane_ohm,
        "srf_mhz": report.coil.srf_mhz,
        "sustainer_overhead_frac": report.sustainer_overhead_frac,
        "lock_passed": report.lock_passed,
        "lock_margin_unloaded": report.lock_margin_unloaded,
        "lock_margin_loaded": report.lock_margin_loaded,
        "worst_rc_to_tramp_op": report.worst_rc_to_tramp_op,
        "timing_passed": report.timing_passed,
        "coil_srf_pull_passed": report.coil_srf_pull_passed,
        "min_startup_margin": report.osc.min_startup_margin,
        "worst_startup_corner": report.osc.worst_startup_corner.as_str(),
        "worst_energy_corner": report.worst_energy_corner.as_str(),
        "worst_corner_total_per_macro_fj": report.worst_corner_total_per_macro_fj,
        "cmos_advantage_recomputed_x": report.cmos_advantage_recomputed_x,
        "low_q_collapse_risk": report.osc.low_q_collapse_risk,
        "corner_collapse_risk": report.osc.corner_collapse_risk,
    });
    let raw = json!({
        "run_id": run_id,
        "domain": "simulation",
        "engine": "recant-pss",
        "verdict": "PASS",
        "pdk": report.asta.node.pdk_str(),
        "corner": "TT,SS,FF",
        "params": run_params,
        "metrics": metrics,
        "notes": format!(
            "silicon-codesign {} ({}) {} {} @ {} Hz N={} Q={:.2} M_start={:.3} adv={:.2}x",
            report.asta.name,
            report.asta.node.as_str(),
            report.coil.family.as_str(),
            report.coil.plane.as_str(),
            report.f_target_hz,
            report.n_macros,
            report.coil.q_eff,
            report.osc.min_startup_margin,
            report.cmos_advantage_recomputed_x
        ),
    });
    let tags = vec![
        "silicon_codesign".to_string(),
        report.asta.node.pdk_str().to_string(),
        report.coil.family.as_str().to_ascii_lowercase(),
        report.coil.plane.as_str().to_string(),
    ];
    let result =
        recant_lab::log_run_strict_with_extra_screens(root, raw, extra_screens, &tags, None)
            .map_err(|e| format!("lab logging failed: {e:#}"))?;
    Ok(LabLogReceipt {
        run_id,
        changed: result["changed"].as_bool().unwrap_or(false),
        preserved: result["preserved"].as_bool().unwrap_or(false),
    })
}
