use crate::ed2027_cert::Outcome;
use crate::model::Val;
use std::fmt::Write;

/// Solver results in verification order, without elapsed times or cache state.
#[derive(Clone, Debug, PartialEq)]
pub struct Ed2027CertReport {
    /// Source label supplied by the caller.
    pub name: String,
    /// One verdict per requested claim, including refusals.
    pub checks: Vec<(String, Outcome)>,
}

fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn cell(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "&#124;")
        .replace('`', "&#96;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
}

fn fields(o: &Outcome) -> (&'static str, &str) {
    match o {
        Outcome::Proved => ("proved", ""),
        Outcome::Refuted(_) => ("refuted", ""),
        Outcome::Unknown(s) => ("unknown", s),
        Outcome::Unsupported(s) => ("unsupported", s),
        Outcome::Vacuous => ("vacuous", ""),
    }
}

fn values(o: &Outcome) -> Vec<(&str, String)> {
    let Outcome::Refuted(cex) = o else {
        return Vec::new();
    };
    cex.iter()
        .map(|(k, v)| {
            (
                k.as_str(),
                match v {
                    Val::Bool(b) => b.to_string(),
                    Val::Bv(n) => n.to_string(),
                },
            )
        })
        .collect()
}

impl Ed2027CertReport {
    /// Deterministic RFC 8259 JSON. Bit vectors are decimal strings so
    /// readers with a 53-bit integer limit also preserve every bit.
    pub fn to_json(&self) -> String {
        let mut out = format!("{{\"name\":{},\"checks\":[", json(&self.name));
        for (i, (label, outcome)) in self.checks.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let (status, detail) = fields(outcome);
            let _ = write!(
                out,
                "{{\"claim\":{},\"outcome\":\"{status}\",\"detail\":{},\"counterexample\":[",
                json(label),
                json(detail)
            );
            for (j, (k, v)) in values(outcome).iter().enumerate() {
                if j != 0 {
                    out.push(',');
                }
                let _ = write!(out, "{{\"input\":{},\"value\":{}}}", json(k), json(v));
            }
            out.push_str("]}");
        }
        out.push_str("]}");
        out
    }

    /// A Markdown table with one row per check.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "## {}\n\n| Claim | Outcome | Details |\n|---|---|---|\n",
            cell(&self.name)
        );
        for (label, outcome) in &self.checks {
            let (status, reason) = fields(outcome);
            let mut detail = reason.to_owned();
            for (k, v) in values(outcome) {
                if !detail.is_empty() {
                    detail.push_str(", ");
                }
                let _ = write!(detail, "{k}={v}");
            }
            let _ = writeln!(out, "| {} | {status} | {} |", cell(label), cell(&detail));
        }
        out
    }
}
