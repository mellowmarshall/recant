//! Machine-readable and human-readable evidence from checked executions.

use super::{Graph, Plan, Program, Verification};
use crate::tcn_report::{escape_md_cell, push_i32_array, push_json_f64, push_json_str};
use recant_mir::spatial::LinkKind;
use std::fmt::Write;

/// A report row can only be constructed by running the program.
#[derive(Debug, Eq, PartialEq)]
pub struct Case {
    name: String,
    graph: Graph,
    plan: Plan,
    runs: Vec<(Vec<i32>, Verification)>,
}

impl Case {
    /// Verify nonempty input coverage, including the calibration run first.
    pub fn run(name: &str, program: &Program<'_>, inputs: &[&[i32]]) -> Result<Self, String> {
        let mut runs = vec![];
        for &x in inputs {
            runs.push((x.to_vec(), program.verify(x)?));
        }
        let (_, first) = runs.first().ok_or("missing verification inputs")?;
        if runs.iter().any(|(_, run)| run.transfers != first.transfers) {
            return Err("data-dependent spatial transfer counts".into());
        }
        let graph = program.net.graph();
        if graph
            .stages
            .iter()
            .map(|s| s.ops)
            .ne(first.stage_ops.iter().copied())
        {
            return Err("first sample does not reproduce the calibrated load".into());
        }
        Ok(Self {
            name: name.to_string(),
            graph: graph.clone(),
            plan: program.plan().clone(),
            runs,
        })
    }

    fn flags(&self) -> (bool, bool) {
        let forward = self.runs.iter().all(|(_, r)| r.forward_steps > 0);
        let backward = self.runs.iter().all(|(_, r)| r.backward_steps > 0);
        (forward, backward)
    }

    fn links(&self, out: &mut String) {
        out.push_str(r#","links":["#);
        for (i, (index, link)) in self.plan.links.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let e = &self.graph.edges[*index];
            out.push_str(r#"{"tensor":"#);
            push_json_str(out, &e.name);
            let _ = write!(
                out,
                r#","src":{},"dst":{},"words":{},"word_bits":{},"medium":"{}","capacity":{},"traversals_in_words":{}}}"#,
                link.src,
                link.dst,
                e.words,
                e.word_bits,
                link.medium.name(),
                link.capacity,
                self.runs[0].1.transfers[i]
            );
        }
        out.push(']');
    }

    fn render(&self, out: &mut String) {
        let p = &self.plan;
        let (forward, backward) = self.flags();
        out.push_str(r#"{"model":"#);
        push_json_str(out, &self.name);
        let _ = write!(out, r#","k":{},"balance":"#, p.islands.len());
        push_json_f64(out, p.balance());
        let _ = write!(
            out,
            r#","max_ops":{},"cut_bits":{},"forward_parity":{forward},"backward_parity":{backward},"islands":["#,
            p.max_ops, p.cut_bits
        );
        for (i, island) in p.islands.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"ops":{},"state_words":{},"stages":["#,
                island.ops, island.state_words
            );
            for (j, &s) in island.stages.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let stage = &self.graph.stages[s];
                out.push_str(r#"{"name":"#);
                push_json_str(out, &stage.name);
                let _ = write!(
                    out,
                    r#","ops":{},"state_words":{}}}"#,
                    stage.ops, stage.state_words
                );
            }
            out.push_str("]}");
        }
        out.push(']');
        self.links(out);
        out.push_str(r#","runs":["#);
        for (i, (x, r)) in self.runs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(r#"{"input":"#);
            push_i32_array(out, x);
            out.push_str(r#","output":"#);
            push_i32_array(out, &r.output);
            let _ = write!(
                out,
                r#","forward_steps":{},"backward_steps":{}}}"#,
                r.forward_steps, r.backward_steps
            );
        }
        out.push_str("]}");
    }
}

/// RFC 8259 JSON ordered by input case, island, stage and tensor.
pub fn json(cases: &[Case]) -> String {
    let mut out =
        String::from(r#"{"schema":"recant.onnx.spatial_partition.v1","edition":"2028","cases":["#);
    for (i, c) in cases.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        c.render(&mut out);
    }
    out.push_str("]}\n");
    out
}

fn cell(name: &str) -> String {
    escape_md_cell(name)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// GFM summary and channel inventory in the same order as the JSON.
pub fn markdown(cases: &[Case]) -> String {
    let mut out = String::from("# Edition 2028 ONNX partitioning\n\n");
    out.push_str("Ops count executed kernel instructions and block ends for the first input, including uncomputation. Balance is mean load divided by peak load. Cut bits count each logical tensor once. Physical FIFO depths are in 32-bit words.\n\n");
    out.push_str("| Model | K | Island ops | Peak ops | Balance | Cut bits | Wire | Hybrid bond | SerDes | WDM | Forward | Backward |\n|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---|---|\n");
    for c in cases {
        let p = &c.plan;
        let ops = p
            .islands
            .iter()
            .map(|i| i.ops.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let [wire, bond, serial, wdm] =
            LinkKind::ALL.map(|m| p.links.iter().filter(|(_, l)| l.medium == m).count());
        let (forward, backward) = c.flags();
        let _ = writeln!(
            out,
            "| {} | {} | {ops} | {} | {:.6} | {} | {wire} | {bond} | {serial} | {wdm} | {forward} | {backward} |",
            cell(&c.name),
            p.islands.len(),
            p.max_ops,
            p.balance(),
            p.cut_bits
        );
    }
    out.push_str("\n## Channels\n\n| Model | K | Tensor | From | To | Words | Bits per word | Medium | Depth |\n|---|---:|---|---:|---:|---:|---:|---|---:|\n");
    for c in cases {
        for (index, l) in &c.plan.links {
            let edge = &c.graph.edges[*index];
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                cell(&c.name),
                c.plan.islands.len(),
                cell(&edge.name),
                l.src,
                l.dst,
                edge.words,
                edge.word_bits,
                l.medium.name(),
                l.capacity
            );
        }
    }
    out
}
