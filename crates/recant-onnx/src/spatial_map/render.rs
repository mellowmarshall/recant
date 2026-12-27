#![doc = "Deterministic surface skeleton and comparison reports."]

use super::roofline::{Projection, Roofline};
use super::{PROVENANCE, SpatialAiPlan};
use crate::tcn_report::{escape_md_cell, push_json_str};
use recant_mir::spatial::{ChannelId, ChannelOp};
use std::fmt::Write;

const ASSUMPTIONS: &str = "One MIR cost unit = 1 fJ. Electrical steps take 100 ps, optical MACs 50 ps. Parked rail pressure is 1/8 of awake. Each optical conversion costs 100 fJ/bit. EOE counts mixed-domain words. Same-domain detours pay two adapters. Each FIFO carries one burst. Throughput assumes serial compute and bursts, one flight per burst and issue limited by serialization and both clocks.";

impl SpatialAiPlan {
    /// The Edition 2028 port skeleton leaves the arithmetic kernels implicit.
    /// Consecutive port operations are shown as a single counted loop.
    pub fn source(&self) -> String {
        let mut out = String::from("edition \"2028\"\n\n");
        let topology = &self.program.topology;
        for (i, body) in self.program.regions.iter().enumerate() {
            let region = &topology.regions[i];
            let arch = self.stages[i]
                .placement(self.mapping)
                .expect("checked placement");
            let _ = writeln!(out, "region {} at {} {{", region.name, arch.name());
            let port = |id: ChannelId| &topology.channels[id.0 as usize];
            let mut ops = body.ops.as_slice();
            while let Some(op) = ops.first() {
                let (ch, action) = match *op {
                    ChannelOp::Send { channel, reg } => {
                        let ch = port(channel);
                        (ch, format!("send {} <- port[{reg} + i]", ch.name))
                    }
                    ChannelOp::Recv { channel, reg } => {
                        let ch = port(channel);
                        (ch, format!("recv {} -> port[{reg} + i]", ch.name))
                    }
                    ChannelOp::Commit { channel } => {
                        let ch = port(channel);
                        (ch, format!("commit {}", ch.name))
                    }
                    _ => unreachable!("checked channel trace"),
                };
                let _ = writeln!(out, "  for i in 0..{} {{ {action}; }}", ch.capacity);
                ops = &ops[ch.capacity..];
            }
            out.push_str("}\n\n");
        }
        for ch in &topology.channels {
            let src = &topology.regions[ch.src.0 as usize].name;
            let dst = &topology.regions[ch.dst.0 as usize].name;
            let _ = writeln!(
                out,
                "channel {}: Stream<u{}, {}> from {src} to {dst} via {}",
                ch.name,
                ch.word_bits,
                ch.capacity,
                ch.link.name()
            );
        }
        out
    }
}

fn number(value: f64) -> String {
    if !value.is_finite() {
        "null".into()
    } else if value == 0.0 {
        "0".into()
    } else {
        value.to_string()
    }
}

fn row_json(out: &mut String, row: &Projection) {
    let _ = write!(
        out,
        r#"{{"link":"{}","bits":{},"boundaries":{},"eoe_count":{},"adapter_count":{},"link_ps":{}"#,
        row.link.name(),
        row.bits,
        row.boundaries,
        row.eoe_count,
        row.adapter_count,
        row.link_ps
    );
    for (key, value) in [
        ("transfer_pj", row.transfer_pj),
        ("eoe_pj", row.eoe_pj),
        ("adapter_pj", row.adapter_pj),
        ("link_pj", row.link_pj),
        ("total_pj", row.total_pj),
        ("link_fraction", row.link_fraction),
        ("throughput_per_s", row.throughput_per_s),
    ] {
        let _ = write!(out, r#","{key}":{}"#, number(value));
    }
    out.push('}');
}

/// RFC 8259 JSON. Preserve round-trip precision, canonicalize zero, map
/// nonfinite values in caller-edited reports to null.
pub fn comparison_json(reports: &[Roofline]) -> String {
    let mut out =
        String::from(r#"{"schema":"recant.onnx.spatial_ai.v1","edition":"2028","provenance":"#);
    push_json_str(&mut out, PROVENANCE);
    out.push_str(r#","assumptions":"#);
    push_json_str(&mut out, ASSUMPTIONS);
    out.push_str(r#","cases":["#);
    for (i, r) in reports.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str(r#"{"name":"#);
        push_json_str(&mut out, &r.name);
        out.push_str(r#","policy":"#);
        push_json_str(&mut out, r.policy);
        let _ = write!(
            out,
            r#","linear":"{}","electrical":"{}","parameter_count":{},"parked_weight_words":{},"park_duty_cycle_frac":{}"#,
            r.mapping.linear.name(),
            r.mapping.electrical.name(),
            r.parameter_count,
            r.parked_weight_words,
            number(r.park_duty_cycle_frac)
        );
        let _ = write!(
            out,
            r#","forward_steps":{},"linear_updates":{},"compute_ps":{},"compute_pj":{},"retention_pj":{},"optimal_link":"{}","links":["#,
            r.forward_steps,
            r.linear_updates,
            r.compute_ps,
            number(r.compute_pj),
            number(r.retention_pj),
            r.optimal_link().name()
        );
        for (j, row) in r.links.iter().enumerate() {
            if j != 0 {
                out.push(',');
            }
            row_json(&mut out, row);
        }
        out.push_str("]}");
    }
    out.push_str("]}\n");
    out
}

fn cell(s: &str) -> String {
    let mut out = String::new();
    for ch in escape_md_cell(s).chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '[' | ']' | '*' | '_' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Compare workloads and link projections with case numbers as stable keys.
pub fn comparison_markdown(reports: &[Roofline]) -> String {
    let mut out = format!("# Edition 2028 spatial inference\n\n{PROVENANCE}\n\n{ASSUMPTIONS}\n\n");
    out.push_str("| Case | Model | Policy | Linear | Electrical | Parameters | Bank words | Duty | Compute pJ | Retention pJ | Minimum pJ link |\n|---:|---|---|---|---|---:|---:|---:|---:|---:|---|\n");
    for (i, r) in reports.iter().enumerate() {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            i + 1,
            cell(&r.name),
            cell(r.policy),
            r.mapping.linear.name(),
            r.mapping.electrical.name(),
            r.parameter_count,
            r.parked_weight_words,
            number(r.park_duty_cycle_frac),
            number(r.compute_pj),
            number(r.retention_pj),
            r.optimal_link().name()
        );
    }
    out.push_str("\n| Case | Link | Bits | Crossings | EOE | Adapters | Transfer pJ | EOE pJ | Adapter pJ | Link pJ | Total pJ | Link fraction | Inferences/s |\n|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    for (i, r) in reports.iter().enumerate() {
        for row in &r.links {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                i + 1,
                row.link.name(),
                row.bits,
                row.boundaries,
                row.eoe_count,
                row.adapter_count,
                number(row.transfer_pj),
                number(row.eoe_pj),
                number(row.adapter_pj),
                number(row.link_pj),
                number(row.total_pj),
                number(row.link_fraction),
                number(row.throughput_per_s)
            );
        }
    }
    out
}
