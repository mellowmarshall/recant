//! Fixed-order RFC 8259 JSON and Markdown placement comparisons.

use std::fmt::Write;

use crate::hybrid_report::push_json_str;

use super::{
    HYBRID_PARTITION_SCHEMA_VERSION, HybridPartitionReport, PROVENANCE, Partition, StageCost,
};

fn number(x: f64) -> String {
    if x.is_finite() {
        format!("{x:?}")
    } else {
        "null".into()
    }
}

fn cost(value: Option<StageCost>) -> String {
    value.map_or_else(
        || "null".into(),
        |v| {
            format!(
                r#"{{"energy_j":{},"latency_s":{},"fidelity":{}}}"#,
                number(v.energy_j),
                number(v.latency_s),
                number(v.fidelity)
            )
        },
    )
}

fn placement(out: &mut String, path: Option<&Partition>) {
    let Some(p) = path else {
        out.push_str("null");
        return;
    };
    out.push_str(r#"{"assignment":["#);
    for (i, domain) in p.assignment.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        push_json_str(out, &format!("{domain:?}"));
    }
    let _ = write!(
        out,
        concat!(
            r#"],"eoe_crossings":{},"chip_crossings":{},"total_energy_j":{},"#,
            r#""total_latency_s":{},"edp_js":{},"cumulative_fidelity":{},"#,
            r#""energy_savings_vs_2lal":{},"meets_constraints":{}}}"#
        ),
        p.eoe_crossings,
        p.chip_crossings,
        number(p.total_energy_j),
        number(p.total_latency_s),
        number(p.edp_js),
        number(p.cumulative_fidelity),
        number(p.energy_savings_vs_2lal),
        p.meets_constraints
    );
}

fn cell(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\\', "&#92;")
        .replace('|', "&#124;")
        .replace('`', "&#96;")
        .replace(['\u{2028}', '\u{2029}'], " ")
        .replace(char::is_control, " ")
}

impl HybridPartitionReport {
    fn comparisons(&self) -> [(&'static str, Option<&Partition>); 4] {
        [
            ("all_2lal", Some(&self.all_2lal)),
            ("all_photonic_si", self.all_photonic_si.as_ref()),
            ("all_photonic_ln", self.all_photonic_ln.as_ref()),
            ("optimal_hybrid", Some(&self.optimal_hybrid)),
        ]
    }

    /// Round-trip numeric precision. Non-finite fields in edited reports
    /// are null, as are unsupported optical mappings and absent constraints.
    pub fn to_json(&self) -> String {
        let s = &self.spec;
        let b = s.overhead;
        let mut out = String::from(r#"{"schema_version":"#);
        push_json_str(&mut out, HYBRID_PARTITION_SCHEMA_VERSION);
        out.push_str(r#","provenance":"#);
        push_json_str(&mut out, PROVENANCE);
        out.push_str(r#","stage2_label":"#);
        push_json_str(&mut out, &self.stage2_label);
        out.push_str(r#","objective":"#);
        push_json_str(&mut out, &format!("{:?}", s.objective));
        let _ = write!(
            out,
            concat!(
                r#","f_sym_hz":{},"max_latency_s":{},"min_cumulative_fidelity":{},"#,
                r#""host_entry":{},"host_exit":{},"overhead":{{"e_to_o_energy_j":{},"#,
                r#""e_to_o_latency_s":{},"o_to_e_energy_j":{},"o_to_e_latency_s":{},"#,
                r#""chip_crossing_energy_j":{},"chip_crossing_latency_s":{}}},"stages":["#
            ),
            number(s.f_sym_hz),
            s.max_latency_s.map_or_else(|| "null".into(), number),
            s.min_cumulative_fidelity
                .map_or_else(|| "null".into(), number),
            s.host_entry,
            s.host_exit,
            number(b.e_to_o_energy_j),
            number(b.e_to_o_latency_s),
            number(b.o_to_e_energy_j),
            number(b.o_to_e_latency_s),
            number(b.chip_crossing_energy_j),
            number(b.chip_crossing_latency_s),
        );
        for (i, (stage, prices)) in s.stages.iter().zip(&self.prices).enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str(r#"{"name":"#);
            push_json_str(&mut out, &stage.name);
            out.push_str(r#","kind":"#);
            push_json_str(&mut out, &format!("{:?}", stage.kind));
            let _ = write!(
                out,
                r#","adiabatic_2lal":{},"photonic_si":{},"photonic_ln":{}}}"#,
                cost(Some(prices.digital)),
                cost(prices.si),
                cost(prices.ln)
            );
        }
        out.push(']');
        for (name, path) in self.comparisons() {
            out.push(',');
            push_json_str(&mut out, name);
            out.push(':');
            placement(&mut out, path);
        }
        out.push_str("}\n");
        out
    }

    /// Boundary assumptions, feasibility, totals and stage placement.
    pub fn to_markdown(&self) -> String {
        let s = &self.spec;
        let b = s.overhead;
        let mut out = format!(
            "# Hybrid pipeline partition · {:?}\n\n{PROVENANCE}\n\nSchema {HYBRID_PARTITION_SCHEMA_VERSION} · {}\n\n",
            s.objective,
            cell(&self.stage2_label)
        );
        let limit = |value: Option<f64>| value.map_or_else(|| "none".to_string(), number);
        let _ = writeln!(
            out,
            "Optical rate = {:e} Hz. Host entry = {}, host exit = {}. Latency cap (s) = {}, fidelity floor = {}.\n",
            s.f_sym_hz,
            s.host_entry,
            s.host_exit,
            limit(s.max_latency_s),
            limit(s.min_cumulative_fidelity)
        );
        let _ = writeln!(
            out,
            "E→O = {:e} J / {:e} s. O→E = {:e} J / {:e} s. Si ↔ LiNbO₃ = {:e} J / {:e} s.\n",
            b.e_to_o_energy_j,
            b.e_to_o_latency_s,
            b.o_to_e_energy_j,
            b.o_to_e_latency_s,
            b.chip_crossing_energy_j,
            b.chip_crossing_latency_s
        );
        out.push_str("| Placement | EOE | Chips | Energy (J) | Latency (s) | EDP (J·s) | Fidelity | Savings vs 2LAL | Meets limits |\n");
        out.push_str("|---|---:|---:|---:|---:|---:|---:|---:|---|\n");
        for (name, path) in self.comparisons() {
            if let Some(p) = path {
                let _ = writeln!(
                    out,
                    "| {name} | {} | {} | {:.6e} | {:.6e} | {:.6e} | {:.8} | {:.3}% | {} |",
                    p.eoe_crossings,
                    p.chip_crossings,
                    p.total_energy_j,
                    p.total_latency_s,
                    p.edp_js,
                    p.cumulative_fidelity,
                    p.energy_savings_vs_2lal * 100.0,
                    p.meets_constraints
                );
            } else {
                let _ = writeln!(out, "| {name} | — | — | — | — | — | — | — | unsupported |");
            }
        }
        out.push_str("\n| Stage | Transform | Optimal domain |\n|---|---|---|\n");
        for (stage, domain) in s.stages.iter().zip(&self.optimal_hybrid.assignment) {
            let _ = writeln!(
                out,
                "| {} | {:?} | {domain:?} |",
                cell(&stage.name),
                stage.kind
            );
        }
        out
    }
}
