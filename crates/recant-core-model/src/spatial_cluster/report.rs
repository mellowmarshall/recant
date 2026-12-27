use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_energy::system_envelope::{
    json_number as num, json_string as quote, markdown_cell as cell,
};

use super::{
    ClusterEnergy, Execution, PROVENANCE, PhaseComparison, SpatialCoreTopology, SpatialError,
    verify_schedule_invariance,
};
use crate::workload_suite::energy_json;

/// A verified cluster with a representative timing and energy report.
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterReport {
    /// Successful forward × backward schedule pairs.
    pub pairs: usize,
    /// Forward and backward elapsed clocks.
    pub cycles: [u64; 2],
    /// Total instructions checked in each direction.
    pub retired: [u64; 2],
    /// Selected leg's load envelopes.
    pub phases: PhaseComparison,
    /// Selected leg's energy ledgers.
    pub energy: ClusterEnergy,
    backward: bool,
    islands: Vec<IslandRow>,
    bridges: Vec<super::BridgeSpec>,
}

#[derive(Clone, Debug, PartialEq)]
struct IslandRow {
    id: u32,
    name: String,
    domain: &'static str,
    dual: bool,
    phase: u8,
    waits: u64,
    transfers: u64,
    retired: u64,
    bundles: u64,
    resolves: u64,
    mem: u64,
}

impl ClusterReport {
    /// Verify both directions and report the forward traversal.
    pub fn run(topology: &SpatialCoreTopology, limit: u64) -> Result<Self, SpatialError> {
        Self::for_leg(topology, limit, false)
    }

    /// Verify all pairs before selecting the leg to price.
    pub fn for_leg(
        topology: &SpatialCoreTopology,
        limit: u64,
        backward: bool,
    ) -> Result<Self, SpatialError> {
        let checked = verify_schedule_invariance(topology, limit)?;
        let both = [&checked.forward, &checked.backward];
        let run = both[usize::from(backward)];
        let islands = topology
            .islands
            .iter()
            .zip(run.islands())
            .map(|(i, run)| {
                let e = run.events();
                IslandRow {
                    id: i.id,
                    name: i.name.clone(),
                    domain: i.arch_domain.name(),
                    dual: i.dual_issue,
                    phase: i.phase_offset_ticks,
                    waits: run.waits(),
                    transfers: run.transfers(),
                    retired: e.retired,
                    bundles: e.bundles,
                    resolves: e.resolves,
                    mem: e.mem_accesses,
                }
            })
            .collect();
        Ok(Self {
            pairs: checked.pairs,
            cycles: both.map(Execution::cycles),
            retired: both.map(|x| x.islands().iter().map(|i| i.events().retired).sum()),
            phases: run.phases()?,
            energy: run.energy()?,
            backward,
            islands,
            bridges: topology
                .bridges
                .iter()
                .cloned()
                .map(|mut b| {
                    if backward {
                        std::mem::swap(&mut b.src, &mut b.dst);
                    }
                    b
                })
                .collect(),
        })
    }

    fn leg(&self) -> &'static str {
        if self.backward { "backward" } else { "forward" }
    }

    fn issue(&self) -> &'static str {
        match (
            self.islands.iter().any(|i| i.dual),
            self.islands.iter().any(|i| !i.dual),
        ) {
            (true, true) => "mixed",
            (true, false) => "dual",
            _ => "single",
        }
    }

    fn json(&self) -> String {
        let mut out = format!(
            concat!(
                r#"{{"island_count":{},"issue":"{}","leg":"{}","policy_pairs":{},"#,
                r#""violations":0,"cycles_forward":{},"cycles_backward":{},"#,
                r#""retired_forward":{},"retired_backward":{},"islands":["#
            ),
            self.islands.len(),
            self.issue(),
            self.leg(),
            self.pairs,
            self.cycles[0],
            self.cycles[1],
            self.retired[0],
            self.retired[1]
        );
        for (n, (i, p)) in self.islands.iter().zip(&self.energy.islands).enumerate() {
            if n != 0 {
                out.push(',');
            }
            write!(out, concat!(
                r#"{{"id":{},"name":{},"arch_domain":"{}","dual_issue":{},"phase_offset_ticks":{},"#,
                r#""wait_cycles":{},"bridge_cycles":{},"retired":{},"bundles":{},"branches":{},"#,
                r#""mem_accesses":{},"energy":{}}}"#
            ), i.id, quote(&i.name), i.domain, i.dual, i.phase, i.waits, i.transfers,
                i.retired, i.bundles, i.resolves, i.mem, energy_json(p)).unwrap();
        }
        write!(
            out,
            r#"],"bridges":{{"provenance":{},"links":["#,
            quote(PROVENANCE)
        )
        .unwrap();
        for (n, (b, e)) in self.bridges.iter().zip(&self.energy.bridges).enumerate() {
            if n != 0 {
                out.push(',');
            }
            write!(out, concat!(
                r#"{{"id":{},"name":{},"src":{},"dst":{},"link":"{:?}","capacity":{},"#,
                r#""word_bits":{},"words":{},"transport_fj":{},"eo_fj":{},"oe_fj":{},"total_fj":{}}}"#
            ), b.id, quote(&b.name), b.src, b.dst, b.link, b.capacity, b.word_bits, e.words,
                e.transport_fj, e.eo_fj, e.oe_fj, e.total_fj()).unwrap();
        }
        let p = &self.phases;
        write!(
            out,
            r#"]}},"tank":{{"provenance":{},"ticks":{},"hold_stages":{},"peak_reduction_pct":{}"#,
            quote(PROVENANCE),
            p.synchronous.stages.len(),
            p.hold_stages,
            num(p.reduction_pct)
        )
        .unwrap();
        for (name, env) in [("synchronous", &p.synchronous), ("staggered", &p.staggered)] {
            write!(
                out,
                r#","{name}":{{"peak_f":{},"mean_f":{},"papr":{}}}"#,
                num(env.peak_f),
                num(env.mean_f),
                num(env.papr)
            )
            .unwrap();
        }
        let e = &self.energy;
        let pair = |(a, b): Pair| format!("[{},{}]", num(a), num(b));
        write!(out, concat!(
            r#"}},"cluster":{{"provenance":{},"compute_j":{},"interconnect_fj":{},"total_j":{}}}}}"#
        ), quote(PROVENANCE), pair(e.compute_j), e.interconnect_fj, pair(e.total_j)).unwrap();
        out
    }

    fn markdown(&self, out: &mut String) {
        let e = &self.energy;
        writeln!(
            out,
            "\n## {} islands, {} issue, {} costs\n",
            self.islands.len(),
            self.issue(),
            self.leg()
        )
        .unwrap();
        writeln!(out, "Checked {} forward and {} backward retirements in {} and {} cycles. All {} policy pairs restored the drained state with zero violations.\n", self.retired[0], self.retired[1], self.cycles[0], self.cycles[1], self.pairs).unwrap();
        writeln!(out, "### Tank load {PROVENANCE}\n\n| Alignment | Peak (F) | Mean (F) | PAPR |\n|---|---:|---:|---:|").unwrap();
        let p = &self.phases;
        for (label, env) in [("Synchronous", &p.synchronous), ("Staggered", &p.staggered)] {
            writeln!(
                out,
                "| {label} | {:.10e} | {:.10e} | {:.9} |",
                env.peak_f, env.mean_f, env.papr
            )
            .unwrap();
        }
        writeln!(
            out,
            "\nPeak reduction {PROVENANCE} = {:.7}%.\n",
            p.reduction_pct
        )
        .unwrap();
        writeln!(
            out,
            "### Island ledger with [S] CALIBRATED 10 MHz stage-2 inputs\n"
        )
        .unwrap();
        out.push_str("| Island | Domain | Offset (ticks) | Retired | Pairs issued | Branches | MEM | Transfers | Waits |\n|---|---|---:|---:|---:|---:|---:|---:|---:|\n");
        for i in &self.islands {
            writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                cell(&i.name),
                i.domain,
                i.phase,
                i.retired,
                i.bundles,
                i.resolves,
                i.mem,
                i.transfers,
                i.waits
            )
            .unwrap();
        }
        out.push_str("\nEnergy in pJ at each wire estimate. The JSON ledger gives all components in joules at full precision.\n\n");
        out.push_str("| Island | Wire | Datapath | Core hold | Front delta | Core | With memory |\n|---|---|---:|---:|---:|---:|---:|\n");
        let pair = |(a, b): Pair| format!("{a:e} / {b:e}");
        for (i, p) in self.islands.iter().zip(&e.islands) {
            for wire in ["median", "p90"] {
                let pj = |(a, b): Pair| if wire == "median" { a * 1e12 } else { b * 1e12 };
                writeln!(
                    out,
                    "| {} | {wire} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} |",
                    cell(&i.name),
                    pj(p.ledger.base.datapath),
                    pj(p.ledger.base.hold_core),
                    pj(p.ledger.front.added()),
                    pj(p.measured.core_j),
                    pj(p.measured.total_j)
                )
                .unwrap();
            }
        }
        writeln!(out, "\n### Bridges {PROVENANCE}\n\n| Bridge | Link | Words | Bits/word | Transport (fJ) | E/O (fJ) | O/E (fJ) | Total (fJ) |\n|---|---|---:|---:|---:|---:|---:|---:|").unwrap();
        for (b, x) in self.bridges.iter().zip(&e.bridges) {
            writeln!(
                out,
                "| {} | {:?} | {} | {} | {} | {} | {} | {} |",
                cell(&b.name),
                b.link,
                x.words,
                b.word_bits,
                x.transport_fj,
                x.eo_fj,
                x.oe_fj,
                x.total_fj()
            )
            .unwrap();
        }
        writeln!(
            out,
            "\nCluster {PROVENANCE} = {} J compute and memory + {} fJ bridges = {} J.",
            pair(e.compute_j),
            e.interconnect_fj,
            pair(e.total_j)
        )
        .unwrap();
    }
}

/// Deterministic reports in input order. JSON retains the full component ledger.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Verified cases.
    pub clusters: Vec<ClusterReport>,
}

impl Report {
    /// RFC 8259, with wire pairs in median then p90 order.
    pub fn to_json(&self) -> String {
        let rows = self
            .clusters
            .iter()
            .map(ClusterReport::json)
            .collect::<Vec<_>>()
            .join(",");
        format!(
            concat!(
                r#"{{"schema":"recant.spatial_core_cluster.v1","provenance":{},"#,
                r#""stage2_inputs":"[S] CALIBRATED 10 MHz Recant-Core TT 25 C","#,
                r#""tank_provenance":"[I] UNCALIBRATED","wire_order":["median","p90"],"clusters":[{}]}}"#,
                "\n"
            ),
            quote(PROVENANCE),
            rows
        )
    }

    /// Review tables with separate calibration scopes.
    pub fn to_markdown(&self) -> String {
        let mut out = String::from("# Spatial Recant-Core clusters\n\n");
        out.push_str("Only the 10 MHz TT 25 °C Recant-Core stage-2 inputs are [S] CALIBRATED. Every domain uses that compute reference at the first committed recovery point. Cluster pairs list median and p90 wire. The measured front replaces the lane proxy. Memory includes data hold, EXCH and the IMEM read proxy.\n\n");
        out.push_str("Tank, bridge and cluster figures are [I] UNCALIBRATED. PAPR divides peak by mean capacitance over all eight ticks of every cycle, including held bits. Staggering shifts whole traces with periodic boundaries. Each bridge action takes one clock. Transfer energy excludes FIFO storage and control.\n");
        for cluster in &self.clusters {
            cluster.markdown(&mut out);
        }
        out
    }
}
