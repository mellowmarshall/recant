//! Canonical RFC 8259 JSON and deterministic Markdown renderers for [`DvfsKernelReport`].

use std::fmt::Write;

use crate::crossover::BATCH;
use crate::dvfs_report::{BreakevenWindow, DvfsKernelReport, KernelCornerDvfs};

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

fn push_corner_json(out: &mut String, c: &KernelCornerDvfs) {
    out.push('{');
    out.push_str("\"corner_id\":");
    push_json_str(out, &c.corner_id);
    out.push_str(",\"corner_label\":");
    push_json_str(out, &c.corner_label);
    out.push_str(",\"process\":");
    push_json_str(out, c.process.key());
    out.push_str(",\"vdd_v\":");
    push_json_f64_fixed(out, c.vdd_v, 4);
    out.push_str(",\"temperature_k\":");
    push_json_f64_fixed(out, c.temperature_k, 2);
    out.push_str(",\"tank_q\":");
    push_json_f64_fixed(out, c.tank_q, 3);
    out.push_str(",\"effective_rc_time_const_s\":");
    push_json_f64(out, c.effective_rc_time_const_s);
    out.push_str(",\"cmos_clock_hz\":");
    push_json_f64(out, c.cmos_clock_hz);
    out.push_str(",\"cmos_energy_per_op_j\":");
    push_json_f64(out, c.cmos_energy_per_op_j);
    out.push_str(",\"f_opt_hz\":");
    push_json_f64(out, c.f_opt_hz);
    out.push_str(",\"min_adiabatic_energy_per_op_j\":");
    push_json_f64(out, c.min_adiabatic_energy_per_op_j);
    out.push_str(",\"peak_savings_vs_cmos\":");
    push_json_f64(out, c.peak_savings_vs_cmos);
    out.push_str(",\"f_edp_opt_hz\":");
    push_json_f64(out, c.f_edp_opt_hz);
    out.push_str(",\"min_edp_per_op_js\":");
    push_json_f64(out, c.min_edp_per_op_js);
    out.push_str(",\"breakeven_window\":");
    push_breakeven_json(out, c.breakeven_window);
    let _ = write!(out, ",\"calibrated\":{},\"provenance_tag\":", c.calibrated);
    push_json_str(out, c.provenance_tag);
    out.push('}');
}

/// Render [`DvfsKernelReport`] as canonical compact RFC 8259 JSON with finite-float guards.
pub fn render_json(report: &DvfsKernelReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"provenance_banner\":");
    push_json_str(&mut out, &report.provenance_banner);
    let _ = write!(
        out,
        ",\"batch\":{},\"seed\":{},\"f_min_hz\":",
        BATCH, report.config.seed
    );
    push_json_f64(&mut out, report.config.f_min_hz);
    out.push_str(",\"f_max_hz\":");
    push_json_f64(&mut out, report.config.f_max_hz);
    let _ = write!(
        out,
        ",\"num_points\":{},\"kernels\":[",
        report.config.num_points
    );
    for (idx, k) in report.kernels.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        out.push_str("{\"kernel\":");
        push_json_str(&mut out, k.label);
        let _ = write!(
            out,
            ",\"batch_logical_ops\":{},\"rv32i_cycles\":{},\"lal2_cycles\":{},\"lal2_stages\":{},\"corners\":[",
            k.batch_logical_ops, k.rv32i_cycles, k.lal2_cycles, k.lal2_stages
        );
        for (ci, c) in k.corners.iter().enumerate() {
            if ci != 0 {
                out.push(',');
            }
            push_corner_json(&mut out, c);
        }
        out.push_str("]}");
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

/// Render [`DvfsKernelReport`] as deterministic Markdown tables.
pub fn render_markdown(report: &DvfsKernelReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Verified-Kernel DVFS and Thermal-Corner Breakeven Report\n"
    );
    let _ = writeln!(out, "- **Schema**: `{}`", report.schema_version);
    let _ = writeln!(
        out,
        "- **Batch**: `{}` verified reversible inputs (seed `{}`)",
        BATCH, report.config.seed
    );
    let _ = writeln!(
        out,
        "- **Sweep Range**: `{:.3e} Hz` .. `{:.3e} Hz` (`{}` log-spaced seed points)",
        report.config.f_min_hz, report.config.f_max_hz, report.config.num_points
    );
    let _ = writeln!(out, "- **Provenance**: {}\n", report.provenance_banner);

    let _ = writeln!(out, "## Verified Reversible Kernel Counts\n");
    let _ = writeln!(
        out,
        "| Kernel | Logical Ops | RV32I Cycles | 2LAL Cycles | 2LAL Stages |"
    );
    let _ = writeln!(out, "| --- | ---: | ---: | ---: | ---: |");
    for k in &report.kernels {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} |",
            k.label, k.batch_logical_ops, k.rv32i_cycles, k.lal2_cycles, k.lal2_stages
        );
    }

    let _ = writeln!(
        out,
        "\n## Per-Kernel Thermal and Voltage Corner Breakevens\n"
    );
    let _ = writeln!(
        out,
        "| Kernel | Corner | Tag | `f_opt` (Hz) | Min 2LAL (pJ/op) | RV32I CMOS (pJ/op) | Peak Savings | Breakeven Window |"
    );
    let _ = writeln!(out, "| --- | --- | --- | ---: | ---: | ---: | ---: | --- |");
    for k in &report.kernels {
        for c in &k.corners {
            let _ = writeln!(
                out,
                "| `{}` | {} | `{}` | {:.3e} | {:.4} | {:.4} | {:.2}x | {} |",
                k.label,
                c.corner_label,
                c.provenance_tag,
                c.f_opt_hz,
                c.min_adiabatic_energy_per_op_j * 1.0e12,
                c.cmos_energy_per_op_j * 1.0e12,
                c.peak_savings_vs_cmos,
                format_breakeven(c.breakeven_window),
            );
        }
    }
    out
}
