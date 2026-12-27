//! Stable integer-only catalogs. Only checked rows can enter the report.

use super::Model;
use std::fmt::Write;

pub(super) struct Row {
    pub n: usize,
    pub w: usize,
    pub id: &'static str,
    pub fault: &'static str,
    pub boundary: String,
    pub model: Model,
}

/// Results including all replayed witnesses and symbolic equation counts.
pub struct Report {
    pub(super) z3: String,
    pub(super) rows: Vec<Row>,
    pub(super) bend: Vec<(usize, usize, usize)>,
}

const SCOPE: &str = "The FIFO projection retains logical words. Reconstruction also needs head and horizon. Channel output consumes the head and retains its word in a receipt. Sealing the horizon alone preserves the FIFO.";
const INPUTS: &str = "h, t, k are u32 head, tail and count. committed is the schedule horizon bit. b0 through b(N-1) are physical words. The project law starts with logical words a0 through a(N-1). x is the transfer input and dst is the clean receive register.";

fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\u{1f}' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn cell(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' | '|' | '*' | '_' | '[' | ']' | '\x60' | '<' | '>' | '&' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

impl Report {
    /// Render all bounds, solver outcomes, model assignments and Bend counts.
    pub fn json(&self) -> String {
        let mut out = format!(
            r#"{{
  "schema": "recant.lawgen.spatial_l13_lower.v1",
  "logic": "QF_BV",
  "z3": {},
  "scope": {},
  "inputs": {},
  "count": {},
  "bend": [
"#,
            json(&self.z3),
            json(SCOPE),
            json(INPUTS),
            self.rows.len()
        );
        for (i, (n, w, count)) in self.bend.iter().enumerate() {
            if i != 0 {
                out.push_str(",\n");
            }
            write!(
                out,
                r#"    {{"capacity":{n},"width":{w},"rust_checked":{count}}}"#
            )
            .unwrap();
        }
        out.push_str("\n  ],\n  \"laws\": [\n");
        for (i, row) in self.rows.iter().enumerate() {
            if i != 0 {
                out.push_str(",\n");
            }
            let values = row
                .model
                .iter()
                .map(|(name, value)| format!("{}:{value}", json(name)))
                .collect::<Vec<_>>()
                .join(",");
            write!(out,r#"    {{"id":{},"capacity":{},"width":{},"theorem":"unsat","premises":"sat","boundary":"sat","boundary_predicate":{},"fault":{},"mutant":"sat","replayed":true,"counterexample":{{{values}}}}}"#,
                json(row.id),row.n,row.w,json(&row.boundary),json(row.fault)).unwrap();
        }
        out.push_str("\n  ]\n}\n");
        out
    }

    /// Render the same bound and witness order for human review.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# Edition 2028 L13-Lower\n\n{SCOPE}\n\n{INPUTS}\n\nZ3 {} checked {} QF_BV laws. Rust reproduced every mutant failure.\n\n| N | W | Bend equations reduced in Rust |\n|---:|---:|---:|\n",
            cell(&self.z3),
            self.rows.len()
        );
        for (n, w, count) in &self.bend {
            writeln!(out, "| {n} | {w} | {count} |").unwrap();
        }
        out.push_str("\n| Law | N | W | Theorem | Premises | Boundary | Mutant | Boundary predicate | Fault | Witness |\n|---|---:|---:|---|---|---|---|---|---|---|\n");
        for row in &self.rows {
            let values = row
                .model
                .iter()
                .map(|(name, value)| format!("{}={value}", cell(name)))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                out,
                "| {} | {} | {} | unsat | sat | sat | sat | {} | {} | {values} |",
                cell(row.id),
                row.n,
                row.w,
                cell(&row.boundary),
                cell(row.fault)
            )
            .unwrap();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_strings_and_table_cells() {
        assert_eq!(json("π\"\n\\\u{0}\t"), r#""π\"\u000a\\\u0000\u0009""#);
        assert_eq!(cell("a|b\n\\<x>_&"), "a\\|b \\\\\\<x\\>\\_\\&");
    }
}
