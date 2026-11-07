//! Read every output of a flow run and check it; [`crate::markdown`]
//! writes the tables.
//!
//! The checks: the results of every simulation equal the workload's golden
//! values; each gate-level run takes as many cycles and fetches as the RTL
//! run of its workload; the routed designs have no DRC violations; the
//! gated design gates flops and the ungated one none; each power report
//! reconciles (the groups sum to the total, and each row's components to
//! its total); the timed runs read their delays. Timing closure is
//! reported as found, met or not.

use crate::design::Gating;
use crate::energy::Run;
use crate::flow::{Flow, GATE_RUNS, err_log};
use crate::mix::{self, Class, Mix};
use crate::netlist::ClockTree;
use crate::reports::{self, Power, Slack};
use crate::sample_report::SampledRuns;
use crate::sim::SimRun;
use crate::{pnr, sample, sdf, spef, suite, vcd, workload};
use std::path::Path;

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// One gate-level run of one workload.
#[derive(Debug)]
pub struct GateRun {
    /// [`GATE_RUNS`] name: `sdf` or `zero`.
    pub name: String,
    /// What the testbench reported.
    pub sim: SimRun,
    /// Power, toggles and the run's length.
    pub run: Run,
    /// SDF, VPI and other error lines of the run (stdout and stderr), by
    /// message.
    pub messages: Vec<(String, usize)>,
}

/// The gate-level runs of one workload on one design.
#[derive(Debug)]
pub struct WorkloadRuns {
    /// Index of [`suite::NAMES`].
    pub workload: usize,
    /// The runs, as [`GATE_RUNS`].
    pub gate: Vec<GateRun>,
}

impl WorkloadRuns {
    /// The run named `name`.
    pub fn get(&self, name: &str) -> Option<&GateRun> {
        self.gate.iter().find(|r| r.name == name)
    }
}

/// Everything measured on one design option.
#[derive(Debug)]
pub struct DesignSummary {
    /// The design option.
    pub gating: Gating,
    /// Synthesized cells and area (µm²).
    pub synth: (u64, f64),
    /// Post-route standard-cell area (µm²) and utilization (%).
    pub area: (f64, f64),
    /// Post-route instance counts by type (`report_cell_usage`).
    pub cells: Vec<(String, u64, f64)>,
    /// The clock network of the routed netlist: flops, gates, clock nets.
    pub clock: ClockTree,
    /// Detailed-route DRC violations.
    pub drc: u64,
    /// Dummy loads clock-tree synthesis inserted.
    pub dummy_loads: u64,
    /// Post-route timing.
    pub slack: Slack,
    /// Extracted parasitics.
    pub rc: spef::Parasitics,
    /// What the SDF adaptation for Icarus changed ([`sdf::Edits`]).
    pub sdf_edits: String,
    /// `INTERCONNECT` entries of the SDF Icarus read.
    pub interconnects: usize,
    /// The workloads' gate-level runs.
    pub runs: Vec<WorkloadRuns>,
    /// The sampled workloads' windows ([`crate::sample`]).
    pub sampled: Vec<SampledRuns>,
}

/// Everything a flow run measured.
#[derive(Debug)]
pub struct Summary {
    /// The RTL run of each workload: index of [`suite::NAMES`] and run.
    pub rtl: Vec<(usize, SimRun)>,
    /// The design options.
    pub designs: Vec<DesignSummary>,
    /// The hash of the firmware image in the work directory
    /// ([`sample::image_hash`]), and the hash each simulation log reports
    /// having loaded (`IMAGE` line), by log; resumed windows load
    /// checkpoints and are tied to the RTL run by their hashes instead.
    pub images: (u64, Vec<(String, Option<u64>)>),
}

impl Summary {
    /// Read the outputs of `flow` (its designs and workloads).
    pub fn read(flow: &Flow) -> Result<Self, String> {
        let mut rtl = Vec::new();
        let mut logs = Vec::new();
        for &w in &flow.workloads {
            let text = read(&flow.rtl_log(w))?;
            logs.push((
                flow.rtl_log(w).display().to_string(),
                sample::image_line(&text),
            ));
            rtl.push((w, SimRun::parse(&text)?));
        }
        let mut designs = Vec::new();
        for &g in &flow.designs {
            designs.push(DesignSummary::read(flow, g, &rtl)?);
            for (w, _) in rtl.iter().filter(|(_, r)| mix::gate_level(r.cycles)) {
                for (name, _) in GATE_RUNS {
                    let log = flow.run_dir(g, *w).join(format!("gate_{name}.log"));
                    logs.push((log.display().to_string(), sample::image_line(&read(&log)?)));
                }
            }
        }
        let image = sample::image_hash(&sample::hex_words(&read(&flow.image())?)?);
        Ok(Summary {
            rtl,
            designs,
            images: (image, logs),
        })
    }

    /// The RTL run of workload `w`.
    pub fn rtl_run(&self, w: usize) -> Option<&SimRun> {
        self.rtl.iter().find(|(i, _)| *i == w).map(|(_, r)| r)
    }

    /// The failed checks; empty when the run is good.
    pub fn failures(&self) -> Vec<String> {
        let mut f = Vec::new();
        for (w, rtl) in &self.rtl {
            let name = suite::NAMES[*w];
            let golden = workload::golden(*w);
            if rtl.results != golden {
                f.push(format!(
                    "{name}: RTL results {:08x?} != golden {golden:08x?}",
                    rtl.results
                ));
            }
            if rtl.workload != Some(*w as u64) {
                f.push(format!("{name}: the RTL run selected {:?}", rtl.workload));
            }
            if rtl.retired == 0 {
                f.push(format!(
                    "{name}: the RTL run counted no retired instructions"
                ));
            }
            // the histogram holds every retired instruction, of known
            // classes, and its fetch redirects explain the extra fetches
            let mix = Mix::of(&rtl.insns);
            if mix.total() != rtl.retired || mix.get(Class::Other) != 0 {
                f.push(format!(
                    "{name}: instruction mix {mix:?} for {} retired",
                    rtl.retired
                ));
            }
        }
        // the fetches beyond the retired instructions and the taken
        // branches are the start and end's, in every run
        for (w, r) in &self.rtl {
            let expected = r.retired + Mix::of(&r.insns).extra_fetches() + mix::START_END_FETCHES;
            if r.fetches != expected {
                f.push(format!(
                    "{}: {} fetches, expected {expected} (retired + taken branches + {})",
                    suite::NAMES[*w],
                    r.fetches,
                    mix::START_END_FETCHES
                ));
            }
        }
        // every simulation ran the firmware image of the work directory
        let (image, logs) = &self.images;
        for (log, h) in logs {
            if *h != Some(*image) {
                f.push(format!(
                    "{log}: loaded image {h:016x?}, the work directory's is {image:016x}"
                ));
            }
        }
        // a summary with gate-level runs has a model, validated both ways
        if let Some(e) = crate::model_markdown::model_error(self) {
            f.push(format!("instruction-level model: {e}"));
        }
        for d in &self.designs {
            d.failures(self, &mut f);
        }
        f
    }
}

impl DesignSummary {
    fn read(flow: &Flow, g: Gating, rtl: &[(usize, SimRun)]) -> Result<Self, String> {
        let pnr_dir = flow.design_dir(g, "pnr");
        let gate_dir = flow.design_dir(g, "gate");
        let clock = ClockTree::trace(&read(&pnr_dir.join(pnr::files::NETLIST))?)?;
        let is_clock = |n: &str| clock.is_clock(n);
        // every VCD of this design first, read in parallel
        let mut paths = Vec::new();
        for (w, _) in rtl.iter().filter(|(_, r)| mix::gate_level(r.cycles)) {
            for (name, _) in GATE_RUNS {
                paths.push(flow.run_dir(g, *w).join(format!("gate_{name}.vcd")));
            }
        }
        paths.extend(crate::sample_report::vcd_paths(flow, g));
        let toggles = vcd::count_files(&paths, flow.jobs, &is_clock)?;
        let toggles_of = |p: &Path| {
            toggles
                .get(p)
                .cloned()
                .ok_or(format!("{}: not read", p.display()))
        };
        let mut runs = Vec::new();
        for (w, rtl) in rtl.iter().filter(|(_, r)| mix::gate_level(r.cycles)) {
            let dir = flow.run_dir(g, *w);
            let mut gate = Vec::new();
            for (name, _) in GATE_RUNS {
                let log = dir.join(format!("gate_{name}.log"));
                let text = read(&log)?;
                let sim = SimRun::parse(&text)?;
                let power = Power::parse(&read(&dir.join("power").join(name).join("power.rpt"))?)?;
                let toggles = toggles_of(&dir.join(format!("gate_{name}.vcd")))?;
                let run = Run {
                    power,
                    toggles,
                    cycles: sim.cycles,
                    retired: rtl.retired,
                };
                let messages = sdf::sdf_messages(&(text + &read(&err_log(&log))?));
                gate.push(GateRun {
                    name: name.to_string(),
                    sim,
                    run,
                    messages,
                });
            }
            runs.push(WorkloadRuns { workload: *w, gate });
        }
        let log = read(&pnr_dir.join(pnr::files::LOG))?;
        Ok(DesignSummary {
            gating: g,
            synth: reports::yosys_stat(&read(&flow.design_dir(g, "synth").join("stat.txt"))?)?,
            area: reports::design_area(&read(&pnr_dir.join(pnr::files::AREA))?)?,
            cells: reports::cell_usage(&read(&pnr_dir.join(pnr::files::CELLS))?)?,
            drc: reports::drc_violations(&log)?,
            dummy_loads: reports::cts_dummy_loads(&log),
            slack: Slack::parse(&read(&pnr_dir.join(pnr::files::SLACK))?)?,
            rc: spef::summarize(&read(&pnr_dir.join(pnr::files::SPEF))?, &is_clock)?,
            sdf_edits: read(&gate_dir.join(sdf::EDITS))?.trim().to_string(),
            interconnects: read(&gate_dir.join(sdf::ICARUS))?
                .matches("(INTERCONNECT ")
                .count(),
            sampled: crate::sample_report::read_all(flow, g, rtl, &toggles_of)?,
            clock,
            runs,
        })
    }

    fn failures(&self, all: &Summary, f: &mut Vec<String>) {
        let d = self.gating.name();
        for x in &self.sampled {
            match all.rtl_run(x.workload) {
                Some(rtl) => {
                    crate::sample_report::failures(self, x, rtl, &workload::golden(x.workload), f)
                }
                None => f.push(format!("{d} {}: no RTL run", suite::NAMES[x.workload])),
            }
        }
        match self.gating {
            Gating::Ungated if self.clock.gated_flops != 0 => f.push(format!(
                "{d}: {} flops behind clock gates",
                self.clock.gated_flops
            )),
            Gating::Gated if self.clock.gated_flops == 0 => {
                f.push(format!("{d}: no flop behind a clock gate"));
            }
            _ => {}
        }
        if self.drc != 0 {
            f.push(format!(
                "{d}: {} DRC violations after detailed routing",
                self.drc
            ));
        }
        // the clock trace, the parasitics and the VCD agree on the clock
        // network, and the trace saw every sequential cell
        let nets = self.clock.nets.len() as u64;
        if self.rc.clock.nets != nets {
            f.push(format!(
                "{d}: {} clock nets in the SPEF, {nets} traced",
                self.rc.clock.nets
            ));
        }
        if !self.clock.off_path.is_empty() {
            f.push(format!(
                "{d}: clock-driven nets that reach no flop, counted as data: {:?}",
                self.clock.off_path
            ));
        }
        let seq = self
            .cells
            .iter()
            .find(|(t, ..)| t == "Sequential cell")
            .map(|&(_, n, _)| n);
        if seq != Some(self.clock.flops) {
            f.push(format!(
                "{d}: {seq:?} sequential cells reported, {} flops traced",
                self.clock.flops
            ));
        }
        for wr in &self.runs {
            let name = suite::NAMES[wr.workload];
            let golden = workload::golden(wr.workload);
            let Some(rtl) = all.rtl_run(wr.workload) else {
                f.push(format!("{d} {name}: no RTL run"));
                continue;
            };
            for r in &wr.gate {
                let at = format!("{d} {name} gate-level {}", r.name);
                if r.sim.results != golden {
                    f.push(format!(
                        "{at}: results {:08x?} != golden {golden:08x?}",
                        r.sim.results
                    ));
                }
                // the testbench's own argument: this catches a stale or
                // misplaced log; that the firmware ran the selected
                // workload shows in the golden comparison above
                if r.sim.workload != Some(wr.workload as u64) {
                    f.push(format!("{at}: selected {:?}", r.sim.workload));
                }
                if (r.sim.cycles, r.sim.fetches) != (rtl.cycles, rtl.fetches) {
                    f.push(format!(
                        "{at}: {} cycles {} fetches, RTL {} {}",
                        r.sim.cycles, r.sim.fetches, rtl.cycles, rtl.fetches
                    ));
                }
                if r.run.toggles.clock_nets != nets {
                    f.push(format!(
                        "{at}: {} clock nets in the VCD, {nets} traced",
                        r.run.toggles.clock_nets
                    ));
                }
                for g in ["Sequential", "Combinational", "Clock"] {
                    if r.run.power.group(g).is_none() {
                        f.push(format!("{at}: no {g} group in the power report"));
                    }
                }
                let err = r.run.power.reconcile_error();
                if err > 1e-4 {
                    f.push(format!(
                        "{at}: power report does not reconcile: {err:.2e} relative"
                    ));
                }
                if r.name == "sdf" {
                    // the timed run must have read its delays: no parse
                    // or matching failures
                    for m in sdf::sdf_rejects(&r.messages, self.interconnects) {
                        f.push(format!("{at}: Icarus message not allowed: {m}"));
                    }
                } else {
                    for (msg, n) in &r.messages {
                        f.push(format!("{at}: {n} x {msg:?}"));
                    }
                }
            }
            // and toggle more (glitches) than the zero-delay run
            // (the sampled workloads' checks follow this loop)
            let toggles = |n: &str| wr.get(n).map(|r| r.run.toggles.data_toggles);
            if let (Some(timed), Some(zero)) = (toggles("sdf"), toggles("zero"))
                && timed <= zero
            {
                f.push(format!(
                    "{d} {name}: the SDF run toggled no more than the zero-delay run ({timed} <= {zero}): delays not applied?"
                ));
            }
        }
    }
}
