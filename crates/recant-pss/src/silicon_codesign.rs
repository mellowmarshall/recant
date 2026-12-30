mod asta_parse;
mod asta_types;
mod cli;
mod lab;
mod physics;
#[cfg(test)]
mod tests;

use crate::Result;
use crate::osc_screen::{MIN_STARTUP_MARGIN, OscFamily, OscPlane};
pub use asta_parse::{MAX_ASTA_BYTES, parse_asta_json, read_asta_input};
pub use asta_types::{AstaBalance, AstaCorner, AstaGalsCdc, AstaInput, AstaNode, AstaResonantQ};
pub(crate) use cli::cli;
pub use lab::LabLogReceipt;
pub use physics::{
    CoilSummary, DATA_MODULATION_WARN_RATIO, SiliconCornerResult, derive_r_on_macro_ohm,
    size_macro_array,
};
use recant_em3d::{Performance, ReferencePlane, evaluate_with_plane, optimize_family};
use std::path::Path;

#[doc = "Input parameters for coupled post-layout A-STA silicon-to-coil co-design."]
#[derive(Clone, Debug, PartialEq)]
pub struct SiliconCodesignInput {
    #[doc = "Validated post-layout recant.asta.v1 report."]
    pub asta: AstaInput,
    #[doc = "Canonical exact integer target oscillation frequency in hertz."]
    pub f_target_hz: u64,
    #[doc = "EM3D resonator family (Air, Pcb or Package)."]
    pub family: OscFamily,
    #[doc = "Magnetic reference plane geometry below the resonator."]
    pub plane: ReferencePlane,
    #[doc = "Explicit TT startup transconductance gm_start_tt_s in siemens."]
    pub gm_start_tt_s: f64,
    #[doc = "Optional operating peak-to-peak clock voltage swing override in volts."]
    pub v_swing_v: Option<f64>,
    #[doc = "Provenance label for the supplied startup transconductance."]
    pub gm_source: String,
}

impl SiliconCodesignInput {
    #[doc = "Canonical lowercase plane label for reports and recant-lab screening."]
    pub const fn plane_label(&self) -> OscPlane {
        match self.plane {
            ReferencePlane::KeepOut => OscPlane::KeepOut,
            ReferencePlane::SolidCopper { .. } => OscPlane::Solid,
        }
    }

    #[doc = "Resolved operating clock voltage swing in volts."]
    pub fn resolved_v_swing_v(&self) -> Result<f64> {
        let v = self.v_swing_v.unwrap_or_else(|| self.asta.node.ref_vdd_v());
        self.asta.node.validate_vdd(v)?;
        Ok(v)
    }
}

#[doc = "Complete coupled silicon-to-coil co-design report across TT, SS and FF."]
#[derive(Clone, Debug)]
pub struct SiliconCodesignReport {
    #[doc = "Validated source A-STA macro summary."]
    pub asta: AstaInput,
    #[doc = "Optimized EM3D coil geometry and exact port parameters."]
    pub coil: CoilSummary,
    #[doc = "Canonical exact integer target oscillation frequency in hertz."]
    pub f_target_hz: u64,
    #[doc = "Operating peak-to-peak clock voltage swing in volts."]
    pub v_swing_v: f64,
    #[doc = "Explicit TT startup transconductance in siemens."]
    pub gm_start_tt_s: f64,
    #[doc = "Provenance label for the supplied startup transconductance."]
    pub gm_source: String,
    #[doc = "Maximum identical macros fitting within one tuned tank phase."]
    pub n_macros: u64,
    #[doc = "Unloaded phase-lock upper bound 2 / Q_eff."]
    pub lock_limit_unloaded: f64,
    #[doc = "True when post_trim_delta_c_over_c < 2 / Q_eff strictly."]
    pub lock_passed: bool,
    #[doc = "Unloaded phase-lock headroom (2 / Q_eff) - post_trim_delta_c_over_c."]
    pub lock_margin_unloaded: f64,
    #[doc = "Tightest loaded phase-lock headroom (2 / Q_loaded) - post_trim_delta_c_over_c across corners."]
    pub lock_margin_loaded: f64,
    #[doc = "Ratio of data_modulation_frac to unloaded lock limit 2 / Q_eff."]
    pub data_modulation_ratio_unloaded: f64,
    #[doc = "True when data_modulation_frac consumes at least half of unloaded lock bandwidth."]
    pub data_modulation_warning: bool,
    #[doc = "Inferred useful logic operations per macro cycle from A-STA."]
    pub useful_ops_inferred: f64,
    #[doc = "Inferred matched static CMOS reference energy per macro cycle in fJ."]
    pub cmos_ref_per_macro_fj: f64,
    #[doc = "Worst-corner total coupled energy (dynamic + leakage + tank) per macro cycle in fJ."]
    pub worst_corner_total_per_macro_fj: f64,
    #[doc = "Recomputed CMOS advantage ratio using the real EM3D coil Q_eff and coupled array energies."]
    pub cmos_advantage_recomputed_x: f64,
    #[doc = "Underlying autonomous oscillator margin screening report."]
    pub osc: crate::osc_screen::OscScreenReport,
    #[doc = "Per-corner coupled silicon-to-coil results in TT, SS, FF order."]
    pub corners: Vec<SiliconCornerResult>,
    #[doc = "True when both phase-lock and Barkhausen startup gates pass."]
    pub passed: bool,
    #[doc = "Non-fatal physics warnings (such as high data modulation ratio)."]
    pub warnings: Vec<String>,
    #[doc = "Optional recant-lab logging receipt when --log-lab succeeds."]
    pub lab_logged: Option<LabLogReceipt>,
}

#[doc = "Optimize the requested EM3D coil family and evaluate with the requested reference plane."]
pub fn optimize_and_evaluate_coil(
    f_target_hz: u64,
    family: OscFamily,
    plane: ReferencePlane,
) -> Result<Performance> {
    if f_target_hz == 0 || f_target_hz > crate::osc_screen::MAX_EXACT_HZ {
        return Err(format!(
            "f_target_hz {f_target_hz} outside exact integer Hz range"
        ));
    }
    let search = optimize_family(family.em3d(), f_target_hz as f64)?;
    let best = search
        .best
        .ok_or_else(|| format!("no qualified {} coil at {f_target_hz} Hz", family.as_str()))?;
    evaluate_with_plane(best.design, f_target_hz as f64, plane).map_err(String::from)
}

#[doc = "Evaluate coupled silicon-to-coil physics against a pre-evaluated EM3D coil performance."]
pub fn analyze_with_perf(
    input: &SiliconCodesignInput,
    perf: &Performance,
) -> Result<SiliconCodesignReport> {
    let setup = physics::build_coupled_setup(input, perf)?;
    physics::evaluate_from_setup(&input.asta, &setup)
}

#[doc = "Optimize the EM3D coil and evaluate coupled post-layout A-STA silicon-to-coil physics."]
pub fn analyze(input: &SiliconCodesignInput) -> Result<SiliconCodesignReport> {
    let perf = optimize_and_evaluate_coil(input.f_target_hz, input.family, input.plane)?;
    analyze_with_perf(input, &perf)
}

#[doc = "Run recant-lab screening, coupled EM3D/osc_screen closure, fail-closed gates, and optional lab logging."]
pub fn screen_and_log(
    input: &SiliconCodesignInput,
    workspace: &Path,
    lab_root: Option<&Path>,
    log_lab: bool,
) -> Result<SiliconCodesignReport> {
    let _ = input.resolved_v_swing_v()?;
    let lab_screen = lab::open_lab_screen(workspace, lab_root, log_lab)?;
    let perf = optimize_and_evaluate_coil(input.f_target_hz, input.family, input.plane)?;
    let setup = physics::build_coupled_setup(input, &perf)?;
    lab::check_blocked(lab_screen.as_ref(), &input.asta, &setup)?;
    let mut report = physics::evaluate_from_setup(&input.asta, &setup)?;
    if !report.lock_passed {
        return Err(format!(
            "phase-lock gate failed closed: post_trim_delta_c_over_c {:.6} >= 2/Q_eff {:.6} (Q_eff={:.3}, lock_margin_unloaded={:.6})",
            report.asta.balance.post_trim_delta_c_over_c,
            report.lock_limit_unloaded,
            report.coil.q_eff,
            report.lock_margin_unloaded
        ));
    }
    if !report.osc.startup_passed {
        return Err(format!(
            "barkhausen startup margin failed closed: corner {} M_start={:.4} < {:.1}",
            report.osc.worst_startup_corner.as_str(),
            report.osc.min_startup_margin,
            MIN_STARTUP_MARGIN
        ));
    }
    if log_lab {
        let target_root = lab_root.unwrap_or(workspace);
        let run_params = lab::run_screen_params(&input.asta, &setup);
        report.lab_logged = Some(lab::log_verified_run(target_root, &report, &run_params)?);
    }
    Ok(report)
}

#[doc = "Run recant-lab screening and fail-closed coupled silicon-to-coil closure without logging."]
pub fn screen(
    input: &SiliconCodesignInput,
    workspace: &Path,
    lab_root: Option<&Path>,
) -> Result<SiliconCodesignReport> {
    screen_and_log(input, workspace, lab_root, false)
}
