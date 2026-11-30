//! Baseline B's energy (#49, #1027): CV32E40P's full timed gate-level runs
//! ([`crate::flow_gate_b`]) of the short workloads on both images, B-simd
//! and B-scalar, each with OpenSTA's power report on its VCD, read back
//! through [`crate::activity::read`] (which refuses a log, report or
//! toggle file of another netlist or power input), checked, and written
//! as a table and as `baseline_b.tsv` ([`tsv`]).
//!
//! The checks of each run: its results equal the golden values; it ran
//! the workload selected and loaded its image; it took the RTL run's
//! cycles and fetches, and its `HASH` (every bus transaction with its
//! cycle, address, write enable, byte enables and written data) equals
//! the RTL run's, so no X or late value reached the memory ports; Icarus
//! read the SDF (no message outside [`crate::sdf::sdf_rejects`]'s
//! allowlist); the VCD has every traced clock net; the power report has
//! the Sequential, Combinational and Clock groups and reconciles.
//!
//! Energy per run is OpenSTA's average power times the VCD window,
//! energy per instruction divides by the instructions the RTL run retired
//! ([`crate::energy::Run`]); a group's energy is its power times the same
//! window.

use crate::core::Image;
use crate::design::Gating;
use crate::energy::Run;
use crate::flow::{Flow, err_log};
use crate::flow_gate_b::RUN;
use crate::sample::{self, HashLine};
use crate::sim::SimRun;
use crate::spef::Parasitics;
use crate::{pnr, sdf, spef, suite, workload};
use std::fmt::Write as _;
use std::path::Path;

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The label of an image in the tables: `B-simd` or `B-scalar`.
pub fn label(image: Image) -> &'static str {
    if image == crate::core::SIMD {
        "B-simd"
    } else {
        "B-scalar"
    }
}

/// One timed gate-level run of one workload on one image.
#[derive(Debug)]
pub struct GateB {
    /// Index of [`suite::NAMES`].
    pub workload: usize,
    /// The firmware image.
    pub image: Image,
    /// What the testbench reported.
    pub sim: SimRun,
    /// The run's `HASH` line and the RTL run's.
    pub hash: (Option<HashLine>, Option<HashLine>),
    /// The RTL run of the same image and workload.
    pub rtl: SimRun,
    /// The image the run loaded (`IMAGE` line) and the image file's hash.
    pub image_hash: (Option<u64>, u64),
    /// Power, toggles, cycles and the RTL run's retired instructions.
    pub run: Run,
    /// Icarus's SDF, VPI and error messages, by message.
    pub messages: Vec<(String, usize)>,
}

impl GateB {
    /// Energy of the power report's group `name` over the run, joules.
    pub fn group_energy(&self, name: &str) -> Option<f64> {
        Some(self.run.power.group(name)?.total * self.run.seconds())
    }
}

/// Every gate-level run of one routed design option.
#[derive(Debug)]
pub struct EnergyB {
    /// The design option.
    pub gating: Gating,
    /// The runs: each short workload of the flow on B-simd, then on
    /// B-scalar ([`Flow::runs_b`]).
    pub runs: Vec<GateB>,
    /// The RTL runs too long for gate-level simulation: image, workload
    /// and RTL cycles.
    pub long: Vec<(Image, usize, u64)>,
    /// `INTERCONNECT` entries of the SDF Icarus read.
    pub interconnects: usize,
    /// What the SDF adaptation for Icarus changed.
    pub sdf_edits: String,
    /// Extracted parasitics: data and clock wire capacitance.
    pub rc: Parasitics,
    /// The design's keys ([`crate::provenance`]).
    pub keys: crate::provenance::Keys,
}

fn hash_of(text: &str) -> Result<Option<HashLine>, String> {
    Ok(HashLine::parse_all(text)?.into_iter().find(|h| h.k == 0))
}

impl EnergyB {
    /// Read design `g`'s gate-level runs of `flow` (a CV32E40P flow).
    pub fn read(flow: &Flow, g: Gating) -> Result<Self, String> {
        let pnr_dir = flow.design_dir(g, "pnr");
        let gate_dir = flow.design_dir(g, "gate");
        let clock = crate::netlist::ClockTree::trace(&read(&pnr_dir.join(pnr::files::NETLIST))?)?;
        let keys = crate::provenance::current(flow, g)?;
        let mut runs = Vec::new();
        let mut long = Vec::new();
        let short = flow.runs_b()?;
        for &image in flow.core.images() {
            let words = sample::hex_words(&read(&flow.image_hex(image))?)?;
            let file_hash = sample::image_hash(&words);
            for &w in &flow.workloads {
                let rtl_text = read(&flow.rtl_log_of(image, w))?;
                let rtl = SimRun::parse(&rtl_text)?;
                if !short.contains(&(image, w)) {
                    long.push((image, w, rtl.cycles));
                    continue;
                }
                let log = flow.gate_log_b(g, image, w);
                let dir = flow.gate_dir_b(g, image, w).join("power").join(RUN);
                let (text, power, toggles) = crate::activity::read(&log, &dir, keys)?;
                let sim = SimRun::parse(&text).map_err(|e| format!("{}: {e}", log.display()))?;
                let run = Run {
                    power,
                    toggles,
                    cycles: sim.cycles,
                    retired: rtl.retired,
                };
                runs.push(GateB {
                    workload: w,
                    image,
                    hash: (hash_of(&text)?, hash_of(&rtl_text)?),
                    image_hash: (sample::image_line(&text), file_hash),
                    messages: sdf::sdf_messages(&(text + &read(&err_log(&log))?)),
                    sim,
                    rtl,
                    run,
                });
            }
        }
        Ok(EnergyB {
            gating: g,
            runs,
            long,
            interconnects: read(&gate_dir.join(sdf::ICARUS))?
                .matches("(INTERCONNECT ")
                .count(),
            sdf_edits: read(&gate_dir.join(sdf::EDITS))?.trim().to_string(),
            rc: spef::summarize(&read(&pnr_dir.join(pnr::files::SPEF))?, &|n| {
                clock.is_clock(n)
            })?,
            keys,
        })
    }

    /// The failed checks, added to `f`; `clock_nets` is the routed
    /// netlist's traced clock-net count.
    pub fn failures(&self, clock_nets: usize, f: &mut Vec<String>) {
        for r in &self.runs {
            let at = format!(
                "{} {} {} gate-level",
                self.gating.name(),
                suite::NAMES[r.workload],
                label(r.image)
            );
            let golden = workload::golden(r.workload);
            if r.sim.results != golden {
                f.push(format!(
                    "{at}: results {:08x?} != golden {golden:08x?}",
                    r.sim.results
                ));
            }
            if r.sim.workload != Some(r.workload as u64) {
                f.push(format!("{at}: selected {:?}", r.sim.workload));
            }
            if r.image_hash.0 != Some(r.image_hash.1) {
                f.push(format!("{at}: loaded image {:016x?}", r.image_hash.0));
            }
            if (r.sim.cycles, r.sim.fetches) != (r.rtl.cycles, r.rtl.fetches) {
                f.push(format!(
                    "{at}: {} cycles {} fetches, RTL {} {}",
                    r.sim.cycles, r.sim.fetches, r.rtl.cycles, r.rtl.fetches
                ));
            }
            match &r.hash {
                (Some(g), Some(rtl)) if g == rtl => {}
                (g, rtl) => f.push(format!("{at}: HASH {g:?} != RTL {rtl:?}")),
            }
            if r.run.toggles.clock_nets != clock_nets as u64 {
                f.push(format!(
                    "{at}: {} clock nets in the VCD, {clock_nets} traced",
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
            for m in sdf::sdf_rejects(&r.messages, self.interconnects) {
                f.push(format!("{at}: Icarus message not allowed: {m}"));
            }
        }
    }

    /// The run of `workload` on `image`.
    pub fn get(&self, workload: usize, image: Image) -> Option<&GateB> {
        self.runs
            .iter()
            .find(|r| r.workload == workload && r.image == image)
    }

    /// The energy table.
    pub fn markdown(&self) -> String {
        let mut s = format!(
            "\n## Energy: {}, timed gate-level (post-route SDF), every run in full\n\n\
             SDF adaptation for Icarus: {}; {} interconnect delays. Wire capacitance: data nets {:.3} pF ({} nets), clock network {:.3} pF ({} nets).\n\n\
             | workload | image | cycles | retired | power (µW) | energy/run (nJ) | energy/instr (pJ) | α_CMOS | Sequential (nJ) | Combinational (nJ) | Clock (nJ) | leakage (nJ) |\n\
             |---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
            self.gating.name(),
            self.sdf_edits,
            self.interconnects,
            self.rc.data.wire_cap * 1e12,
            self.rc.data.nets,
            self.rc.clock.wire_cap * 1e12,
            self.rc.clock.nets,
        );
        for r in &self.runs {
            let nj = |g: &str| r.group_energy(g).map_or(f64::NAN, |e| e * 1e9);
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {:.3} | {:.3} | {:.2} | {:.5} | {:.3} | {:.3} | {:.3} | {:.4} |",
                suite::NAMES[r.workload],
                label(r.image),
                r.sim.cycles,
                r.run.retired,
                r.run.power.total.total * 1e6,
                r.run.energy() * 1e9,
                r.run.per_instruction() * 1e12,
                r.run.alpha(),
                nj("Sequential"),
                nj("Combinational"),
                nj("Clock"),
                r.run.power.total.leakage * r.run.seconds() * 1e9,
            );
        }
        if !self.long.is_empty() {
            s += "\nNot simulated at gate level (RTL run above the gate-level limit; #1033):";
            for (image, w, cycles) in &self.long {
                let _ = write!(
                    s,
                    " {} {} ({cycles} cycles);",
                    suite::NAMES[*w],
                    label(*image)
                );
            }
            s.push('\n');
        }
        s
    }
}

/// The columns of `baseline_b.tsv`, in order.
pub const COLUMNS: [&str; 12] = [
    "workload",
    "image",
    "cycles",
    "retired",
    "energy_nj",
    "pj_per_instr",
    "alpha_cmos",
    "sequential_nj",
    "combinational_nj",
    "clock_nj",
    "leakage_nj",
    "power_uw",
];

/// `baseline_b.tsv`: the provenance header (the tool versions of
/// `versions`, the design's keys and its physical figures as `name value`
/// rows), then one row per run.
pub fn tsv(e: &EnergyB, d: &crate::report_b::DesignB, versions: &str) -> String {
    let mut s = String::from(
        "# Baseline B (issues #49, #1027): energy per workload, gated CV32E40P v1.8.3 (COREV_PULP=1, FPU=0),\n\
         # ASAP7 RVT TT 0.7 V 25 C, 500 MHz, full timed gate-level runs (post-route SDF, Icarus) with OpenSTA\n\
         # report_power on each run's VCD. Images: B-simd (the firmware's `xcv` feature, CORE-V SIMD kernels)\n\
         # and B-scalar (the RV32IM image of Baseline A). Every run's results equal the golden values and its\n\
         # bus-transaction HASH equals the RTL run's; retired instructions come from the RTL run (minstret).\n\
         # Rows: the workloads whose RTL run took at most 300 000 cycles (Baseline A's gate-level limit,\n\
         # crates/recant-baseline/src/mix.rs); qcnn and qcnn_im2col (0.35 to 0.95 million cycles) are not\n\
         # simulated at gate level yet (#1033; Icarus runs this netlist at 12 to 25 cycles a second).\n\
         # Written by `recant-baseline --core cv32e40p --design gated run` (report step) from the tool's own\n\
         # outputs; the run directories are not kept, so this table is the record. It is the source of its\n\
         # facts in the repo: no committed input reproduces it, so it is not a generated file (PLAYBOOK §4);\n\
         # a new run is a new measurement. Columns: crates/recant-baseline/src/report_b_energy.rs.\n",
    );
    for l in versions.lines().filter(|l| !l.trim().is_empty()) {
        let _ = writeln!(s, "# tool: {}", l.trim());
    }
    let _ = writeln!(
        s,
        "# keys: netlist {:016x}, power {:016x} (crates/recant-baseline/src/provenance.rs)",
        e.keys.netlist, e.keys.power
    );
    let total = d
        .cells
        .iter()
        .find(|(t, ..)| t == "Total")
        .map_or(0, |(_, n, _)| *n);
    let leakage_uw = e
        .runs
        .first()
        .map_or(0.0, |r| r.run.power.total.leakage * 1e6);
    let rows: [(&str, String); 15] = [
        ("design", e.gating.name().to_string()),
        (
            "clock_hz",
            format!("{}", 1e12 / f64::from(crate::design::PERIOD_PS)),
        ),
        ("cells", total.to_string()),
        ("flops", d.clock.flops.to_string()),
        ("clock_gates", d.clock.gates.to_string()),
        ("gated_flops", d.clock.gated_flops.to_string()),
        ("cell_area_um2", format!("{:.2}", d.area.0)),
        ("utilization_pct", format!("{:.1}", d.area.1)),
        ("setup_wns_ps", format!("{:.3}", d.slack.setup)),
        ("hold_wns_ps", format!("{:.3}", d.slack.hold)),
        ("setup_tns_ps", format!("{:.3}", d.slack.tns)),
        ("drc", d.drc.to_string()),
        ("leakage_uw", format!("{leakage_uw:.4}")),
        (
            "wire_cap_data_pf",
            format!("{:.3}", e.rc.data.wire_cap * 1e12),
        ),
        (
            "wire_cap_clock_pf",
            format!("{:.3}", e.rc.clock.wire_cap * 1e12),
        ),
    ];
    for (k, v) in rows {
        let _ = writeln!(s, "{k}\t{v}");
    }
    s += &COLUMNS.join("\t");
    s.push('\n');
    for r in &e.runs {
        let nj = |g: &str| r.group_energy(g).map_or(f64::NAN, |x| x * 1e9);
        let _ = writeln!(
            s,
            "{}\t{}\t{}\t{}\t{:.3}\t{:.2}\t{:.5}\t{:.3}\t{:.3}\t{:.3}\t{:.4}\t{:.3}",
            suite::NAMES[r.workload],
            label(r.image),
            r.sim.cycles,
            r.run.retired,
            r.run.energy() * 1e9,
            r.run.per_instruction() * 1e12,
            r.run.alpha(),
            nj("Sequential"),
            nj("Combinational"),
            nj("Clock"),
            r.run.power.total.leakage * r.run.seconds() * 1e9,
            r.run.power.total.total * 1e6,
        );
    }
    s
}
