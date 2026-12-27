use super::{BufferMode, Objective, OptimizedSpatialProgram, PROVENANCE, RewriteProof};
use crate::opt_bench_report::cell;
use crate::pebble::compare::push_json_str;
use recant_mir::spatial::ChannelId;
use std::fmt::Write;

/// One checked optimization.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialMirRow {
    /// Canonical case name.
    pub workload: &'static str,
    /// Placement goal.
    pub objective: Objective,
    /// Selected depth policy.
    pub buffer_mode: BufferMode,
    /// Materialized program and scores.
    pub result: OptimizedSpatialProgram,
    /// Policy matrix counts.
    pub proof: RewriteProof,
    /// Channels for which reducing the depth by one deadlocked.
    pub tight: Vec<ChannelId>,
}

/// Ordered suite measurements.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialMirReport {
    /// Workload, then objective, then depth mode.
    pub rows: Vec<SpatialMirRow>,
}

/// The model uses integer fJ and ps. Render at the model resolution.
fn number(v: f64) -> String {
    if !v.is_finite() {
        "null".into()
    } else if v.abs() < 0.0005 {
        "0".into()
    } else {
        format!("{v:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    }
}

impl SpatialMirRow {
    fn json(&self, out: &mut String) {
        let result = &self.result;
        let p = &result.optimized.topology;
        let proof = &self.proof;
        out.push_str("{\"workload\":");
        push_json_str(out, self.workload);
        let _ = write!(
            out,
            ",\"objective\":\"{}\",\"buffer_mode\":\"{}\",\"baseline_cost\":{},\"optimized_cost\":{},\"energy_pj\":{},\"latency_ps\":{},\"n_min_live\":{},\"n_zero_stall\":{},\"forward_policies\":{},\"backward_pairs\":{},\"refused_pairs\":{},\"committed_words\":{},\"regions\":[",
            self.objective.name(),
            self.buffer_mode.name(),
            number(result.baseline_cost),
            number(result.optimized_cost),
            number(result.placement.energy_pj),
            number(result.placement.latency_ps),
            result.buffers.n_min_live,
            result.buffers.n_zero_stall,
            proof.forward_policies,
            proof.backward_pairs,
            proof.refused_pairs,
            proof.committed_words,
        );
        for (i, (r, d)) in p.regions.iter().zip(&result.placement.domains).enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"id\":{},\"name\":", r.id.0);
            push_json_str(out, &r.name);
            let _ = write!(
                out,
                ",\"domain\":\"{}\",\"arch\":\"{}\",\"clock_period_ps\":{}}}",
                d.name(),
                r.arch.name(),
                r.clock_period_ps
            );
        }
        out.push_str("],\"channels\":[");
        for (i, (ch, traffic)) in p.channels.iter().zip(&result.channels).enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"id\":{},\"link\":\"{}\",\"word_bits\":{},\"words\":{},\"bursts\":{:?},\"capacity\":{},\"tight\":{}}}",
                ch.id.0,
                ch.link.name(),
                ch.word_bits,
                traffic.words,
                traffic.bursts,
                ch.capacity,
                self.tight.contains(&ch.id)
            );
        }
        out.push_str("]}");
    }

    fn markdown(&self, out: &mut String) {
        let result = &self.result;
        let depths = result
            .optimized
            .topology
            .channels
            .iter()
            .map(|ch| {
                let mark = if self.tight.contains(&ch.id) {
                    "†"
                } else {
                    ""
                };
                format!("{} {}{mark}", ch.link.name(), ch.capacity)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            cell(self.workload),
            self.objective.name(),
            self.buffer_mode.name(),
            number(result.baseline_cost),
            number(result.optimized_cost),
            result.buffers.n_min_live,
            result.buffers.n_zero_stall,
            depths,
            self.proof.forward_policies,
            self.proof.backward_pairs,
            self.proof.refused_pairs
        );
    }
}

impl SpatialMirReport {
    /// Deterministic RFC 8259 rendering with normalized zero.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema\":\"recant.opt.spatial_mir.v1\",\"provenance\":");
        push_json_str(&mut out, PROVENANCE);
        out.push_str(",\"rows\":[");
        for (i, row) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            row.json(&mut out);
        }
        out.push_str("]}");
        out
    }

    /// Cost in pJ for energy or pJ·ps for EDP.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "{PROVENANCE}\n\nEnergy uses pJ and EDP uses pJ·ps. † marks a FIFO that deadlocked at one word less under all four policies.\n\n"
        );
        out.push_str("| Workload | Objective | Mode | Baseline | Optimized | N_min_live | N_zero_stall | Links and depths | Forward | Restored | Refused |\n");
        out.push_str("|---|---|---|---:|---:|---:|---:|---|---:|---:|---:|\n");
        for row in &self.rows {
            row.markdown(&mut out);
        }
        out
    }
}
