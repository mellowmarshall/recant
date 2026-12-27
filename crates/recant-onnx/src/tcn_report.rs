//! Canonical RFC 8259 JSON and deterministic Markdown report renderers for
//! reversible dilated TCN stream classifier telemetry.

use crate::tcn_stream::{TcnStepTrace, TcnStreamReport};
use std::fmt::Write;

/// Canonical JSON schema version for [`TcnStreamReport`].
pub const TCN_REPORT_SCHEMA_VERSION: &str = "1.0.0";

pub(crate) fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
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

pub(crate) fn push_json_f64(out: &mut String, v: f64) {
    if v.is_finite() {
        let _ = write!(out, "{v:.6}");
    } else {
        out.push_str("null");
    }
}

fn push_i8_array(out: &mut String, vals: &[i8]) {
    out.push('[');
    for (idx, &v) in vals.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        let _ = write!(out, "{v}");
    }
    out.push(']');
}

pub(crate) fn push_i32_array(out: &mut String, vals: &[i32]) {
    out.push('[');
    for (idx, &v) in vals.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        let _ = write!(out, "{v}");
    }
    out.push(']');
}

fn push_step_json(out: &mut String, trace: &TcnStepTrace) {
    let _ = write!(out, "{{\"step\":{},\"input_frame\":", trace.step);
    push_i8_array(out, &trace.input_frame);
    out.push_str(",\"evicted_frame\":");
    push_i8_array(out, &trace.evicted_frame);
    let _ = write!(
        out,
        ",\"predicted_class_id\":{},\"predicted_label\":",
        trace.predicted_class_id
    );
    push_json_str(out, &trace.predicted_label);
    out.push_str(",\"reference_logits\":");
    push_i32_array(out, &trace.reference_logits);
    let _ = write!(
        out,
        ",\"scratch_zero_verified\":{},\"reverse_roundtrip_verified\":{},\"forward_steps\":{},\"backward_steps\":{}}}",
        trace.scratch_zero_verified,
        trace.reverse_roundtrip_verified,
        trace.forward_steps,
        trace.backward_steps
    );
}

/// Render [`TcnStreamReport`] as canonical compact RFC 8259 JSON with full string
/// escaping and non-finite float guarding.
pub fn render_tcn_report_json(report: &TcnStreamReport) -> String {
    let mut out = String::new();
    out.push_str("{\"schema_version\":");
    push_json_str(&mut out, report.schema_version);
    out.push_str(",\"model_name\":");
    push_json_str(&mut out, &report.model_name);
    let _ = write!(
        out,
        ",\"window_len\":{},\"in_channels\":{},\"num_layers\":{},\"num_classes\":{},\"receptive_field\":{},\"class_labels\":[",
        report.window_len,
        report.in_channels,
        report.num_layers,
        report.num_classes,
        report.receptive_field
    );
    for (idx, label) in report.class_labels.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_json_str(&mut out, label);
    }
    let _ = write!(
        out,
        "],\"macs_per_step\":{},\"naive_activation_cells\":{},\"reversible_peak_scratch_cells\":{},\"residual_garbage_cells\":{},\"burn_ops\":{},\"static_erased_bits\":{},\"input_horizon_bits\":{},\"output_horizon_bits\":{},\"total_erasure_bits_per_step\":{},\"erasure_reduction_ratio\":",
        report.macs_per_step,
        report.naive_activation_cells,
        report.reversible_peak_scratch_cells,
        report.residual_garbage_cells,
        report.burn_ops,
        report.static_erased_bits,
        report.input_horizon_bits,
        report.output_horizon_bits,
        report.total_erasure_bits_per_step
    );
    push_json_f64(&mut out, report.erasure_reduction_ratio);
    let _ = write!(
        out,
        ",\"all_parity_verified\":{},\"all_scratch_zero_verified\":{},\"all_reverse_roundtrip_verified\":{},\"steps\":[",
        report.all_parity_verified,
        report.all_scratch_zero_verified,
        report.all_reverse_roundtrip_verified
    );
    for (idx, step) in report.steps.iter().enumerate() {
        if idx != 0 {
            out.push(',');
        }
        push_step_json(&mut out, step);
    }
    out.push_str("]}\n");
    out
}

pub(crate) fn escape_md_cell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\|"),
            '`' => out.push_str("\\`"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn format_i8_vec(vals: &[i8]) -> String {
    let mut out = String::from("[");
    for (idx, &v) in vals.iter().enumerate() {
        if idx != 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{v}");
    }
    out.push(']');
    out
}

/// Render [`TcnStreamReport`] as deterministic Markdown summary and per-step trace tables.
pub fn render_tcn_report_markdown(report: &TcnStreamReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Reversible Dilated TCN Stream Classifier Report: {}\n",
        escape_md_cell(&report.model_name)
    );
    let _ = writeln!(out, "- Schema version: `{}`", report.schema_version);
    let _ = writeln!(
        out,
        "- Geometry: window={}, channels={}, layers={}, classes={}, receptive_field={}\n",
        report.window_len,
        report.in_channels,
        report.num_layers,
        report.num_classes,
        report.receptive_field
    );
    out.push_str("## Reversible Accounting Summary\n\n");
    out.push_str("| Metric | Value |\n");
    out.push_str("|---|---|\n");
    let _ = writeln!(out, "| `macs_per_step` | {} |", report.macs_per_step);
    let _ = writeln!(
        out,
        "| `naive_activation_cells` | {} |",
        report.naive_activation_cells
    );
    let _ = writeln!(
        out,
        "| `reversible_peak_scratch_cells` | {} |",
        report.reversible_peak_scratch_cells
    );
    let _ = writeln!(
        out,
        "| `residual_garbage_cells` | {} |",
        report.residual_garbage_cells
    );
    let _ = writeln!(out, "| `burn_ops` | {} |", report.burn_ops);
    let _ = writeln!(
        out,
        "| `input_horizon_bits` | {} |",
        report.input_horizon_bits
    );
    let _ = writeln!(
        out,
        "| `output_horizon_bits` | {} |",
        report.output_horizon_bits
    );
    let _ = writeln!(
        out,
        "| `total_erasure_bits_per_step` | {} |",
        report.total_erasure_bits_per_step
    );
    let ratio_str = if report.erasure_reduction_ratio.is_finite() {
        format!("{:.3}x", report.erasure_reduction_ratio)
    } else {
        "n/a".to_string()
    };
    let _ = writeln!(out, "| `erasure_reduction_ratio` | {ratio_str} |\n");
    out.push_str("## Streaming Trace\n\n");
    out.push_str(
        "| Step | Input Frame | Class ID | Predicted Label | Scratch Zero | Reverse Roundtrip |\n",
    );
    out.push_str("|---:|---|---:|---|---|---|\n");
    for step in &report.steps {
        let _ = writeln!(
            out,
            "| {} | `{}` | {} | `{}` | {} | {} |",
            step.step,
            format_i8_vec(&step.input_frame),
            step.predicted_class_id,
            escape_md_cell(&step.predicted_label),
            step.scratch_zero_verified,
            step.reverse_roundtrip_verified
        );
    }
    out
}
