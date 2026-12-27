use super::{BufferMode, Error, Objective};
use crate::opt_bench_report::cell;
use crate::pebble::compare::push_json_str;
use crate::spatial_mir_opt::{RewriteProof, fixed_placement};
use recant_mir::spatial::{LinkKind, SpatialProgram, cost};
use std::fmt::Write;

/// Shared disclosure for both renderings.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical compute and MIR link costs. Energy includes local work. Delay is the batch critical path. EOE counts WDM endpoint conversions. Total conversions also include SerDes transceivers.";

/// Measurements of the declared topology and traces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Local and transport instructions.
    pub instructions: usize,
    /// Physical FIFO count.
    pub channels: usize,
    /// Total provisioned FIFO slots.
    pub slots: u128,
    /// Words launched, including zero words.
    pub words: usize,
    /// Electrical to optical and optical to electrical events.
    pub eoe: u128,
    /// All physical endpoint conversions.
    pub conversions: u128,
    /// [I] UNCALIBRATED total energy in pJ.
    pub energy_pj: f64,
    /// [I] UNCALIBRATED delay in ps.
    pub latency_ps: f64,
    /// [I] UNCALIBRATED energy-delay product in pJ·ps.
    pub edp: f64,
}

impl Metrics {
    /// Price the actual batch with the placement solver's fixed-domain model.
    pub fn measure(p: &SpatialProgram) -> Result<Self, Error> {
        let report = cost::report(p)?;
        let placement = fixed_placement(p)?;
        Ok(Self {
            instructions: p.regions.iter().map(|r| r.ops.len()).sum(),
            channels: report.links.len(),
            slots: p.topology.channels.iter().map(|c| c.capacity as u128).sum(),
            words: report.total_words,
            eoe: report
                .links
                .iter()
                .filter(|l| l.link == LinkKind::OpticalWdm)
                .map(|l| l.words as u128 * u128::from(l.conversions_per_word))
                .sum(),
            conversions: report.total_conversions,
            energy_pj: placement.energy_pj,
            latency_ps: placement.latency_ps,
            edp: placement.energy_pj * placement.latency_ps,
        })
    }

    fn json(self, out: &mut String) {
        let _ = write!(
            out,
            "{{\"instructions\":{},\"channels\":{},\"slots\":{},\"words\":{},\"eoe\":{},\"conversions\":{},\"energy_pj\":{},\"latency_ps\":{},\"edp_pj_ps\":{}}}",
            self.instructions,
            self.channels,
            self.slots,
            self.words,
            self.eoe,
            self.conversions,
            number(self.energy_pj),
            number(self.latency_ps),
            number(self.edp)
        );
    }
}

fn number(n: f64) -> String {
    if n.is_finite() {
        format!("{n:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    } else {
        "null".into()
    }
}

/// One checked comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Workload label.
    pub workload: &'static str,
    /// Cost objective.
    pub objective: Objective,
    /// FIFO sizing policy.
    pub buffer_mode: BufferMode,
    /// Original topology and traces.
    pub before: Metrics,
    /// Rewritten and placed batch.
    pub after: Metrics,
    /// Initial peephole instruction savings.
    pub simplified: usize,
    /// Contracted relays.
    pub relays: usize,
    /// Channels rewritten to u32 frames.
    pub framed: usize,
    /// Execution matrix counts.
    pub proof: RewriteProof,
}

/// Deterministically ordered suite results.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// One row per workload, objective and buffer mode.
    pub rows: Vec<Row>,
}

impl Report {
    /// Render RFC 8259 JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"schema\":\"recant.opt.spatial_rewrite.v1\",\"provenance\":");
        push_json_str(&mut out, PROVENANCE);
        out.push_str(",\"rows\":[");
        for (i, r) in self.rows.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"workload\":");
            push_json_str(&mut out, r.workload);
            let proof = &r.proof;
            let _ = write!(
                out,
                ",\"objective\":\"{}\",\"buffer_mode\":\"{}\",\"simplified\":{},\"relays\":{},\"framed\":{},\"forward_policies\":{},\"backward_pairs\":{},\"refused_pairs\":{},\"committed_words\":{},\"before\":",
                r.objective.name(),
                r.buffer_mode.name(),
                r.simplified,
                r.relays,
                r.framed,
                proof.forward_policies,
                proof.backward_pairs,
                proof.refused_pairs,
                proof.committed_words
            );
            r.before.json(&mut out);
            out.push_str(",\"after\":");
            r.after.json(&mut out);
            out.push('}');
        }
        out.push_str("]}");
        out
    }

    /// Render before and after values in each table cell.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Edition 2028 spatial rewrites\n\n{PROVENANCE}\n\nEach pair shows the original batch → optimized batch.\n\n"
        );
        out.push_str("| Workload | Objective | Mode | Instructions | Channels | Slots | Words | EOE | Conversions | Energy (pJ) | Delay (ps) | EDP (pJ·ps) | Simplified | Relays | Framed links | Forward | Restored | Refused | Committed |\n");
        out.push_str("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        for r in &self.rows {
            let (a, b, proof) = (r.before, r.after, &r.proof);
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} → {} | {} | {} | {} | {} | {} | {} | {} |",
                cell(r.workload),
                r.objective.name(),
                r.buffer_mode.name(),
                a.instructions,
                b.instructions,
                a.channels,
                b.channels,
                a.slots,
                b.slots,
                a.words,
                b.words,
                a.eoe,
                b.eoe,
                a.conversions,
                b.conversions,
                number(a.energy_pj),
                number(b.energy_pj),
                number(a.latency_ps),
                number(b.latency_ps),
                number(a.edp),
                number(b.edp),
                r.simplified,
                r.relays,
                r.framed,
                proof.forward_policies,
                proof.backward_pairs,
                proof.refused_pairs,
                proof.committed_words
            );
        }
        out
    }
}
