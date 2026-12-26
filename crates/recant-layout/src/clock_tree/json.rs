//! Canonical RFC 8259 JSON signoff exporter for balanced adiabatic H-tree clocks.

use std::fmt::Write;

use super::elmore::ClockTreeSignoff;
use super::render::validate_export_inputs;
use super::router::RoutedClockTree;
use super::{CLOCK_TREE_SCHEMA_VERSION, ClockTreeError};
use crate::rules::Rules;

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_json_f64(out: &mut String, v: f64) -> Result<(), ClockTreeError> {
    if !v.is_finite() {
        return Err(ClockTreeError::RenderError(format!(
            "non-finite JSON float value {v}"
        )));
    }
    if v == 0.0 {
        out.push_str("0.0");
    } else if v.abs() < 1e-4 || v.abs() >= 1e7 {
        let _ = write!(out, "{v:.9e}");
    } else {
        let _ = write!(out, "{v:.9}");
    }
    Ok(())
}

/// Serialize `tree` and `signoff` to deterministic RFC 8259 JSON (`schema_version = "1.0.0"`).
pub fn render_clock_tree_json(
    tree: &RoutedClockTree,
    signoff: &ClockTreeSignoff,
    r: &Rules,
) -> Result<String, ClockTreeError> {
    validate_export_inputs(tree, signoff, r)?;
    let mut out = String::with_capacity(2048 + signoff.phases.len() * 320);
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, CLOCK_TREE_SCHEMA_VERSION);
    out.push_str(",\"delay_model\":");
    push_json_str(&mut out, signoff.delay_model);
    out.push_str(",\"provenance\":");
    push_json_str(&mut out, signoff.provenance);
    out.push_str(",\"name\":");
    push_json_str(&mut out, &signoff.name);
    out.push_str(",\"family\":");
    push_json_str(&mut out, signoff.family.as_str());
    let _ = write!(
        out,
        ",\"phase_count\":{},\"rows\":{},\"cols\":{},\"width_nm\":",
        signoff.phases.len(),
        signoff.rows,
        signoff.cols
    );
    push_json_f64(&mut out, signoff.width_nm)?;
    out.push_str(",\"height_nm\":");
    push_json_f64(&mut out, signoff.height_nm)?;
    out.push_str(",\"t_ramp_s\":");
    push_json_f64(&mut out, signoff.t_ramp_s)?;
    out.push_str(",\"max_elmore_s\":");
    push_json_f64(&mut out, signoff.max_elmore_s)?;
    out.push_str(",\"max_skew_s\":");
    push_json_f64(&mut out, signoff.max_skew_s)?;
    out.push_str(",\"worst_tau_elmore_s\":");
    push_json_f64(&mut out, signoff.worst_tau_elmore_s)?;
    out.push_str(",\"min_tau_elmore_s\":");
    push_json_f64(&mut out, signoff.min_tau_elmore_s)?;
    out.push_str(",\"delta_tau_max_s\":");
    push_json_f64(&mut out, signoff.delta_tau_max_s)?;
    let _ = write!(
        out,
        ",\"drc_violation_count\":{},\"status\":",
        signoff.drc_violations.len()
    );
    push_json_str(&mut out, signoff.status.as_str());
    out.push_str(",\"failure_reasons\":[");
    for (i, reason) in signoff.failure_reasons.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, reason);
    }
    out.push_str("],\"phases\":[");
    for (i, pm) in signoff.phases.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"phase_index\":{},\"name\":", pm.phase_index);
        push_json_str(&mut out, &pm.name);
        out.push_str(",\"total_wirelength_nm\":");
        push_json_f64(&mut out, pm.total_wirelength_nm)?;
        out.push_str(",\"total_wirelength_um\":");
        push_json_f64(&mut out, pm.total_wirelength_um)?;
        out.push_str(",\"m4_wirelength_um\":");
        push_json_f64(&mut out, pm.m4_wirelength_um)?;
        out.push_str(",\"m5_wirelength_um\":");
        push_json_f64(&mut out, pm.m5_wirelength_um)?;
        let _ = write!(out, ",\"via_count\":{},\"r_clk_ohm\":", pm.via_count);
        push_json_f64(&mut out, pm.r_clk_ohm)?;
        out.push_str(",\"c_wire_f\":");
        push_json_f64(&mut out, pm.c_wire_f)?;
        out.push_str(",\"c_leaf_total_f\":");
        push_json_f64(&mut out, pm.c_leaf_total_f)?;
        out.push_str(",\"c_clk_f\":");
        push_json_f64(&mut out, pm.c_clk_f)?;
        out.push_str(",\"tau_elmore_s\":");
        push_json_f64(&mut out, pm.tau_elmore_s)?;
        out.push_str(",\"tau_min_s\":");
        push_json_f64(&mut out, pm.tau_min_s)?;
        out.push_str(",\"intra_phase_skew_s\":");
        push_json_f64(&mut out, pm.intra_phase_skew_s)?;
        out.push('}');
    }
    out.push_str("],\"drc_violations\":[");
    for (i, v) in signoff.drc_violations.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"kind\":");
        push_json_str(&mut out, &format!("{:?}", v.kind));
        out.push_str(",\"rule\":");
        push_json_str(&mut out, &v.rule);
        out.push_str(",\"detail\":");
        push_json_str(&mut out, &v.detail);
        out.push('}');
    }
    out.push_str("]}");
    Ok(out)
}
