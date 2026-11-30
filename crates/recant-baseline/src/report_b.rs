//! Baseline B's report (#49): CV32E40P's RTL runs of each workload on
//! both images, B-simd (the CORE-V kernels) and B-scalar (the RV32IM
//! image of Baseline A), checked against the golden values, each
//! design's synthesis and place-and-route figures, and the energy of
//! every run at gate level ([`crate::report_b_energy`], slice 2, #1027).
//!
//! The checks: every run's results equal the golden values; it ran the
//! workload selected and loaded its image (`IMAGE` line); it counted
//! retired instructions; each routed design has no DRC violation, meets
//! setup and hold, and keeps the core's clock gate (the gated design
//! also gates flops of its own).

use crate::core::{SCALAR, SIMD};
use crate::design::Gating;
use crate::flow::Flow;
use crate::netlist::ClockTree;
use crate::report_b_energy::EnergyB;
use crate::reports::{self, Slack};
use crate::sim::SimRun;
use crate::{pnr, sample, suite, workload};
use std::fmt::Write as _;
use std::path::Path;

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// One workload's RTL runs.
#[derive(Debug)]
pub struct RtlPair {
    /// Index of [`suite::NAMES`].
    pub workload: usize,
    /// The CORE-V image's run.
    pub simd: SimRun,
    /// The RV32IM image's run.
    pub scalar: SimRun,
}

/// One routed design option.
#[derive(Debug)]
pub struct DesignB {
    /// The design option.
    pub gating: Gating,
    /// Synthesized cells and area (µm²).
    pub synth: (u64, f64),
    /// Post-route standard-cell area (µm²) and utilization (%).
    pub area: (f64, f64),
    /// Post-route instance counts by type (`report_cell_usage`).
    pub cells: Vec<(String, u64, f64)>,
    /// The clock network of the routed netlist.
    pub clock: ClockTree,
    /// Detailed-route DRC violations.
    pub drc: u64,
    /// Post-route timing.
    pub slack: Slack,
}

/// Everything the flow measures on CV32E40P.
#[derive(Debug)]
pub struct ReportB {
    /// The RTL runs, in workload order.
    pub rtl: Vec<RtlPair>,
    /// The routed design options.
    pub designs: Vec<DesignB>,
    /// Each RTL log, the image hash it loaded and its image's hash.
    pub images: Vec<(String, Option<u64>, u64)>,
    /// The gate-level runs of each routed design option.
    pub energy: Vec<EnergyB>,
}

impl ReportB {
    /// Read the outputs of `flow` (a CV32E40P flow).
    pub fn read(flow: &Flow) -> Result<Self, String> {
        let mut hashes = Vec::new();
        for image in [SIMD, SCALAR] {
            let words = sample::hex_words(&read(&flow.image_hex(image))?)?;
            hashes.push((image, sample::image_hash(&words)));
        }
        let mut images = Vec::new();
        let mut rtl = Vec::new();
        for &w in &flow.workloads {
            let mut runs = Vec::new();
            for &(image, hash) in &hashes {
                let log = flow.rtl_log_of(image, w);
                let text = read(&log)?;
                images.push((log.display().to_string(), sample::image_line(&text), hash));
                runs.push(SimRun::parse(&text).map_err(|e| format!("{}: {e}", log.display()))?);
            }
            let scalar = runs.pop().ok_or("no scalar run")?;
            let simd = runs.pop().ok_or("no SIMD run")?;
            rtl.push(RtlPair {
                workload: w,
                simd,
                scalar,
            });
        }
        let mut designs = Vec::new();
        let mut energy = Vec::new();
        for &g in &flow.designs {
            energy.push(EnergyB::read(flow, g)?);
            let pnr_dir = flow.design_dir(g, "pnr");
            designs.push(DesignB {
                gating: g,
                synth: reports::yosys_stat(&read(&flow.design_dir(g, "synth").join("stat.txt"))?)?,
                area: reports::design_area(&read(&pnr_dir.join(pnr::files::AREA))?)?,
                cells: reports::cell_usage(&read(&pnr_dir.join(pnr::files::CELLS))?)?,
                clock: ClockTree::trace(&read(&pnr_dir.join(pnr::files::NETLIST))?)?,
                drc: reports::drc_violations(&read(&pnr_dir.join(pnr::files::LOG))?)?,
                slack: Slack::parse(&read(&pnr_dir.join(pnr::files::SLACK))?)?,
            });
        }
        Ok(ReportB {
            rtl,
            designs,
            images,
            energy,
        })
    }

    /// The failed checks; empty when the run is good.
    pub fn failures(&self) -> Vec<String> {
        let mut f = Vec::new();
        for p in &self.rtl {
            let name = suite::NAMES[p.workload];
            let golden = workload::golden(p.workload);
            for (label, r) in [("B-simd", &p.simd), ("B-scalar", &p.scalar)] {
                if r.results != golden {
                    f.push(format!(
                        "{name} {label}: results {:08x?} != golden {golden:08x?}",
                        r.results
                    ));
                }
                if r.workload != Some(p.workload as u64) {
                    f.push(format!("{name} {label}: selected {:?}", r.workload));
                }
                if r.retired == 0 {
                    f.push(format!("{name} {label}: no retired instructions"));
                }
            }
        }
        for (log, loaded, image) in &self.images {
            if *loaded != Some(*image) {
                f.push(format!(
                    "{log}: loaded image {loaded:016x?}, expected {image:016x}"
                ));
            }
        }
        for d in &self.designs {
            let n = d.gating.name();
            if d.drc != 0 {
                f.push(format!(
                    "{n}: {} DRC violations after detailed routing",
                    d.drc
                ));
            }
            if !d.slack.met() {
                f.push(format!("{n}: timing not met: {:?}", d.slack));
            }
            if d.clock.gates == 0 || d.clock.gated_flops == 0 {
                f.push(format!(
                    "{n}: no clock gate drives a flop: {:?}",
                    d.clock.gates
                ));
            }
        }
        for (e, d) in self.energy.iter().zip(&self.designs) {
            e.failures(d.clock.nets.len(), &mut f);
        }
        f
    }

    /// The tables.
    pub fn markdown(&self) -> String {
        let mut s = String::from(
            "# Baseline B: CV32E40P (COREV_PULP=1), RTL and ASAP7 place and route\n\n\
             ## RTL runs: B-simd (CORE-V image) and B-scalar (RV32IM image)\n\n\
             | workload | golden | B-simd cycles | B-simd retired | B-scalar cycles | B-scalar retired | cycles B-simd / B-scalar |\n\
             |---|---|---:|---:|---:|---:|---:|\n",
        );
        for p in &self.rtl {
            let golden = workload::golden(p.workload);
            let ok = p.simd.results == golden && p.scalar.results == golden;
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {:.3} |",
                suite::NAMES[p.workload],
                if ok { "match" } else { "MISMATCH" },
                p.simd.cycles,
                p.simd.retired,
                p.scalar.cycles,
                p.scalar.retired,
                p.simd.cycles as f64 / p.scalar.cycles as f64,
            );
        }
        s.push_str(
            "\n## Place and route (ASAP7 RVT, TT, 500 MHz)\n\n\
             | design | synth cells | synth area µm² | cells | flops | clock gates | gated flops | cell area µm² | utilization % | setup slack ps | hold slack ps | TNS ps | DRC |\n\
             |---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
        );
        for d in &self.designs {
            let total = d
                .cells
                .iter()
                .find(|(t, ..)| t == "Total")
                .map_or(0, |(_, n, _)| *n);
            let _ = writeln!(
                s,
                "| {} | {} | {:.2} | {} | {} | {} | {} | {:.2} | {:.1} | {:.3} | {:.3} | {:.3} | {} |",
                d.gating.name(),
                d.synth.0,
                d.synth.1,
                total,
                d.clock.flops,
                d.clock.gates,
                d.clock.gated_flops,
                d.area.0,
                d.area.1,
                d.slack.setup,
                d.slack.hold,
                d.slack.tns,
                d.drc,
            );
        }
        for e in &self.energy {
            s += &e.markdown();
        }
        s
    }

    /// `baseline_b.tsv` of the gated design, with the tool versions of
    /// `versions`; `None` without a gated design.
    pub fn tsv(&self, versions: &str) -> Option<String> {
        let (e, d) = self
            .energy
            .iter()
            .zip(&self.designs)
            .find(|(e, _)| e.gating == Gating::Gated)?;
        Some(crate::report_b_energy::tsv(e, d, versions))
    }
}
