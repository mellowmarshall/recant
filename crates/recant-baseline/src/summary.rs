//! Read every output of a flow run, check it, and write the energy table.
//!
//! The checks: both CRCs of every simulation equal the golden values; the
//! gate-level runs take as many cycles and fetches as the RTL run; the
//! routed design has no DRC violations; each power report reconciles (the
//! groups sum to the total, and each row's components to its total).
//! Timing closure is reported as found, met or not.

use crate::energy::{HandEstimate, Run};
use crate::flow::{Flow, GATE_RUNS};
use crate::reports::{self, Power, Slack};
use crate::sim::SimRun;
use crate::{design, inputs, pnr, spef, vcd, workload};
use std::fmt::Write as _;
use std::path::Path;

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// Everything a flow run measured.
#[derive(Debug)]
pub struct Summary {
    /// Synthesized cells and area (µm²).
    pub synth: (u64, f64),
    /// Post-route standard-cell area (µm²) and utilization (%).
    pub area: (f64, f64),
    /// Post-route instance counts by type (`report_cell_usage`).
    pub cells: Vec<(String, u64, f64)>,
    /// Flops in the routed netlist.
    pub flops: u64,
    /// Detailed-route DRC violations.
    pub drc: u64,
    /// Dummy loads clock-tree synthesis inserted.
    pub dummy_loads: u64,
    /// Post-route timing.
    pub slack: Slack,
    /// The RTL run.
    pub rtl: SimRun,
    /// The gate-level runs, as [`GATE_RUNS`].
    pub runs: Vec<(String, SimRun, Run)>,
    /// Extracted parasitics.
    pub rc: spef::Parasitics,
    /// What the SDF adaptation for Icarus changed ([`crate::sdf::Edits`]).
    pub sdf_edits: String,
    /// SDF, VPI and other error lines of the timed gate-level run, by message.
    pub sdf_errors: Vec<(String, usize)>,
    /// `INTERCONNECT` entries of the SDF Icarus read.
    pub interconnects: usize,
    /// Error and warning lines of the zero-delay run (it must have none).
    pub zero_messages: Vec<(String, usize)>,
}

impl Summary {
    /// Read the outputs of `flow`.
    pub fn read(flow: &Flow) -> Result<Self, String> {
        let pnr_dir = flow.dir("pnr");
        let sim = flow.dir("sim");
        let rtl = SimRun::parse(&read(&sim.join("rtl.log"))?)?;
        let netlist = read(&pnr_dir.join(pnr::files::NETLIST))?;
        let flops = netlist
            .lines()
            .filter(|l| l.trim_start().starts_with("DFF"))
            .count() as u64;
        // stdout and stderr of a gate-level run
        let messages = |name: &str| -> Result<Vec<(String, usize)>, String> {
            let log = sim.join(format!("gate_{name}.log"));
            let text = read(&log)? + &read(&crate::flow::err_log(&log))?;
            Ok(crate::sim::sdf_messages(&text))
        };
        let mut runs = Vec::new();
        for (name, _) in GATE_RUNS {
            let gate = SimRun::parse(&read(&sim.join(format!("gate_{name}.log")))?)?;
            let power = Power::parse(&read(&flow.dir("power").join(name).join("power.rpt"))?)?;
            let path = sim.join(format!("gate_{name}.vcd"));
            let file =
                std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let toggles = vcd::count(std::io::BufReader::new(file), &["tb", "dut"])?;
            let run = Run {
                power,
                toggles,
                cycles: gate.cycles,
                retired: rtl.retired,
            };
            runs.push((name.to_string(), gate, run));
        }
        Ok(Summary {
            synth: reports::yosys_stat(&read(&flow.dir("synth").join("stat.txt"))?)?,
            area: reports::design_area(&read(&pnr_dir.join(pnr::files::AREA))?)?,
            cells: reports::cell_usage(&read(&pnr_dir.join(pnr::files::CELLS))?)?,
            flops,
            drc: reports::drc_violations(&read(&pnr_dir.join(pnr::files::LOG))?)?,
            dummy_loads: reports::cts_dummy_loads(&read(&pnr_dir.join(pnr::files::LOG))?),
            slack: Slack::parse(&read(&pnr_dir.join(pnr::files::SLACK))?)?,
            rtl,
            runs,
            rc: spef::summarize(&read(&pnr_dir.join(pnr::files::SPEF))?)?,
            sdf_edits: read(&sim.join("final_icarus.sdf.edits"))?
                .trim()
                .to_string(),
            sdf_errors: messages("sdf")?,
            interconnects: read(&sim.join("final_icarus.sdf"))?
                .matches("(INTERCONNECT ")
                .count(),
            zero_messages: messages("zero")?,
        })
    }

    /// The failed checks; empty when the run is good.
    pub fn failures(&self) -> Vec<String> {
        let golden = workload::golden();
        let mut f = Vec::new();
        if self.rtl.results != golden {
            f.push(format!(
                "RTL results {:08x?} != golden {golden:08x?}",
                self.rtl.results
            ));
        }
        if self.rtl.retired == 0 {
            f.push("the RTL run counted no retired instructions".into());
        }
        for (name, gate, run) in &self.runs {
            if gate.results != golden {
                f.push(format!(
                    "gate-level {name} results {:08x?} != golden {golden:08x?}",
                    gate.results
                ));
            }
            if (gate.cycles, gate.fetches) != (self.rtl.cycles, self.rtl.fetches) {
                f.push(format!(
                    "gate-level {name}: {} cycles {} fetches, RTL {} {}",
                    gate.cycles, gate.fetches, self.rtl.cycles, self.rtl.fetches
                ));
            }
            let err = run.power.reconcile_error();
            if err > 1e-4 {
                f.push(format!(
                    "{name} power report does not reconcile: {:.2e} relative",
                    err
                ));
            }
        }
        // the timed run must have read its delays: no parse or matching
        // failures, and more toggles (glitches) than the zero-delay run
        for r in crate::sim::sdf_rejects(&self.sdf_errors, self.interconnects) {
            f.push(format!("Icarus SDF run: message not allowed: {r}"));
        }
        for (msg, n) in &self.zero_messages {
            f.push(format!("zero-delay run: {n} x {msg:?}"));
        }
        let toggles = |n: &str| {
            self.runs
                .iter()
                .find(|(name, ..)| name == n)
                .map(|(.., r)| r.toggles.data_toggles)
        };
        if let (Some(timed), Some(zero)) = (toggles("sdf"), toggles("zero"))
            && timed <= zero
        {
            f.push(format!(
                "the SDF run toggled no more than the zero-delay run ({timed} <= {zero}): delays not applied?"
            ));
        }
        if self.drc != 0 {
            f.push(format!(
                "{} DRC violations after detailed routing",
                self.drc
            ));
        }
        f
    }

    /// The results as Markdown.
    pub fn markdown(&self) -> String {
        let mut s = String::new();
        let period = f64::from(design::PERIOD_PS);
        self.caveats(&mut s);
        let _ = writeln!(s, "## Implementation\n");
        let _ = writeln!(s, "| item | value |\n|---|---|");
        let _ = writeln!(
            s,
            "| clock target | {period} ps ({:.0} MHz) |",
            1e6 / period
        );
        let _ = writeln!(
            s,
            "| synthesized cells / area | {} / {:.1} µm² |",
            self.synth.0, self.synth.1
        );
        let _ = writeln!(
            s,
            "| post-route cell area / utilization | {:.0} µm² / {:.0} % |",
            self.area.0, self.area.1
        );
        let _ = writeln!(s, "| flops | {} |", self.flops);
        for (name, n, a) in &self.cells {
            let _ = writeln!(s, "| cells: {name} | {n} ({a:.2} µm²) |");
        }
        let _ = writeln!(s, "| worst setup slack | {:.1} ps |", self.slack.setup);
        let _ = writeln!(s, "| worst hold slack | {:.1} ps |", self.slack.hold);
        let _ = writeln!(s, "| total negative slack | {:.1} ps |", self.slack.tns);
        let _ = writeln!(
            s,
            "| timing | {} |",
            if self.slack.met() { "met" } else { "NOT met" }
        );
        let _ = writeln!(s, "| DRC violations after routing | {} |", self.drc);
        let (d, c) = (&self.rc.data, &self.rc.clock);
        let _ = writeln!(
            s,
            "| extracted wire cap: data / clock | {:.1} pF on {} nets / {:.2} pF on {} nets |",
            d.wire_cap * 1e12,
            d.nets,
            c.wire_cap * 1e12,
            c.nets
        );
        let _ = writeln!(s, "\n## Simulation\n");
        let _ = writeln!(
            s,
            "| run | cycles | fetches | retired | results | golden |\n|---|---|---|---|---|---|"
        );
        let golden = workload::golden();
        let row = |s: &mut String, name: &str, r: &SimRun, retired: String| {
            let ok = if r.results == golden {
                "match"
            } else {
                "MISMATCH"
            };
            let _ = writeln!(
                s,
                "| {name} | {} | {} | {retired} | {:08x?} | {ok} |",
                r.cycles, r.fetches, r.results
            );
        };
        row(&mut s, "RTL", &self.rtl, self.rtl.retired.to_string());
        for (name, gate, _) in &self.runs {
            row(&mut s, &format!("gate-level, {name}"), gate, "(RTL)".into());
        }
        let _ = writeln!(
            s,
            "\nGolden: {golden:08x?} (recant_workloads::crc32::checksum of {:?}).",
            inputs::INPUTS.map(|i| String::from_utf8_lossy(i).into_owned())
        );
        let _ = writeln!(s, "SDF adapted for Icarus: {}.", self.sdf_edits);
        for (msg, n) in &self.sdf_errors {
            let _ = writeln!(s, "Icarus SDF messages: {n} x \"{msg}\".");
        }
        for (name, _, run) in &self.runs {
            self.power_section(&mut s, name, run);
        }
        s
    }

    /// The caveats that travel with the numbers.
    fn caveats(&self, s: &mut String) {
        let _ = writeln!(s, "## Caveats\n");
        if let Some((name, _, run)) = self.runs.first() {
            let p = &run.power;
            let (clock, seq) = (
                p.group("Clock").unwrap_or_default(),
                p.group("Sequential").unwrap_or_default(),
            );
            let t = p.total.total;
            let _ = writeln!(
                s,
                "- No clock gating: all {} flops are clocked every cycle. In the {name} run the clock group plus the flops' internal power is {:.1} % of the total ({:.0} + {:.0} of {:.0} µW); with the whole Sequential group it is {:.1} %. This baseline overstates the energy of a clock-gated CMOS core.",
                self.flops,
                (clock.total + seq.internal) / t * 100.0,
                clock.total * 1e6,
                seq.internal * 1e6,
                t * 1e6,
                (clock.total + seq.total) / t * 100.0,
            );
        }
        let _ = writeln!(
            s,
            "- Clock-tree synthesis inserted {} dummy loads (OpenROAD default); they add clock power.",
            self.dummy_loads
        );
        let _ = writeln!(
            s,
            "- OpenROAD uses the host's Tcl and OpenGL libraries, which scripts/baseline/setup.sh does not pin (it checks that they resolve)."
        );
        let _ = writeln!(
            s,
            "- Icarus cannot attach every SDF interconnect delay (top-level port nets); up to {:.0} % of the {} INTERCONNECT entries may miss, and state-dependent (COND) delays are reduced to one per arc.\n",
            crate::sim::MAX_INTERCONNECT_MISSES * 100.0,
            self.interconnects
        );
    }

    fn power_section(&self, s: &mut String, name: &str, run: &Run) {
        let p = &run.power;
        let _ = writeln!(s, "\n## Power and energy, activity: gate-level {name}\n");
        let _ = writeln!(
            s,
            "| group | internal (µW) | switching (µW) | leakage (µW) | total (µW) | energy/run (nJ) |"
        );
        let _ = writeln!(s, "|---|---|---|---|---|---|");
        let t = run.seconds();
        for (g, r) in p
            .groups
            .iter()
            .chain([("Total".to_string(), p.total)].iter())
        {
            let _ = writeln!(
                s,
                "| {g} | {:.2} | {:.2} | {:.4} | {:.2} | {:.3} |",
                r.internal * 1e6,
                r.switching * 1e6,
                r.leakage * 1e6,
                r.total * 1e6,
                r.total * t * 1e9
            );
        }
        let tg = &run.toggles;
        let _ = writeln!(s, "\n| quantity | value |\n|---|---|");
        let _ = writeln!(
            s,
            "| window | {:.3} µs ({:.1} periods; {} cycles counted) |",
            t * 1e6,
            run.periods(),
            run.cycles
        );
        let _ = writeln!(s, "| energy per run | {:.3} nJ |", run.energy() * 1e9);
        let _ = writeln!(
            s,
            "| energy per instruction | {:.2} pJ ({} retired) |",
            run.per_instruction() * 1e12,
            run.retired
        );
        let _ = writeln!(
            s,
            "| energy per cycle | {:.2} pJ |",
            run.energy() / run.periods() * 1e12
        );
        let _ = writeln!(
            s,
            "| groups vs total, worst relative error | {:.1e} |",
            p.reconcile_error()
        );
        let _ = writeln!(
            s,
            "| data nets / toggles | {} / {} |",
            tg.data_nets, tg.data_toggles
        );
        let _ = writeln!(
            s,
            "| toggle density D (data nets) | {:.5} per net per cycle |",
            tg.data_density(run.periods())
        );
        let _ = writeln!(s, "| α_CMOS = D/2 (data nets) | {:.5} |", run.alpha());
        let _ = writeln!(
            s,
            "| clock nets / toggles | {} / {} |",
            tg.clock_nets, tg.clock_toggles
        );
        let _ = writeln!(
            s,
            "| toggle density, all nets | {:.5} |",
            tg.all_density(run.periods())
        );
        let h = HandEstimate::new(run, self.flops, &self.rc);
        let _ = writeln!(
            s,
            "| hand estimate (informational; no clock-buffer internal energy): data + flops + clock | {:.0} + {:.0} + {:.0} = {:.0} µW ({:.2} x report) |",
            h.data * 1e6,
            h.flops * 1e6,
            h.clock * 1e6,
            h.total() * 1e6,
            h.total() / p.total.total
        );
    }
}
