use super::buffer::{Actor, BufferSizing, Channel};
use super::{Objective, Partition};
use crate::opt_bench_report::cell;
use crate::pebble::compare::push_json_str;
use std::fmt::Write;

const PROVENANCE: &str = "[I] UNCALIBRATED analytical stage, link and clock estimates. FIFO depths cover one balanced batch with immediate transfers on all logical edges.";

/// One canonical case at its selected domain periods.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialRow {
    /// Workload identifier.
    pub workload: String,
    /// Placement criterion.
    pub objective: Objective,
    /// Optimal placement and physical cut ledger.
    pub partition: Partition,
    /// Logical FIFO capacities in words.
    pub buffers: BufferSizing,
    /// Operation labels in stage order.
    pub names: Vec<String>,
    /// Reproducible clock and burst assumptions in stage order.
    pub actors: Vec<Actor>,
    /// Stage endpoints in edge order.
    pub channels: Vec<Channel>,
}

/// Deterministic workload comparisons.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialReport {
    /// Workload order, then energy before EDP.
    pub rows: Vec<SpatialRow>,
}

fn number(x: f64) -> String {
    if !x.is_finite() {
        "null".into()
    } else if x == 0.0 {
        "0".into()
    } else {
        x.to_string()
    }
}

impl SpatialRow {
    fn json(&self, out: &mut String) {
        let p = &self.partition;
        out.push_str("{\"workload\":");
        push_json_str(out, &self.workload);
        out.push_str(",\"objective\":");
        push_json_str(out, self.objective.name());
        let _ = write!(
            out,
            ",\"energy_pj\":{},\"latency_ps\":{},\"edp_pj_ps\":{},\"eoe_count\":{},\"n_min_live\":{},\"n_zero_stall\":{},\"stages\":[",
            number(p.energy_pj),
            number(p.latency_ps),
            number(p.energy_pj * p.latency_ps),
            p.eoe_count(),
            self.buffers.n_min_live,
            self.buffers.n_zero_stall
        );
        for (i, ((name, domain), a)) in self
            .names
            .iter()
            .zip(&p.domains)
            .zip(&self.actors)
            .enumerate()
        {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"id\":{},\"name\":", a.id);
            push_json_str(out, name);
            out.push_str(",\"domain\":");
            push_json_str(out, domain.name());
            let _ = write!(
                out,
                ",\"period\":{},\"produce\":{},\"consume\":{},\"firings\":{}}}",
                a.period, a.produce, a.consume, a.firings
            );
        }
        out.push_str("],\"channels\":[");
        for (i, (channel, peak)) in self.channels.iter().zip(&self.buffers.peaks).enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                "{{\"src_stage\":{},\"dst_stage\":{},\"initial_words\":{},\"peak\":{},\"link\":",
                channel.src_stage, channel.dst_stage, channel.initial_words, peak
            );
            if let Some(c) = p.cuts.iter().find(|c| c.edge == i) {
                push_json_str(out, c.link.name());
                let _ = write!(
                    out,
                    ",\"link_pj\":{},\"eoe\":{},\"eoe_pj\":{}",
                    number(c.link_pj),
                    c.eoe,
                    number(c.eoe_pj)
                );
            } else {
                out.push_str("null");
            }
            out.push('}');
        }
        out.push_str("]}");
    }

    fn markdown(&self, out: &mut String) {
        let p = &self.partition;
        let stages: Vec<_> = self
            .names
            .iter()
            .zip(&p.domains)
            .zip(&self.actors)
            .map(|((name, d), a)| format!("{} {} ({})", a.id, cell(name), d.name()))
            .collect();
        let mut links = Vec::new();
        for cut in &p.cuts {
            if let Some(c) = self.channels.get(cut.edge) {
                links.push(format!(
                    "{}→{} {}",
                    c.src_stage,
                    c.dst_stage,
                    cut.link.name()
                ));
            }
        }
        if links.is_empty() {
            links.push("—".into());
        }
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            cell(&self.workload),
            self.objective.name(),
            stages.join(", "),
            links.join(", "),
            number(p.energy_pj),
            number(p.latency_ps),
            number(p.energy_pj * p.latency_ps),
            p.eoe_count(),
            self.buffers.n_min_live,
            self.buffers.n_zero_stall
        );
    }
}

impl SpatialReport {
    /// RFC 8259 JSON. Normalize signed zero and render any non-finite
    /// values introduced after optimization as null.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema\":\"recant.opt.spatial.v1\",\"provenance\":");
        push_json_str(&mut out, PROVENANCE);
        out.push_str(",\"rows\":[");
        for (i, row) in self.rows.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            row.json(&mut out);
        }
        out.push_str("]}");
        out
    }

    /// One escaped table row per workload and objective.
    pub fn to_markdown(&self) -> String {
        let mut out = format!("{PROVENANCE}\n\n");
        out.push_str("| Workload | Objective | Stages and domains | Links | Energy (pJ) | Delay (ps) | EDP (pJ·ps) | EOE | N_min_live | N_zero_stall |\n");
        out.push_str("|---|---|---|---|---:|---:|---:|---:|---:|---:|\n");
        for row in &self.rows {
            row.markdown(&mut out);
        }
        out
    }
}
