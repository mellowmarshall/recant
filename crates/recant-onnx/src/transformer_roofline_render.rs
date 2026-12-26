//! Deterministic reports in caller order with exact word-step counts.

use crate::tcn_report::{escape_md_cell, push_json_str};
use crate::transformer_roofline::TransformerRoofline;
use std::fmt::Write;

const UNITS: &str = "[I] UNCALIBRATED analytical model units";

fn fraction(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".into()
    }
}

impl TransformerRoofline {
    fn counts(&self) -> [(&'static str, u64); 21] {
        let w = &self.lifecycle;
        [
            ("num_layers", self.heads_per_layer.len() as u64),
            ("tokens", self.tokens as u64),
            ("width", self.width as u64),
            ("parameter_count", self.parameter_count as u64),
            ("total_weight_bits", self.total_weight_bits),
            ("bias_bits", self.bias_bits),
            ("normalization_bits", self.normalization_bits),
            ("parked_weight_words", w.parked_weight_words as u64),
            ("parked_storage_bytes", self.parked_storage_bytes as u64),
            ("active_weight_words", w.active_weight_words as u64),
            ("active_weight_bytes", self.active_weight_bytes as u64),
            ("rom_bytes", self.rom_bytes as u64),
            ("ancilla_words", self.ancilla_words as u64),
            ("instruction_count", self.instruction_count as u64),
            ("block_count", self.block_count as u64),
            ("burn_sites", w.burn_sites as u64),
            ("park_ops", w.park_ops),
            ("wake_ops", w.wake_ops),
            ("parked_word_steps", w.parked_word_steps),
            ("forward_steps", w.forward_steps),
            ("backward_steps", w.backward_steps),
        ]
    }

    fn flags(&self) -> [(&'static str, bool); 6] {
        let w = &self.lifecycle;
        [
            (
                "measured_hardware_energy",
                self.provenance.measured_hardware_energy,
            ),
            ("park_sound", w.park_sound),
            ("involutive", w.involutive),
            ("forward_parity_verified", w.forward_parity_verified),
            ("scratch_zero_verified", w.scratch_zero_verified),
            (
                "backward_restoration_verified",
                w.backward_restoration_verified,
            ),
        ]
    }

    fn write_json(&self, out: &mut String) {
        out.push_str(r#"{"schema":"recant.onnx.transformer_roofline.v1","name":"#);
        push_json_str(out, &self.name);
        let w = &self.lifecycle;
        let _ = write!(
            out,
            r#","policy":"{}","units":"{UNITS}","classification":"{}","heads_per_layer":["#,
            self.policy.as_str(),
            w.classification.as_str()
        );
        for (i, heads) in self.heads_per_layer.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, "{heads}");
        }
        out.push(']');
        for (key, value) in self.counts() {
            let _ = write!(out, r#","{key}":{value}"#);
        }
        for (key, value) in self.flags() {
            let _ = write!(out, r#","{key}":{value}"#);
        }
        let _ = write!(
            out,
            r#","park_duty_cycle_frac":{},"projections":["#,
            fraction(w.park_duty_cycle_frac)
        );
        for (i, p) in self.projections.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, r#"{{"arch":"{}","model_id":"#, p.arch.name());
            push_json_str(out, p.provenance.model_id);
            let m = &p.projection;
            let _ = write!(
                out,
                r#","total_cost":{},"execution_cost":{},"hold_cost":{},"park_wake_cost":{},"burn_penalty":{},"depth":{}}}"#,
                p.total_cost,
                m.execution_cost,
                m.hold_cost,
                p.breakdown.park_wake.cost,
                m.burn_penalty,
                m.depth
            );
        }
        out.push_str("]}");
    }

    /// Strict RFC 8259 JSON with round-trippable duty and null for non-finite values.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out.push('\n');
        out
    }

    /// Render the model, measured lifecycle and architecture bounds as tables.
    pub fn to_markdown(&self) -> String {
        comparison_markdown(std::slice::from_ref(self))
    }
}

/// A JSON array of complete rooflines in input order.
pub fn comparison_json(reports: &[TransformerRoofline]) -> String {
    let mut out = String::from("[");
    for (i, report) in reports.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        report.write_json(&mut out);
    }
    out.push_str("]\n");
    out
}

/// Compare storage, verification and static costs. Case numbers identify
/// configurations even when display names coincide.
pub fn comparison_markdown(reports: &[TransformerRoofline]) -> String {
    let mut out = format!("# Transformer roofline\n\n{UNITS}\n\n");
    out.push_str("Duty includes setup and teardown. Peak awake weights exclude the all-live main boundaries.\n\n");
    out.push_str("| Case | Model | Policy | Layers | Heads by layer | Tokens | Width | Parameters | Weight bits | Bias bits | Norm bits |\n|---:|---|---|---:|---|---:|---:|---:|---:|---:|---:|\n");
    for (i, r) in reports.iter().enumerate() {
        let name = escape_md_cell(&r.name)
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = writeln!(
            out,
            "| {} | {name} | {} | {} | {:?} | {} | {} | {} | {} | {} | {} |",
            i + 1,
            r.policy.as_str(),
            r.heads_per_layer.len(),
            r.heads_per_layer,
            r.tokens,
            r.width,
            r.parameter_count,
            r.total_weight_bits,
            r.bias_bits,
            r.normalization_bits
        );
    }
    out.push_str("\n| Case | Bank words | Bank bytes | Peak awake words | Peak awake bytes | ROM bytes | Ancilla words | Park | Wake | Parked word-steps | Duty |\n|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for (i, r) in reports.iter().enumerate() {
        let w = &r.lifecycle;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            i + 1,
            w.parked_weight_words,
            r.parked_storage_bytes,
            w.active_weight_words,
            r.active_weight_bytes,
            r.rom_bytes,
            r.ancilla_words,
            w.park_ops,
            w.wake_ops,
            w.parked_word_steps,
            fraction(w.park_duty_cycle_frac)
        );
    }
    out.push_str("\n| Case | Instructions | Blocks | Burn sites | Charge | Park sound | Involutive | Forward steps | Backward steps | Parity | Clean scratch | Restored |\n|---:|---:|---:|---:|---|---|---|---:|---:|---|---|---|\n");
    for (i, r) in reports.iter().enumerate() {
        let w = &r.lifecycle;
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            i + 1,
            r.instruction_count,
            r.block_count,
            w.burn_sites,
            w.classification.as_str(),
            w.park_sound,
            w.involutive,
            w.forward_steps,
            w.backward_steps,
            w.forward_parity_verified,
            w.scratch_zero_verified,
            w.backward_restoration_verified
        );
    }
    out.push_str("\n| Case | Target | Total | Execution | Hold | Park/wake | Burn | Depth |\n|---:|---|---:|---:|---:|---:|---:|---:|\n");
    for (i, r) in reports.iter().enumerate() {
        for p in &r.projections {
            let m = &p.projection;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} |",
                i + 1,
                p.arch.name(),
                p.total_cost,
                m.execution_cost,
                m.hold_cost,
                p.breakdown.park_wake.cost,
                m.burn_penalty,
                m.depth
            );
        }
    }
    out
}
