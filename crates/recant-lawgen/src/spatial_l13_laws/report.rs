#![doc = "Stable, integer-only reports. Labels and input names come from the closed law catalog."]

use super::{COST, verify::Model};
use std::fmt::Write;

pub(super) struct Row {
    pub n: usize,
    pub w: usize,
    pub id: &'static str,
    pub fault: &'static str,
    pub model: Model,
}

/// Results of a completely successful run, including independently checked witnesses.
pub struct Report(pub(super) Vec<Row>);

const SINGLE: &str = "At N=1 simultaneous send and receive are impossible. Exclusion replaces same-channel confluence.";
const INPUTS: &str = concat!(
    "q and p give physical slots b0 through b(N-1), head, tail and length. ",
    "The registers are x and y. Selectors a and b address lanes 0 (q, x) and 1 (p, y). ",
    "Opcodes 0 through 5 mean send, recv, unsend, unrecv, commit and local bitwise complement."
);

impl Report {
    /// Render a catalog with exact integer assignments in sorted input order.
    pub fn json(&self) -> String {
        let mut out = format!(
            r#"{{
  "schema": "recant.lawgen.spatial_l13.v1",
  "cost": "{COST}",
  "boundary": "{SINGLE}",
  "inputs": "{INPUTS}",
  "count": {},
  "laws": [
"#,
            self.0.len()
        );
        for (i, row) in self.0.iter().enumerate() {
            if i != 0 {
                out.push_str(",\n");
            }
            let values = row
                .model
                .iter()
                .map(|(k, v)| format!(r#""{k}":{v}"#))
                .collect::<Vec<_>>()
                .join(",");
            write!(
                out,
                r#"    {{"id":"{}","capacity":{},"width":{},"theorem":"unsat","premises":"sat","#,
                row.id, row.n, row.w
            )
            .unwrap();
            write!(
                out,
                r#""fault":"{}","mutant":"sat","counterexample":{{{values}}}}}"#,
                row.fault
            )
            .unwrap();
        }
        out.push_str("\n  ]\n}\n");
        out
    }

    /// Render the same cases and counterexamples for review.
    pub fn markdown(&self) -> String {
        let mut out = format!(
            "# Edition 2028 spatial algebra (L13)

{COST}

{SINGLE}

{INPUTS}

Z3 checked {} laws. Each mutant witness passed independent replay.

| Law | N | W | Theorem | Premises | Mutant | Fault | Witness |
|---|---:|---:|---|---|---|---|---|
",
            self.0.len()
        );
        for row in &self.0 {
            let values = row
                .model
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                out,
                "| {} | {} | {} | unsat | sat | sat | {} | `{values}` |",
                row.id, row.n, row.w, row.fault
            )
            .unwrap();
        }
        out
    }
}
