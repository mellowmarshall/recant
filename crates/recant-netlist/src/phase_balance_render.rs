use crate::adiabatic_emit::push_json_escaped;
use crate::multiarch_report::{finite, markdown_text};
use crate::phase_balance::{PhaseBalanceReport, PhaseHistogram};
use crate::physical_spec::PhysicalTargetSpec;
use std::fmt::Write;

fn histogram(h: &PhaseHistogram) -> String {
    let caps = h
        .capacitance_f
        .iter()
        .copied()
        .map(finite)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"capacitance_f":[{caps}],"modulation_depth":{},"peak_to_mean":{},"std_dev_f":{},"skew_s":{},"latency":{},"buffers":{}}}"#,
        finite(h.modulation_depth),
        finite(h.peak_to_mean),
        finite(h.std_dev_f),
        finite(h.skew_s),
        h.latency,
        h.buffers
    )
}

impl PhaseBalanceReport {
    /// JSON with SI units and null for non-finite numbers.
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"schema_version":"1.0.0","name":"#);
        push_json_escaped(&mut out, &self.name);
        let s = self.spec;
        let _ = write!(
            out,
            r#","target":"{:?}","phase_count":{},"waveform":"{:?}","provenance":"{}","model":"{}""#,
            s.target,
            s.phase_count,
            s.waveform,
            PhysicalTargetSpec::PROVENANCE,
            PhysicalTargetSpec::MODEL
        );
        for (name, value) in [
            ("eval_fraction", s.eval_fraction),
            ("hold_fraction", s.hold_fraction),
            ("recover_fraction", s.recover_fraction),
            ("branch_predication_overhead", s.branch_predication_overhead),
            ("unit_gate_cap_f", s.unit_gate_cap_f),
            ("buffer_cap_f", s.buffer_cap_f),
            ("drive_resistance_ohm", s.drive_resistance_ohm),
            ("max_phase_cap_f", s.max_phase_cap_f),
            ("max_phase_imbalance_ratio", s.max_phase_imbalance_ratio),
            ("max_skew_s", s.max_skew_s),
            ("variance_reduction_pct", self.variance_reduction_pct),
        ] {
            let _ = write!(out, r#","{name}":{}"#, finite(value));
        }
        let _ = write!(
            out,
            r#","before":{},"after":{},"added_alignment_buffers":{},"skew_passed":{},"functional_equivalence_verified":{}}}"#,
            histogram(&self.before),
            histogram(&self.after),
            self.added_alignment_buffers,
            self.skew_passed,
            self.functional_equivalence_verified
        );
        out
    }

    /// Per-phase capacitance and comparison of the two pipelines.
    pub fn to_markdown(&self) -> String {
        let (a, b) = (&self.before, &self.after);
        let name = markdown_text(&self.name).replace('\u{60}', "&#96;");
        let mut out = format!(
            "## Phase balance for {name}\n\n{:?} · {} · {}\n\n| Phase | Before (F) | After (F) |\n|---:|---:|---:|\n",
            self.spec.target,
            PhysicalTargetSpec::PROVENANCE,
            PhysicalTargetSpec::MODEL
        );
        for (i, (l, r)) in a.capacitance_f.iter().zip(&b.capacitance_f).enumerate() {
            let _ = writeln!(out, "| {i} | {l:.6e} | {r:.6e} |");
        }
        out.push_str("\n| Metric | Before | After |\n|---|---:|---:|\n");
        for (metric, l, r) in [
            ("Modulation depth", a.modulation_depth, b.modulation_depth),
            ("Peak / mean", a.peak_to_mean, b.peak_to_mean),
            ("Standard deviation (F)", a.std_dev_f, b.std_dev_f),
            ("Estimated skew (s)", a.skew_s, b.skew_s),
        ] {
            let _ = writeln!(out, "| {metric} | {l:.6e} | {r:.6e} |");
        }
        let _ = writeln!(
            out,
            "| Stages | {} | {} |\n| Buffers | {} | {} |\n",
            a.latency, b.latency, a.buffers, b.buffers
        );
        let _ = writeln!(
            out,
            "Variance reduction {:.4}%. Added alignment buffers {}. Skew passed {}. Functional equivalence verified {}.",
            self.variance_reduction_pct,
            self.added_alignment_buffers,
            self.skew_passed,
            self.functional_equivalence_verified
        );
        out
    }
}
