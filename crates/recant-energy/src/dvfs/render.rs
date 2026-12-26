//! Canonical RFC 8259 JSON and deterministic Markdown renderers for [`DvfsSweepReport`].

use std::fmt::Write;

use crate::dvfs::{
    BreakevenWindow, DvfsCornerSummary, DvfsCurveSummary, DvfsPoint, DvfsSweepReport,
};

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_f64(out: &mut String, v: f64) {
    if v.is_finite() {
        let _ = write!(out, "{v:.6e}");
    } else {
        out.push_str("null");
    }
}

fn push_json_f64_fixed(out: &mut String, v: f64, prec: usize) {
    if v.is_finite() {
        let _ = write!(out, "{v:.prec$}");
    } else {
        out.push_str("null");
    }
}

fn push_breakeven_json(out: &mut String, win: BreakevenWindow) {
    match win {
        BreakevenWindow::Always => out.push_str("{\"kind\":\"always\"}"),
        BreakevenWindow::Window { f_min_hz, f_max_hz } => {
            out.push_str("{\"kind\":\"window\",\"f_min_hz\":");
            push_json_f64(out, f_min_hz);
            out.push_str(",\"f_max_hz\":");
            push_json_f64(out, f_max_hz);
            out.push('}');
        }
        BreakevenWindow::Never => out.push_str("{\"kind\":\"never\"}"),
    }
}

fn push_point_json(out: &mut String, pt: &DvfsPoint) {
    out.push('{');
    out.push_str("\"arch\":");
    push_json_str(out, pt.arch.key());
    out.push_str(",\"frequency_hz\":");
    push_json_f64(out, pt.frequency_hz);
    out.push_str(",\"ramp_energy_j\":");
    push_json_f64(out, pt.ramp_energy_j);
    out.push_str(",\"tank_loss_j\":");
    push_json_f64(out, pt.tank_loss_j);
    out.push_str(",\"cmos_switching_j\":");
    push_json_f64(out, pt.cmos_switching_j);
    out.push_str(",\"leakage_energy_j\":");
    push_json_f64(out, pt.leakage_energy_j);
    out.push_str(",\"total_energy_j\":");
    push_json_f64(out, pt.total_energy_j);
    out.push_str(",\"edp_js\":");
    push_json_f64(out, pt.edp_js);
    out.push_str(",\"power_w\":");
    push_json_f64(out, pt.power_w);
    out.push_str(",\"recovery_eta\":");
    push_json_f64_fixed(out, pt.recovery_eta, 6);
    out.push_str(",\"savings_vs_cmos\":");
    push_json_f64(out, pt.savings_vs_cmos);
    let _ = write!(out, ",\"calibrated\":{},\"provenance_tag\":", pt.calibrated);
    push_json_str(out, pt.provenance_tag);
    out.push_str(",\"provenance_note\":");
    push_json_str(out, &pt.provenance_note);
    out.push('}');
}

fn push_curve_json(out: &mut String, curve: &DvfsCurveSummary) {
    out.push('{');
    out.push_str("\"arch\":");
    push_json_str(out, curve.arch.key());
    out.push_str(",\"grid_best_f_opt_hz\":");
    push_json_f64(out, curve.grid_best_f_opt_hz);
    out.push_str(",\"grid_best_energy_j\":");
    push_json_f64(out, curve.grid_best_energy_j);
    out.push_str(",\"f_opt_hz\":");
    push_json_f64(out, curve.f_opt_hz);
    out.push_str(",\"min_energy_j\":");
    push_json_f64(out, curve.min_energy_j);
    out.push_str(",\"savings_vs_cmos_at_f_opt\":");
    push_json_f64(out, curve.savings_vs_cmos_at_f_opt);
    out.push_str(",\"grid_best_f_edp_opt_hz\":");
    push_json_f64(out, curve.grid_best_f_edp_opt_hz);
    out.push_str(",\"grid_best_edp_js\":");
    push_json_f64(out, curve.grid_best_edp_js);
    out.push_str(",\"f_edp_opt_hz\":");
    push_json_f64(out, curve.f_edp_opt_hz);
    out.push_str(",\"min_edp_js\":");
    push_json_f64(out, curve.min_edp_js);
    out.push_str(",\"breakeven_vs_cmos\":");
    push_breakeven_json(out, curve.breakeven_vs_cmos);
    let _ = write!(
        out,
        ",\"calibrated_points\":{},\"points\":[",
        curve.calibrated_points
    );
    for (idx, pt) in curve.points.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_point_json(out, pt);
    }
    out.push_str("]}");
}

fn push_corner_json(out: &mut String, summary: &DvfsCornerSummary) {
    out.push('{');
    out.push_str("\"id\":");
    push_json_str(out, &summary.corner.id);
    out.push_str(",\"label\":");
    push_json_str(out, &summary.corner.label);
    out.push_str(",\"process\":");
    push_json_str(out, summary.corner.process.key());
    out.push_str(",\"vdd_v\":");
    push_json_f64_fixed(out, summary.corner.vdd_v, 4);
    out.push_str(",\"temperature_k\":");
    push_json_f64_fixed(out, summary.corner.temperature_k, 2);
    out.push_str(",\"tank_q\":");
    push_json_f64_fixed(out, summary.corner.tank_q, 3);
    out.push_str(",\"effective_rc_time_const_s\":");
    push_json_f64(out, summary.effective_rc_time_const_s);
    let _ = write!(
        out,
        ",\"is_stage2_anchor_corner\":{},\"curves\":{{",
        summary.is_stage2_anchor_corner
    );
    out.push_str("\"adiabatic_2lal\":");
    push_curve_json(out, &summary.lal2);
    out.push_str(",\"adiabatic_s2lal\":");
    push_curve_json(out, &summary.s2lal);
    out.push_str(",\"rv32i_cmos\":");
    push_curve_json(out, &summary.cmos);
    out.push_str("}}");
}

/// Render a [`DvfsSweepReport`] as canonical compact RFC 8259 JSON with finite-float guards.
pub fn render_json(report: &DvfsSweepReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"provenance_banner\":");
    push_json_str(&mut out, &report.provenance_banner);
    out.push_str(",\"config\":{\"f_min_hz\":");
    push_json_f64(&mut out, report.config.f_min_hz);
    out.push_str(",\"f_max_hz\":");
    push_json_f64(&mut out, report.config.f_max_hz);
    let _ = write!(
        out,
        ",\"num_points\":{}}},\"corners\":[",
        report.config.num_points
    );
    for (idx, corner) in report.corners.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_corner_json(&mut out, corner);
    }
    out.push_str("]}\n");
    out
}

fn format_breakeven(win: BreakevenWindow) -> String {
    match win {
        BreakevenWindow::Always => "always".into(),
        BreakevenWindow::Window { f_min_hz, f_max_hz } => {
            format!("[{f_min_hz:.3e}, {f_max_hz:.3e}] Hz")
        }
        BreakevenWindow::Never => "never".into(),
    }
}

/// Render a [`DvfsSweepReport`] as deterministic Markdown tables.
pub fn render_markdown(report: &DvfsSweepReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# 2LAL/S2LAL DVFS and Thermal-Corner Energy Envelope\n"
    );
    let _ = writeln!(out, "- **Schema**: `{}`", report.schema_version);
    let _ = writeln!(
        out,
        "- **Sweep Grid**: `{:.3e} Hz` .. `{:.3e} Hz` (`{}` log-spaced points)",
        report.config.f_min_hz, report.config.f_max_hz, report.config.num_points
    );
    let _ = writeln!(out, "- **Provenance**: {}\n", report.provenance_banner);
    let _ = writeln!(
        out,
        "| Corner | PVT & Tank | Arch | Calibrated Pts | `f_opt` (Hz) | Min Energy (pJ/op) | Savings at `f_opt` | `f_edp_opt` (Hz) | Min EDP (pJ*ns) | Breakeven Window vs CMOS |"
    );
    let _ = writeln!(
        out,
        "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |"
    );
    for c in &report.corners {
        let pvt = format!(
            "{} / {:.2} V / {:.2} K / Q={:.0} / RC={:.2} ps",
            c.corner.process.label(),
            c.corner.vdd_v,
            c.corner.temperature_k,
            c.corner.tank_q,
            c.effective_rc_time_const_s * 1.0e12
        );
        for curve in [&c.lal2, &c.s2lal, &c.cmos] {
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | {} | {:.3e} | {:.4} | {:.2}x | {:.3e} | {:.4e} | {} |",
                c.corner.id,
                pvt,
                curve.arch.label(),
                curve.calibrated_points,
                curve.f_opt_hz,
                curve.min_energy_j * 1.0e12,
                curve.savings_vs_cmos_at_f_opt,
                curve.f_edp_opt_hz,
                curve.min_edp_js * 1.0e21,
                format_breakeven(curve.breakeven_vs_cmos),
            );
        }
    }
    out
}
