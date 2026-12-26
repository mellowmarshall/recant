//! Stable interchange and display of paired signoff evidence.

use crate::adiabatic_emit::push_json_escaped;
use crate::balanced_signoff::{ArtifactSummary, BalancedSignoff, BalancedSignoffPack};
use crate::multiarch_report::finite;
use crate::physical_spec::{PhysicalTarget, Waveform};
use crate::signoff::SignoffVerdict;
use std::fmt::Write;

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '|' | '`' | '\\' | '[' | ']' | '*' => {
                let _ = write!(out, "&#{};", c as u32);
            }
            x if x.is_control() => {
                let _ = write!(out, "&#{};", x as u32);
            }
            _ => out.push(c),
        }
    }
    out
}

fn artifact_json(out: &mut String, a: &ArtifactSummary) {
    let _ = write!(
        out,
        r#"{{"lines":{},"instances":{},"fnv1a":"{:016x}","sha256":"#,
        a.lines, a.instances, a.fnv1a
    );
    push_json_escaped(out, &a.sha256);
    out.push('}');
}

impl BalancedSignoff {
    fn target_name(&self) -> &'static str {
        match self.target {
            PhysicalTarget::Adiabatic2Lal4Phase => "2LAL",
            PhysicalTarget::AdiabaticS2Lal8Phase => "S2LAL",
            PhysicalTarget::RtwoResonantMesh8Tap => "RTWO",
            PhysicalTarget::OpticalMziPassive => "Optical",
        }
    }

    fn outcome(&self) -> (&'static str, &[String]) {
        match &self.verdict {
            SignoffVerdict::Pass => ("Pass", &[]),
            SignoffVerdict::Fail(reasons) => ("Fail", reasons),
        }
    }

    #[doc = "Render the final-cycle rail measurements of this comparison from ngspice."]
    pub fn rail_energy_markdown(&self, output: &str) -> Result<String, String> {
        let e = self
            .evidence
            .as_ref()
            .ok_or("missing comparison evidence")?;
        let values = recant_spice::ngspice::values(output);
        let mut out = format!(
            "\n### {} on {} ({} periods)\n\n| Final period | Baseline | Balanced |\n|---|---:|---:|\n",
            escape(&self.name),
            self.target_name(),
            e.transient.cycles
        );
        let mut row = |key: &str, label: &str| -> Result<(), String> {
            let read = |tag: &str| {
                let name = format!("e_{tag}_{key}");
                values
                    .get(&name)
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| format!("missing or nonfinite measurement {name}"))
            };
            let _ = writeln!(
                out,
                "| {label} | {:.5e} | {:.5e} |",
                read("base")?,
                read("bal")?
            );
            Ok(())
        };
        for k in 0..e.balance.spec.phase_count {
            row(&format!("phi{k}"), &format!("phi{k} (J)"))?;
        }
        row("total", "Total (J)")?;
        row("imbalance", "Max minus min (J)")?;
        row("ratio", "Max/min (−1 if min is nonpositive)")?;
        Ok(out)
    }

    /// RFC 8259 object including the complete physical report. Absent
    /// evidence and nonfinite measurements use JSON null.
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"name":"#);
        push_json_escaped(&mut out, &self.name);
        let (verdict, reasons) = self.outcome();
        let _ = write!(
            out,
            r#","target":"{}","vectors":{},"verdict":"{verdict}","reasons":["#,
            self.target_name(),
            self.vectors
        );
        for (i, reason) in reasons.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            push_json_escaped(&mut out, reason);
        }
        out.push_str(r#"],"evidence":"#);
        if let Some(e) = &self.evidence {
            let t = e.transient;
            let source = match e.balance.spec.waveform {
                Waveform::SinusoidalResonant => "SIN",
                Waveform::TrapezoidalAdiabatic => "PWL",
                Waveform::PassiveOptical => "none",
            };
            let _ = write!(
                out,
                r#"{{"balance":{},"transient":{{"waveform":"{source}","vdd_v":{},"freq_hz":{},"cycles":{},"t_step_s":{}}},"verilog":"#,
                e.balance.to_json(),
                finite(t.vdd_v),
                finite(t.freq_hz),
                t.cycles,
                finite(t.t_step_s)
            );
            artifact_json(&mut out, &e.verilog);
            out.push_str(r#","spice":"#);
            artifact_json(&mut out, &e.spice);
            out.push('}');
        } else {
            out.push_str("null");
        }
        out.push('}');
        out
    }
}

impl BalancedSignoffPack {
    /// Deterministic JSON in workload order.
    pub fn to_json(&self) -> String {
        let rows: Vec<_> = self
            .comparisons
            .iter()
            .map(BalancedSignoff::to_json)
            .collect();
        format!(
            "{{\"schema_version\":\"1.0.0\",\"comparisons\":[{}]}}\n",
            rows.join(",")
        )
    }

    /// Sanitized comparison table and file digest manifest.
    pub fn to_markdown(&self) -> String {
        let mut out = String::from(
            "# Phase-balanced signoff\n\n[I] UNCALIBRATED static loads and switch models. Latencies are phase steps. 2LAL and S2LAL use overlapping PWL ramps. RTWO uses eight sinusoidal taps. Switch hysteresis preserves the selected rail above 90% of peak voltage. The forward switches lack a reverse pass gate and a hold latch during recovery. Ideal sources omit resonator dynamics. The decks use first-order Gear integration to damp switch ringing. Energy depends on the time step. The verdict covers structure and equivalence only.\n\n",
        );
        out.push_str("| Kernel | Target | Vectors | Verdict | m before | m after | Variance reduction (%) | Skew passed | Latency before | Latency after | Added buffers | Verilog lines / cells | SPICE lines / cells |\n|---|---|---:|---|---:|---:|---:|---|---:|---:|---:|---:|---:|\n");
        let mut manifest = String::from(
            "\n## File digests\n\n| Kernel | Target | File | SHA-256 | FNV-1a |\n|---|---|---|---|---|\n",
        );
        for row in &self.comparisons {
            let name = escape(&row.name);
            let target = row.target_name();
            let (verdict, reasons) = row.outcome();
            let _ = write!(out, "| {name} | {target} | {} | {verdict}", row.vectors);
            for reason in reasons {
                let _ = write!(out, " — {}", escape(reason));
            }
            if let Some(e) = &row.evidence {
                let b = &e.balance;
                let _ = writeln!(
                    out,
                    " | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} / {} |",
                    finite(b.before.modulation_depth),
                    finite(b.after.modulation_depth),
                    finite(b.variance_reduction_pct),
                    b.skew_passed,
                    b.before.latency,
                    b.after.latency,
                    b.added_alignment_buffers,
                    e.verilog.lines,
                    e.verilog.instances,
                    e.spice.lines,
                    e.spice.instances
                );
                for (file, a) in [("Verilog", &e.verilog), ("SPICE", &e.spice)] {
                    let _ = writeln!(
                        manifest,
                        "| {name} | {target} | {file} | {} | {:016x} |",
                        escape(&a.sha256),
                        a.fnv1a
                    );
                }
            } else {
                out.push_str(" | — | — | — | — | — | — | — | — | — |\n");
            }
        }
        out.push_str(&manifest);
        out
    }
}
