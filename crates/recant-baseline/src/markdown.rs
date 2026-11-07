//! The flow's results as Markdown: caveats, the gated-versus-ungated
//! comparison, the implementation and simulation tables, and the power
//! table of every run.

use crate::design::{self, Gating};
use crate::energy::{HandEstimate, Run};
use crate::netlist::Gate;
use crate::sim::SimRun;
use crate::summary::{DesignSummary, Summary, WorkloadRuns};
use crate::{design::ICG_MIN_FLOPS, suite, workload};
use std::fmt::Write as _;

/// The share of the total in the Clock group (clock buffers, inverters and
/// nets, and the clock gates), and in the Clock group plus the Sequential
/// group's internal power. The second is an upper bound on the clocking
/// share, not a clock share: the flops' internal power includes their
/// clock pins and also their data pins.
pub fn clock_shares(run: &Run) -> (f64, f64) {
    let p = &run.power;
    // a missing group is a failed check (summary.rs)
    let clock = p.group("Clock").unwrap_or_default().total;
    let seq = p.group("Sequential").unwrap_or_default().internal;
    let t = p.total.total;
    (clock / t, (clock + seq) / t)
}

impl Summary {
    /// The results as Markdown.
    pub fn markdown(&self) -> String {
        let mut s = String::new();
        self.caveats(&mut s);
        self.comparison(&mut s);
        self.implementation(&mut s);
        self.simulation(&mut s);
        self.model_sections(&mut s);
        crate::sample_report::sections(&mut s, self);
        crate::glitch::section(&mut s, self);
        for d in &self.designs {
            gate_section(&mut s, d);
        }
        for d in &self.designs {
            for wr in &d.runs {
                for r in &wr.gate {
                    let title = format!(
                        "{}, {}, gate-level {}",
                        suite::NAMES[wr.workload],
                        d.gating.name(),
                        r.name
                    );
                    power_section(&mut s, &title, d, &r.run);
                }
            }
        }
        s
    }

    fn design(&self, g: Gating) -> Option<&DesignSummary> {
        self.designs.iter().find(|d| d.gating == g)
    }

    /// The caveats that travel with the numbers.
    fn caveats(&self, s: &mut String) {
        let _ = writeln!(s, "## Caveats\n");
        for d in &self.designs {
            let c = &d.clock;
            let sdf = d.runs.first().and_then(|wr| wr.get("sdf"));
            let share = sdf.map(|r| {
                let (_, with_flops) = clock_shares(&r.run);
                format!(
                    " In the {} sdf run the Clock group plus the Sequential internal power is {:.1} % of the total.",
                    suite::NAMES[d.runs[0].workload],
                    with_flops * 100.0
                )
            });
            match d.gating {
                Gating::Ungated => {
                    let _ = writeln!(
                        s,
                        "- `ungated`: all {} flops are clocked every cycle.{} It overstates the energy of a clock-gated CMOS core.",
                        c.flops,
                        share.unwrap_or_default()
                    );
                }
                Gating::Gated => {
                    let always: Vec<&Gate> = c
                        .per_gate
                        .iter()
                        .filter(|g| {
                            d.runs
                                .iter()
                                .all(|wr| duty(wr, g).is_some_and(|x| x >= 0.99))
                        })
                        .collect();
                    let _ = writeln!(
                        s,
                        "- `gated`: {} of the {} gates ({} flops) are enabled in at least 99 % of the cycles of every workload, so they save nothing, and clock-tree synthesis built a subtree under every gate; the gated clock power is pessimistic (no enable restructuring, no CTS tuning). Duty per gate: \"Clock gates\" below.",
                        always.len(),
                        c.per_gate.len(),
                        always.iter().map(|g| g.flops).sum::<u64>()
                    );
                    let _ = writeln!(
                        s,
                        "- `gated`: {} of {} flops ({:.1} %) are behind {} clock gates (yosys `clockgate` on the RTL's own enables, groups of at least {ICG_MIN_FLOPS} flops); the other {} run on the free clock. No gating beyond the RTL's register enables (no idle-unit or operand gating).{}",
                        c.gated_flops,
                        c.flops,
                        c.gated_flops as f64 / c.flops as f64 * 100.0,
                        c.per_gate.len(),
                        c.flops - c.gated_flops,
                        share.unwrap_or_default()
                    );
                }
            }
            let _ = writeln!(
                s,
                "- `{}`: clock-tree synthesis inserted {} dummy loads (OpenROAD default); they add clock power.",
                d.gating.name(),
                d.dummy_loads
            );
        }
        let _ = writeln!(
            s,
            "- The workloads range from {} to {} RTL cycles (\"Every workload\" below); energy per instruction depends on each one's instruction mix. Only those of at most {} cycles were simulated at gate level.",
            self.rtl.iter().map(|(_, r)| r.cycles).min().unwrap_or(0),
            self.rtl.iter().map(|(_, r)| r.cycles).max().unwrap_or(0),
            crate::mix::GATE_MAX_CYCLES,
        );
        let _ = writeln!(
            s,
            "- The modeled figures come from the instruction-level model fitted to the measured workloads. Its held-out error is a statistic of the measured workloads, not a bound on the modeled ones; a modeled workload whose class shares lie outside the measured range is marked EXTRAPOLATED. No α_CMOS is given for them: only a gate-level run gives switching activity."
        );
        let _ = writeln!(
            s,
            "- The Clock group is OpenSTA's: cells whose outputs are clock nets (buffers, inverters and, by OpenSTA's grouping rule, the clock gates; not checked per instance). The Sequential internal power holds the flops' clock pins and their data pins, so the second share column is an upper bound on clocking, not a clock share."
        );
        let _ = writeln!(
            s,
            "- The hand estimate (power tables) assumes every flop is clocked every cycle; it is given for `ungated` only."
        );
        let _ = writeln!(
            s,
            "- OpenROAD uses the host's Tcl and OpenGL libraries, which scripts/baseline/setup.sh does not pin (it checks that they resolve)."
        );
        let _ = writeln!(
            s,
            "- Icarus cannot attach every SDF interconnect delay (top-level port nets); up to {:.0} % of the INTERCONNECT entries may miss, and state-dependent (COND) delays are reduced to one per arc.\n",
            crate::sdf::MAX_INTERCONNECT_MISSES * 100.0,
        );
    }

    /// Every workload on every design, timed (sdf) activity.
    fn comparison(&self, s: &mut String) {
        let _ = writeln!(
            s,
            "## Gated vs ungated, activity: gate-level sdf\n\n| workload | design | cycles | retired | power (µW) | energy/run (nJ) | energy/instr (pJ) | energy/cycle (pJ) | α_CMOS | Clock group share | Clock group + Sequential internal share | energy vs ungated |\n|---|---|---|---|---|---|---|---|---|---|---|---|"
        );
        for &(w, _) in &self.rtl {
            let base = self
                .design(Gating::Ungated)
                .and_then(|d| d.runs.iter().find(|r| r.workload == w))
                .and_then(|r| r.get("sdf"))
                .map(|r| r.run.energy());
            for d in &self.designs {
                let Some(r) = d
                    .runs
                    .iter()
                    .find(|r| r.workload == w)
                    .and_then(|r| r.get("sdf"))
                else {
                    continue;
                };
                let run = &r.run;
                let (clock, with_flops) = clock_shares(run);
                let ratio = base.map_or("-".to_string(), |b| format!("{:.3}", run.energy() / b));
                let _ = writeln!(
                    s,
                    "| {} | {} | {} | {} | {:.1} | {:.3} | {:.2} | {:.3} | {:.5} | {:.1} % | {:.1} % | {ratio} |",
                    suite::NAMES[w],
                    d.gating.name(),
                    run.cycles,
                    run.retired,
                    run.power.total.total * 1e6,
                    run.energy() * 1e9,
                    run.per_instruction() * 1e12,
                    run.energy() / run.periods() * 1e12,
                    run.alpha(),
                    clock * 100.0,
                    with_flops * 100.0,
                );
            }
        }
        s.push('\n');
    }

    fn implementation(&self, s: &mut String) {
        let period = f64::from(design::PERIOD_PS);
        let names: Vec<&str> = self.designs.iter().map(|d| d.gating.name()).collect();
        let _ = writeln!(
            s,
            "## Implementation\n\nClock target {period} ps ({:.0} MHz).\n\n| item | {} |\n|---|{}",
            1e6 / period,
            names.join(" | "),
            "---|".repeat(names.len())
        );
        let row = |s: &mut String, item: &str, f: &dyn Fn(&DesignSummary) -> String| {
            let cols: Vec<String> = self.designs.iter().map(f).collect();
            let _ = writeln!(s, "| {item} | {} |", cols.join(" | "));
        };
        row(s, "synthesized cells / area", &|d| {
            format!("{} / {:.1} µm²", d.synth.0, d.synth.1)
        });
        row(s, "post-route cell area / utilization", &|d| {
            format!("{:.0} µm² / {:.0} %", d.area.0, d.area.1)
        });
        row(s, "flops", &|d| d.clock.flops.to_string());
        row(s, "flops behind clock gates", &|d| {
            format!(
                "{} ({:.1} %)",
                d.clock.gated_flops,
                d.clock.gated_flops as f64 / d.clock.flops as f64 * 100.0
            )
        });
        row(s, "clock gates (ICG cells)", &|d| d.clock.gates.to_string());
        row(
            s,
            "clock-driven nets that reach no flop (counted as data)",
            &|d| d.clock.off_path.len().to_string(),
        );
        let mut types: Vec<&str> = Vec::new();
        for d in &self.designs {
            for (t, ..) in &d.cells {
                if !types.contains(&t.as_str()) {
                    types.push(t);
                }
            }
        }
        for t in types {
            row(s, &format!("cells: {t}"), &|d| {
                d.cells
                    .iter()
                    .find(|(n, ..)| n == t)
                    .map_or("0".into(), |(_, n, a)| format!("{n} ({a:.2} µm²)"))
            });
        }
        row(s, "worst setup / hold slack", &|d| {
            format!("{:.1} / {:.1} ps", d.slack.setup, d.slack.hold)
        });
        row(s, "total negative slack", &|d| {
            format!("{:.1} ps", d.slack.tns)
        });
        row(s, "timing", &|d| {
            (if d.slack.met() { "met" } else { "NOT met" }).into()
        });
        row(s, "DRC violations after routing", &|d| d.drc.to_string());
        row(s, "clock nets / wire cap", &|d| {
            format!("{} / {:.2} pF", d.rc.clock.nets, d.rc.clock.wire_cap * 1e12)
        });
        row(s, "data nets / wire cap", &|d| {
            format!("{} / {:.1} pF", d.rc.data.nets, d.rc.data.wire_cap * 1e12)
        });
        row(s, "SDF adapted for Icarus", &|d| d.sdf_edits.clone());
        row(s, "SDF INTERCONNECT entries", &|d| {
            d.interconnects.to_string()
        });
    }

    fn simulation(&self, s: &mut String) {
        let _ = writeln!(
            s,
            "\n## Simulation\n\n| workload | run | cycles | fetches | retired | results | golden |\n|---|---|---|---|---|---|---|"
        );
        for (w, rtl) in &self.rtl {
            let golden = workload::golden(*w);
            let row = |s: &mut String, name: &str, r: &SimRun, retired: String| {
                let ok = if r.results == golden {
                    "match"
                } else {
                    "MISMATCH"
                };
                let _ = writeln!(
                    s,
                    "| {} | {name} | {} | {} | {retired} | {} words | {ok} |",
                    suite::NAMES[*w],
                    r.cycles,
                    r.fetches,
                    r.results.len()
                );
            };
            row(s, "RTL", rtl, rtl.retired.to_string());
            for d in &self.designs {
                for wr in d.runs.iter().filter(|r| r.workload == *w) {
                    for r in &wr.gate {
                        let name = format!("{}, gate-level {}", d.gating.name(), r.name);
                        row(s, &name, &r.sim, "(RTL)".into());
                    }
                }
            }
        }
        let _ = writeln!(
            s,
            "\nGolden: the workload suite (firmware/src/suite.rs) run on the host over the recant-workloads crate; each workload's inputs are documented with it in firmware/src/suite/. Gate-level rows exist for the workloads short enough for gate-level simulation (at most {} cycles in RTL); the others are sampled (\"Sampled workloads\"), or modeled (\"Instruction-level model\") when no window ran.",
            crate::mix::GATE_MAX_CYCLES
        );
        for d in &self.designs {
            for wr in &d.runs {
                for r in &wr.gate {
                    for (msg, n) in &r.messages {
                        let _ = writeln!(
                            s,
                            "Icarus messages, {} {} {}: {n} x \"{msg}\".",
                            d.gating.name(),
                            suite::NAMES[wr.workload],
                            r.name
                        );
                    }
                }
            }
        }
    }
}

/// The share of cycles gate `g` passes the clock in the timed run of
/// `wr`: its gated clock's toggles over two per period.
fn duty(wr: &WorkloadRuns, g: &Gate) -> Option<f64> {
    run_duty(&wr.get("sdf")?.run, g)
}

/// The duty of gate `g` in run `r`: its gated clock's toggles over two
/// per period.
fn run_duty(r: &Run, g: &Gate) -> Option<f64> {
    let t = *r.toggles.clock_by_net.get(&g.gclk)?;
    Some(t as f64 / (2.0 * r.periods()))
}

/// Each clock gate of a design: flops behind it and its duty per workload,
/// full timed runs first, then the sampled estimates.
fn gate_section(s: &mut String, d: &DesignSummary) {
    if d.clock.per_gate.is_empty() {
        return;
    }
    let mut cols: Vec<(String, &Run)> = d
        .runs
        .iter()
        .filter_map(|wr| Some((suite::NAMES[wr.workload].to_string(), &wr.get("sdf")?.run)))
        .collect();
    for x in &d.sampled {
        if let Some(e) = &x.estimate {
            cols.push((format!("{} (sampled)", suite::NAMES[x.workload]), e));
        }
    }
    let names: Vec<&str> = cols.iter().map(|(n, _)| n.as_str()).collect();
    let _ = writeln!(
        s,
        "\n## Clock gates: {}\n\nDuty: the share of cycles the gate passes the clock (its gated clock's toggles over two per period, timed run; sampled: the stratum-weighted windows).\n\n| gate | gated clock | flops | duty: {} |\n|---|---|---|{}",
        d.gating.name(),
        names.join(" | "),
        "---|".repeat(names.len())
    );
    for g in &d.clock.per_gate {
        let duties: Vec<String> = cols
            .iter()
            .map(|(_, r)| run_duty(r, g).map_or("-".into(), |x| format!("{:.1} %", x * 100.0)))
            .collect();
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} |",
            g.name,
            g.gclk,
            g.flops,
            duties.join(" | ")
        );
    }
}

fn power_section(s: &mut String, title: &str, d: &DesignSummary, run: &Run) {
    let p = &run.power;
    let _ = writeln!(s, "\n## Power and energy: {title}\n");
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
        "| energy per cycle | {:.3} pJ |",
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
        "| clock nets / toggles | {} / {} ({:.3} per net per cycle) |",
        tg.clock_nets,
        tg.clock_toggles,
        tg.clock_toggles as f64 / (tg.clock_nets as f64 * run.periods())
    );
    let _ = writeln!(
        s,
        "| toggle density, all nets | {:.5} |",
        tg.all_density(run.periods())
    );
    if d.gating == Gating::Ungated {
        let h = HandEstimate::new(run, d.clock.flops, &d.rc);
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
