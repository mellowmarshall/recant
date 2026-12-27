use super::ClusterProfile;
use super::profile::Frame;
use crate::profile_flame::{folded, markdown_text};
use crate::profile_flame_svg::render_svg;
use crate::profile_format::escape_json_str;
use crate::profile_stack::StackPath;
use std::collections::BTreeMap;
use std::fmt::Write;

const MODEL: &str = "[I] UNCALIBRATED";

impl ClusterProfile {
    /// Lexically sorted, nonzero exclusive costs with sanitized frame separators.
    pub fn to_folded(&self) -> String {
        folded(self.leaves.iter().map(|(path, row)| (path, row.cost)))
    }

    /// Standalone spatial flamegraph. A frame's color uses its island's palette.
    pub fn to_flamegraph_svg(&self) -> String {
        let mut rows = BTreeMap::<StackPath, Frame>::new();
        for (path, leaf) in &self.leaves {
            for depth in 1..=path.len() {
                let row = rows.entry(path[..depth].to_vec()).or_insert(Frame {
                    arch: leaf.arch,
                    count: 0,
                    cost: 0,
                });
                row.count += leaf.count;
                row.cost += leaf.cost;
            }
        }
        let total = self.total_cost();
        render_svg(
            &rows,
            "Spatial PISA-T",
            "islands below operations",
            self.total_steps(),
            total,
            |row| (row.cost, row.arch.model()),
            |out, row, cost| {
                let _ = write!(
                    out,
                    " | events={} | inclusive_cost={cost} | {:.2}% of total cost",
                    row.count,
                    100.0 * cost as f64 / total as f64
                );
            },
        )
    }

    /// Deterministic RFC 8259 JSON. All numbers are nonnegative integers.
    pub fn to_json(&self) -> String {
        let mut out = format!(
            r#"{{"model":"{MODEL}","total_steps":{},"total_cost":{},"islands":["#,
            self.total_steps(),
            self.total_cost()
        );
        for (index, (id, row)) in self.islands.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let _ = write!(out, r#"{{"id":{},"name":"#, id.0);
            escape_json_str(&row.name, &mut out);
            let _ = write!(
                out,
                r#","arch":"{}","clock_period_ps":{},"finish_ps":{},"steps":{},"sends":{},"receives":{},"commits":{},"compute_cost":{},"channel_cost":{}}}"#,
                row.arch.name(),
                row.clock_period_ps,
                row.finish_ps,
                row.steps,
                row.sends,
                row.receives,
                row.commits,
                row.compute_cost,
                row.channel_cost
            );
        }
        out.push_str(r#"],"links":["#);
        for (index, row) in self.links.values().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let ch = &row.channel;
            let _ = write!(out, r#"{{"id":{},"name":"#, ch.id.0);
            escape_json_str(&ch.name, &mut out);
            let _ = write!(
                out,
                r#","link":"{}","src":{},"dst":{},"capacity":{},"word_bits":{},"sends":{},"receives":{},"commits":{},"conversions":{},"transfer_cost":{},"eoe_cost":{}}}"#,
                ch.link.name(),
                ch.src.0,
                ch.dst.0,
                ch.capacity,
                ch.word_bits,
                row.sends,
                row.receives,
                row.commits,
                row.conversions,
                row.transfer_cost,
                row.eoe_cost
            );
        }
        out.push_str(r#"],"leaves":["#);
        for (index, (path, leaf)) in self.leaves.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(r#"{"stack_path":["#);
            for (i, frame) in path.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                escape_json_str(frame, &mut out);
            }
            let _ = write!(out, r#"],"count":{},"cost":{}}}"#, leaf.count, leaf.cost);
        }
        out.push_str("]}");
        out
    }

    /// Markdown summary in stable island and channel ID order.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Spatial PISA-T cluster\n\n{MODEL} relative costs and logical clock times.\n\n{} completed instructions and {} cost units. Each instruction or bridge action takes one local cycle. Times include waits for data and free slots.\n\n",
            self.total_steps(),
            self.total_cost()
        );
        out.push_str("| Island | Target | Period (ps) | Finish (ps) | Steps | Sends | Receives | Commits | Compute cost | Channel cost |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in self.islands.values() {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                markdown_text(&row.name),
                row.arch.name(),
                row.clock_period_ps,
                row.finish_ps,
                row.steps,
                row.sends,
                row.receives,
                row.commits,
                row.compute_cost,
                row.channel_cost
            );
        }
        out.push_str("\n| Channel | Link | Bits | Slots | Sends | Receives | Commits | Conversions | Transfer cost | EOE cost |\n|---|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for row in self.links.values() {
            let ch = &row.channel;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                markdown_text(&ch.name),
                ch.link.name(),
                ch.word_bits,
                ch.capacity,
                row.sends,
                row.receives,
                row.commits,
                row.conversions,
                row.transfer_cost,
                row.eoe_cost
            );
        }
        out
    }
}
