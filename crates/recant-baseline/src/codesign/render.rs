//! Deterministic JSON and Markdown renderers for [`crate::codesign::CodesignReport`].

use std::fmt::Write;

use crate::codesign::CodesignReport;
use crate::crossover::BATCH;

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

fn push_opt_f64(out: &mut String, v: Option<f64>) {
    match v {
        Some(x) => push_json_f64(out, x),
        None => out.push_str("null"),
    }
}

fn push_opt_usize(out: &mut String, v: Option<usize>) {
    match v {
        Some(x) => {
            let _ = write!(out, "{x}");
        }
        None => out.push_str("null"),
    }
}

/// Render [`CodesignReport`] as deterministic compact JSON.
pub fn render_json(report: &CodesignReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"provenance_banner\":");
    push_json_str(&mut out, &report.provenance_banner);
    let _ = write!(
        out,
        ",\"batch\":{},\"seed\":{},\"lal2_tank_q\":",
        BATCH, report.config.seed
    );
    push_json_f64_fixed(&mut out, report.config.lal2_tank_q, 3);
    out.push_str(",\"photonic_symbol_rate_hz\":");
    push_json_f64(&mut out, report.config.photonic_symbol_rate_hz);
    out.push_str(",\"kernels\":[");
    for (idx, k) in report.kernels.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        out.push_str("{\"kernel\":");
        push_json_str(&mut out, k.label);
        let _ = write!(
            out,
            ",\"batch_logical_ops\":{},\"rv32i_cycles\":{},\"lal2_cycles\":{},\"lal2_stages\":{},\"linear_reversible_fit\":{},\"lal2_max_rc_over_t_milli\":",
            k.batch_logical_ops,
            k.rv32i_cycles,
            k.lal2_cycles,
            k.lal2_stages,
            k.linear_reversible_fit
        );
        match k.lal2_max_rc_over_t_milli {
            Some(v) => {
                let _ = write!(out, "{v}");
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"photonic_ln_vs_lal2_fsym_hz\":");
        push_opt_f64(&mut out, k.photonic_ln_vs_lal2_fsym_hz);
        out.push_str(",\"frontier_2d\":[");
        for (fi, a) in k.frontier_2d.iter().enumerate() {
            if fi != 0 {
                out.push(',');
            }
            push_json_str(&mut out, a.key());
        }
        out.push_str("],\"frontier_3d_fidelity\":[");
        for (fi, a) in k.frontier_3d_fidelity.iter().enumerate() {
            if fi != 0 {
                out.push(',');
            }
            push_json_str(&mut out, a.key());
        }
        out.push_str("],\"architectures\":[");
        for (mi, m) in k.metrics.iter().enumerate() {
            if mi != 0 {
                out.push(',');
            }
            out.push_str("{\"architecture\":");
            push_json_str(&mut out, m.arch.key());
            out.push_str(",\"energy_per_op_j\":");
            push_json_f64(&mut out, m.energy_per_op_j);
            out.push_str(",\"total_energy_j\":");
            push_json_f64(&mut out, m.total_energy_j);
            out.push_str(",\"latency_s\":");
            push_json_f64(&mut out, m.latency_s);
            out.push_str(",\"power_w\":");
            push_json_f64(&mut out, m.power_w);
            out.push_str(",\"fidelity\":");
            push_json_f64_fixed(&mut out, m.fidelity, 6);
            out.push_str(",\"area_proxy_mm2\":");
            push_json_f64(&mut out, m.area_proxy_mm2);
            out.push_str(",\"mode_count\":");
            push_opt_usize(&mut out, m.mode_count);
            out.push_str(",\"mzi_count\":");
            push_opt_usize(&mut out, m.mzi_count);
            out.push_str(",\"insertion_loss_db\":");
            push_opt_f64(&mut out, m.insertion_loss_db);
            out.push_str(",\"snr_db\":");
            push_opt_f64(&mut out, m.snr_db);
            let _ = write!(out, ",\"calibrated\":{},\"provenance_tag\":", m.calibrated);
            push_json_str(&mut out, m.provenance_tag);
            out.push('}');
        }
        out.push_str("]}");
    }
    out.push_str("]}\n");
    out
}

/// Render [`CodesignReport`] as deterministic Markdown.
pub fn render_markdown(report: &CodesignReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Multi-Architecture Hybrid Co-Design Report (Baseline)\n"
    );
    let _ = writeln!(out, "- **Schema**: `{}`", report.schema_version);
    let _ = writeln!(
        out,
        "- **Batch**: `{}` verified reversible inputs (seed `{}`)",
        BATCH, report.config.seed
    );
    let _ = writeln!(out, "- **Provenance**: {}\n", report.provenance_banner);
    let _ = writeln!(
        out,
        "| Kernel | Logical Ops | Architecture | Tag | Energy/op (pJ) | Latency (ns) | Power (mW) | Fidelity | Modes/MZIs | Loss (dB) |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | --- | --- | ---: | ---: | ---: | ---: | --- | ---: |"
    );
    for k in &report.kernels {
        for m in &k.metrics {
            let geom = match (m.mode_count, m.mzi_count) {
                (Some(n), Some(mzis)) => format!("N={n} / {mzis}"),
                _ => "-".into(),
            };
            let loss = m
                .insertion_loss_db
                .map_or_else(|| "-".into(), |l| format!("{l:.2}"));
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | `{}` | {:.4} | {:.4} | {:.4} | {:.5} | {} | {} |",
                k.label,
                k.batch_logical_ops,
                m.arch.label(),
                m.provenance_tag,
                m.energy_per_op_j * 1.0e12,
                m.latency_s * 1.0e9,
                m.power_w * 1.0e3,
                m.fidelity,
                geom,
                loss,
            );
        }
    }
    let _ = writeln!(out, "\n## Per-Kernel Pareto Frontiers & Breakevens\n");
    let _ = writeln!(
        out,
        "| Kernel | Linear Fit | 2D Frontier | 3D Fidelity Frontier | 2LAL Max `RC/T` (milli) | LN vs 2LAL `f_sym*` (GHz) |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | ---: | ---: |");
    for k in &report.kernels {
        let f2: Vec<&str> = k.frontier_2d.iter().map(|a| a.key()).collect();
        let f3: Vec<&str> = k.frontier_3d_fidelity.iter().map(|a| a.key()).collect();
        let max_rc = k
            .lal2_max_rc_over_t_milli
            .map_or_else(|| "-".into(), |v| v.to_string());
        let fsym = k
            .photonic_ln_vs_lal2_fsym_hz
            .map_or_else(|| "never".into(), |v| format!("{:.3}", v / 1.0e9));
        let _ = writeln!(
            out,
            "| `{}` | {} | `{}` | `{}` | {} | {} |",
            k.label,
            if k.linear_reversible_fit { "yes" } else { "no" },
            f2.join(", "),
            f3.join(", "),
            max_rc,
            fsym,
        );
    }
    out
}
