use super::cost::{CostReport, PROVENANCE, SCHEMA};
use crate::report_json::{md_cell, push_f64, push_str};
use std::fmt::Write;

fn number(value: f64) -> String {
    let mut s = String::new();
    push_f64(&mut s, value);
    s
}

fn label(name: &str) -> String {
    let mut escaped = String::new();
    for c in md_cell(name).chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '[' | ']' | '_' | '*' | '~' => {
                escaped.push('\\');
                escaped.push(c);
            }
            c if c.is_control() => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    escaped
}

impl CostReport {
    /// Deterministic RFC 8259 JSON. Nonfinite values render as null.
    pub fn to_json(&self) -> String {
        let mut out = String::from(r#"{"schema":"#);
        push_str(&mut out, SCHEMA);
        out.push_str(r#","provenance":"#);
        push_str(&mut out, PROVENANCE);
        out.push_str(r#","links":["#);
        for (i, row) in self.links.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, r#"{{"id":{},"name":"#, row.id.0);
            push_str(&mut out, &row.name);
            let _ = write!(
                out,
                concat!(
                    r#","link":"{}","word_bits":{},"words":{},"conversions_per_word":{},"pj_per_word":{},"#,
                    r#""flight_ps":{},"serialization_ps":{},"latency_ps":{},"bandwidth_gbps":{},"#,
                    r#""total_pj":{},"total_latency_ps":{}}}"#
                ),
                row.link.name(),
                row.word_bits,
                row.words,
                row.conversions_per_word,
                number(row.pj_per_word),
                row.flight_ps,
                row.serialization_ps,
                row.latency_ps,
                number(row.bandwidth_gbps),
                number(row.total_pj),
                row.total_latency_ps
            );
        }
        let _ = write!(
            out,
            r#"],"total_words":{},"total_conversions":{},"total_pj":{},"total_latency_ps":{}}}"#,
            self.total_words,
            self.total_conversions,
            number(self.total_pj),
            self.total_latency_ps
        );
        out
    }

    /// Escaped Markdown with the same units and totals as the JSON report.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("# Spatial interconnect cost\n\n{PROVENANCE}\n\n");
        out.push_str("| ID | Channel | Link | Bits | Words | Conversions/word | pJ/word | Flight ps | Serial ps | ps/word | Gbit/s | Total pJ | Total ps |\n");
        out.push_str("|---:|:---|:---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.links {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                row.id.0,
                label(&row.name),
                row.link.name(),
                row.word_bits,
                row.words,
                row.conversions_per_word,
                number(row.pj_per_word),
                row.flight_ps,
                row.serialization_ps,
                row.latency_ps,
                number(row.bandwidth_gbps),
                number(row.total_pj),
                row.total_latency_ps
            );
        }
        let _ = writeln!(
            out,
            "\nTotal of {} words, {} conversions, {} pJ and {} ps cumulative latency.",
            self.total_words,
            self.total_conversions,
            number(self.total_pj),
            self.total_latency_ps
        );
        out
    }
}
