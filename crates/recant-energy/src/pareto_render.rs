//! Deterministic JSON and Markdown renderers for multi-architecture Pareto reports.

use std::fmt::Write;

use crate::pareto::{BreakevenValue, PairwiseBreakeven, ParetoPoint, ParetoReport, RegimeReport};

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

fn push_point_json(out: &mut String, pt: &ParetoPoint) {
    out.push('{');
    out.push_str("\"id\":");
    push_json_str(out, &pt.id);
    out.push_str(",\"architecture\":");
    push_json_str(out, pt.architecture.key());
    out.push_str(",\"regime\":");
    push_json_str(out, pt.regime.key());
    out.push_str(",\"label\":");
    push_json_str(out, &pt.label);
    out.push_str(",\"frequency_hz\":");
    push_json_f64(out, pt.frequency_hz);
    out.push_str(",\"energy_per_op_j\":");
    push_json_f64(out, pt.energy_per_op_j);
    out.push_str(",\"latency_s\":");
    push_json_f64(out, pt.latency_s);
    out.push_str(",\"power_w\":");
    push_json_f64(out, pt.power_w);
    out.push_str(",\"fidelity\":");
    push_json_f64_fixed(out, pt.fidelity, 6);
    out.push_str(",\"area_proxy_mm2\":");
    push_json_f64(out, pt.area_proxy_mm2);
    let _ = write!(out, ",\"calibrated\":{},\"provenance_tag\":", pt.calibrated);
    push_json_str(out, pt.provenance_tag);
    out.push_str(",\"provenance_note\":");
    push_json_str(out, &pt.provenance_note);
    out.push('}');
}

fn push_points_array_json(out: &mut String, pts: &[ParetoPoint]) {
    out.push('[');
    for (idx, pt) in pts.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_point_json(out, pt);
    }
    out.push(']');
}

fn push_breakeven_json(out: &mut String, be: &PairwiseBreakeven) {
    out.push('{');
    out.push_str("\"name\":");
    push_json_str(out, &be.name);
    out.push_str(",\"challenger\":");
    push_json_str(out, be.challenger.key());
    out.push_str(",\"reference\":");
    push_json_str(out, be.reference.key());
    out.push_str(",\"parameter\":");
    push_json_str(out, be.parameter);
    out.push_str(",\"unit\":");
    push_json_str(out, be.unit);
    out.push_str(",\"value\":");
    match be.value {
        BreakevenValue::Always => out.push_str("{\"kind\":\"always\"}"),
        BreakevenValue::At(v) => {
            out.push_str("{\"kind\":\"at\",\"threshold\":");
            push_json_f64(out, v);
            out.push('}');
        }
        BreakevenValue::Band { low, high } => {
            out.push_str("{\"kind\":\"band\",\"low\":");
            push_json_f64(out, low);
            out.push_str(",\"high\":");
            push_json_f64(out, high);
            out.push('}');
        }
        BreakevenValue::Never => out.push_str("{\"kind\":\"never\"}"),
    }
    out.push_str(",\"provenance_tag\":");
    push_json_str(out, be.provenance_tag);
    out.push_str(",\"note\":");
    push_json_str(out, &be.note);
    out.push('}');
}

fn push_regime_json(out: &mut String, rep: &RegimeReport) {
    out.push('{');
    out.push_str("\"regime\":");
    push_json_str(out, rep.regime.key());
    out.push_str(",\"label\":");
    push_json_str(out, rep.regime.label());
    out.push_str(",\"candidates\":");
    push_points_array_json(out, &rep.candidates);
    out.push_str(",\"frontier_2d\":");
    push_points_array_json(out, &rep.frontier_2d);
    out.push_str(",\"frontier_3d_fidelity\":");
    push_points_array_json(out, &rep.frontier_3d_fidelity);
    out.push_str(",\"frontier_3d_area\":");
    push_points_array_json(out, &rep.frontier_3d_area);
    out.push_str(",\"breakevens\":[");
    for (idx, be) in rep.breakevens.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_breakeven_json(out, be);
    }
    out.push_str("]}");
}

/// Render a single [`RegimeReport`] as deterministic compact JSON.
pub fn render_regime_json(rep: &RegimeReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, crate::pareto::PARETO_SCHEMA_VERSION);
    out.push_str(",\"regime_report\":");
    push_regime_json(&mut out, rep);
    out.push_str("}\n");
    out
}

/// Render a full [`ParetoReport`] as deterministic compact JSON.
pub fn render_pareto_json(report: &ParetoReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"provenance_banner\":");
    push_json_str(&mut out, &report.provenance_banner);
    out.push_str(",\"regimes\":[");
    for (idx, rep) in report.regimes.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_regime_json(&mut out, rep);
    }
    out.push_str("],\"global_frontier_2d\":");
    push_points_array_json(&mut out, &report.global_frontier_2d);
    out.push_str(",\"global_frontier_3d_fidelity\":");
    push_points_array_json(&mut out, &report.global_frontier_3d_fidelity);
    out.push_str(",\"global_frontier_3d_area\":");
    push_points_array_json(&mut out, &report.global_frontier_3d_area);
    out.push_str("}\n");
    out
}

fn format_breakeven(value: BreakevenValue, unit: &str) -> String {
    match value {
        BreakevenValue::Always => "always".into(),
        BreakevenValue::At(v) => format!("{v:.3e} {unit}"),
        BreakevenValue::Band { low, high } => format!("[{low:.3e}, {high:.3e}] {unit}"),
        BreakevenValue::Never => "never".into(),
    }
}

fn write_points_table(out: &mut String, pts: &[ParetoPoint]) {
    let _ = writeln!(
        out,
        "| ID | Architecture | Tag | Calibrated | Energy/op (pJ) | Latency (ns) | Power (mW) | Fidelity | Area (mm^2) |"
    );
    let _ = writeln!(
        out,
        "| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |"
    );
    for pt in pts {
        let _ = writeln!(
            out,
            "| `{}` | {} | `{}` | {} | {:.4} | {:.4} | {:.4} | {:.5} | {:.4} |",
            pt.id,
            pt.architecture.label(),
            pt.provenance_tag,
            if pt.calibrated { "yes" } else { "no" },
            pt.energy_per_op_j * 1.0e12,
            pt.latency_s * 1.0e9,
            pt.power_w * 1.0e3,
            pt.fidelity,
            pt.area_proxy_mm2,
        );
    }
}

/// Render a single [`RegimeReport`] as deterministic Markdown.
pub fn render_regime_markdown(rep: &RegimeReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Regime: {}\n", rep.regime.label());
    let _ = writeln!(out, "### Evaluated Candidates\n");
    write_points_table(&mut out, &rep.candidates);
    let _ = writeln!(out, "\n### 2D Pareto Frontier (Energy, Latency)\n");
    write_points_table(&mut out, &rep.frontier_2d);
    let _ = writeln!(
        out,
        "\n### 3D Pareto Frontier (Energy, Latency, Fidelity)\n"
    );
    write_points_table(&mut out, &rep.frontier_3d_fidelity);
    let _ = writeln!(out, "\n### Pairwise Breakeven Crossings\n");
    let _ = writeln!(
        out,
        "| Breakeven | Challenger vs Reference | Parameter | Crossing | Tag | Note |"
    );
    let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
    for be in &rep.breakevens {
        let _ = writeln!(
            out,
            "| `{}` | {} vs {} | `{}` | {} | `{}` | {} |",
            be.name,
            be.challenger.label(),
            be.reference.label(),
            be.parameter,
            format_breakeven(be.value, be.unit),
            be.provenance_tag,
            be.note,
        );
    }
    out.push('\n');
    out
}

/// Render a complete [`ParetoReport`] as deterministic Markdown.
pub fn render_pareto_markdown(report: &ParetoReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Multi-Architecture Pareto Co-Design Report\n");
    let _ = writeln!(out, "- **Schema**: `{}`", report.schema_version);
    let _ = writeln!(out, "- **Provenance**: {}\n", report.provenance_banner);
    for rep in &report.regimes {
        out.push_str(&render_regime_markdown(rep));
    }
    let _ = writeln!(out, "## Global 2D Pareto Frontier (Energy, Latency)\n");
    write_points_table(&mut out, &report.global_frontier_2d);
    let _ = writeln!(
        out,
        "\n## Global 3D Pareto Frontier (Energy, Latency, Fidelity)\n"
    );
    write_points_table(&mut out, &report.global_frontier_3d_fidelity);
    let _ = writeln!(
        out,
        "\n## Global 3D Pareto Frontier (Energy, Latency, Area)\n"
    );
    write_points_table(&mut out, &report.global_frontier_3d_area);
    out
}
