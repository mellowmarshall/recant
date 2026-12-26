#![doc = "Deterministic wire and table formats for the per-classification projections."]

use crate::tcn_report::{escape_md_cell, push_json_f64, push_json_str};
use crate::tcn_roofline::TcnRoofline;
use std::fmt::Write;

const UNITS: &str = "[I] UNCALIBRATED analytical model units";
const HORIZON: &str = "O(window_step + log2(classes)) discards one frame and one enum. The O(params) baseline also overwrites every int8 coefficient and int32 bias.";

fn labels(out: &mut String, names: &[String]) {
    out.push('[');
    for (i, name) in names.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        push_json_str(out, name);
    }
    out.push(']');
}

impl TcnRoofline {
    fn counts(&self) -> [(&'static str, u64); 16] {
        let w = &self.lifecycle;
        [
            ("parameter_count", self.parameter_count as u64),
            ("total_weight_bits", self.total_weight_bits),
            ("bias_bits", self.bias_bits),
            ("parked_storage_bits", self.parked_storage_bits),
            ("parked_storage_bytes", self.parked_storage_bytes),
            ("rom_bytes", self.rom_bytes as u64),
            ("active_scratch_words", self.active_scratch_words as u64),
            ("parked_weight_words", w.parked_weight_words as u64),
            ("active_weight_words", w.active_weight_words as u64),
            ("park_ops", w.park_ops),
            ("wake_ops", w.wake_ops),
            ("burn_sites", w.burn_sites as u64),
            ("input_horizon_bits", self.input_horizon_bits),
            ("output_horizon_bits", self.output_horizon_bits),
            (
                "total_erasure_bits_per_step",
                self.total_erasure_bits_per_step,
            ),
            (
                "irreversible_baseline_bits",
                self.irreversible_baseline_bits,
            ),
        ]
    }

    /// Compact RFC 8259 JSON. Non-finite duty fractions become null.
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"schema":"recant.onnx.tcn_roofline.v1","models":"#);
        labels(&mut out, &self.models);
        out.push_str(r#","outputs":"#);
        labels(&mut out, &self.outputs);
        out.push_str(r#","units":"#);
        push_json_str(&mut out, UNITS);
        out.push_str(r#","horizon_model":"#);
        push_json_str(&mut out, HORIZON);
        let w = &self.lifecycle;
        let _ = write!(
            out,
            r#","measured_hardware_energy":{},"classification":"{}","park_sound":{},"involutive":{}"#,
            self.provenance.measured_hardware_energy,
            w.classification.as_str(),
            w.park_sound,
            w.involutive
        );
        for (key, value) in self.counts() {
            let _ = write!(out, r#","{key}":{value}"#);
        }
        out.push_str(r#","park_duty_cycle_frac":"#);
        push_json_f64(&mut out, w.park_duty_cycle_frac);
        out.push_str(r#","projections":["#);
        for (i, p) in self.projections.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, r#"{{"arch":"{}","model_id":"#, p.arch.name());
            push_json_str(&mut out, p.provenance.model_id);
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
        out.push_str("]}\n");
        out
    }

    /// Markdown tables with escaped caller-supplied names and labels.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# TCN classification\n\n{UNITS}\n\n{HORIZON}\n\n");
        out.push_str("| Inputs and outputs | Labels in order |\n|---|---|\n");
        for (kind, names) in [("Models", &self.models), ("Outputs", &self.outputs)] {
            let _ = writeln!(out, "| {kind} | {} |", escape_md_cell(&names.join(", ")));
        }
        out.push_str("\n| Per classification | Value |\n|---|---:|\n");
        let w = &self.lifecycle;
        let _ = writeln!(
            out,
            "| measured_hardware_energy | {} |",
            self.provenance.measured_hardware_energy
        );
        let _ = writeln!(out, "| classification | {} |", w.classification.as_str());
        let _ = writeln!(out, "| park_sound | {} |", w.park_sound);
        let _ = writeln!(out, "| involutive | {} |", w.involutive);
        for (key, value) in self.counts() {
            let _ = writeln!(out, "| {key} | {value} |");
        }
        out.push_str("| park_duty_cycle_frac | ");
        push_json_f64(&mut out, w.park_duty_cycle_frac);
        out.push_str(" |\n\n| Target | Total | Execution | Hold | Park/wake | Burn | Depth |\n|---|---:|---:|---:|---:|---:|---:|\n");
        for p in &self.projections {
            let m = &p.projection;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} |",
                p.arch.name(),
                p.total_cost,
                m.execution_cost,
                m.hold_cost,
                p.breakdown.park_wake.cost,
                m.burn_penalty,
                m.depth
            );
        }
        out
    }
}
