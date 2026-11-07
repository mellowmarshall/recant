//! Sampled runs in the summary (#272): each window of each sampled
//! workload read, checked against the RTL run, and combined into the
//! whole-run estimate ([`crate::sample`]); and their Markdown tables.

use crate::design::Gating;
use crate::energy::Run;
use crate::flow::{Flow, err_log};
use crate::reports::Power;
use crate::sample::{self, HashLine};
use crate::sim::{self, SimRun};
use crate::summary::{DesignSummary, Summary};
use crate::{suite, vcd, windows};
use std::fmt::Write as _;
use std::path::Path;

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// One measured window.
#[derive(Debug)]
pub struct WindowRun {
    /// The window's `HASH` line.
    pub hash: HashLine,
    /// Power and toggles of the window.
    pub run: Run,
    /// SDF, VPI and other error lines of the run, by message.
    pub messages: Vec<(String, usize)>,
}

/// The windows of one sampled workload on one design.
#[derive(Debug)]
pub struct SampledRuns {
    /// Index of [`suite::NAMES`].
    pub workload: usize,
    /// The RTL cycles the checkpoints were planned from ([`Flow::plan`]).
    pub planned: u64,
    /// The RTL run's `HASH` lines, one per checkpoint.
    pub rtl_hashes: Vec<HashLine>,
    /// The windows, in checkpoint order.
    pub windows: Vec<WindowRun>,
    /// The whole-run estimate ([`sample::estimate`]); `None` when the
    /// windows are not the schedule's.
    pub estimate: Option<Run>,
}

/// The sampled workloads of `flow` on design `g`, whose RTL runs are
/// `rtl`; a net is a clock net when `is_clock` accepts it.
pub fn read_all(
    flow: &Flow,
    g: Gating,
    rtl: &[(usize, SimRun)],
    is_clock: &dyn Fn(&str) -> bool,
) -> Result<Vec<SampledRuns>, String> {
    let mut out = Vec::new();
    for (w, n) in flow.sampled_workloads() {
        let Some((_, r)) = rtl.iter().find(|(x, _)| *x == w) else {
            continue;
        };
        let planned = flow.plan(w).map_or(0, |(c, _)| c);
        let rtl_hashes = HashLine::parse_all(&read(&flow.rtl_log(w))?)?;
        let mut windows = Vec::new();
        for k in 0..n {
            let dir = flow.window_dir(g, w, k);
            let log = dir.join(windows::LOG);
            let text = read(&log)?;
            let hash = match HashLine::parse_all(&text)?.as_slice() {
                [h] => h.clone(),
                l => return Err(format!("{}: {} HASH lines", log.display(), l.len())),
            };
            let power = Power::parse(&read(&dir.join("power").join("power.rpt"))?)?;
            let path = dir.join(windows::VCD);
            let file =
                std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let toggles = vcd::count(std::io::BufReader::new(file), &["tb", "dut"], is_clock)?;
            let messages = sim::sdf_messages(&(text + &read(&err_log(&log))?));
            windows.push(WindowRun {
                hash,
                run: Run {
                    power,
                    toggles,
                    cycles: sample::WINDOW_CYCLES,
                    retired: 0,
                },
                messages,
            });
        }
        let runs: Vec<Run> = windows.iter().map(|x| x.run.clone()).collect();
        out.push(SampledRuns {
            workload: w,
            planned,
            rtl_hashes,
            estimate: sample::estimate(&runs, r.cycles, r.retired),
            windows,
        });
    }
    Ok(out)
}

/// The checks that tie a sampled workload's windows to its RTL run and
/// the RTL run to the golden values: the RTL results equal `golden`; the
/// plan was made from this RTL run's cycles; the RTL run took every
/// scheduled checkpoint, each inside its stratum with warm-up and window;
/// and each window's hash line equals the RTL run's (`windows`: the
/// windows' lines, in order). `at` names the workload in the messages.
pub fn trajectory_failures(
    at: &str,
    rtl: &SimRun,
    golden: &[u32],
    (planned, rtl_hashes): (u64, &[HashLine]),
    windows: &[HashLine],
) -> Vec<String> {
    let mut f = Vec::new();
    if rtl.results != golden {
        f.push(format!(
            "{at}: RTL results {:08x?} != golden {golden:08x?}",
            rtl.results
        ));
    }
    if planned != rtl.cycles {
        f.push(format!(
            "{at}: checkpoints planned for {planned} cycles, the RTL run took {} (run the rtl step again)",
            rtl.cycles
        ));
    }
    let n = sample::windows(rtl.cycles);
    if rtl_hashes.len() as u64 != n || windows.len() as u64 != n {
        f.push(format!(
            "{at}: {} RTL checkpoints and {} windows, schedule {n}",
            rtl_hashes.len(),
            windows.len()
        ));
    }
    let mut stratum = 0;
    for (k, (&l, r)) in sample::strata(rtl.cycles, n)
        .iter()
        .zip(rtl_hashes)
        .enumerate()
    {
        if r.k != k as u64 || r.start < stratum || r.start + r.cycles > stratum + l {
            f.push(format!(
                "{at}: checkpoint {} at cycle {} ({} cycles) leaves stratum {k} [{stratum}, {})",
                r.k,
                r.start,
                r.cycles,
                stratum + l
            ));
        }
        stratum += l;
        match windows.get(k) {
            Some(g) if (g.k, g.cycles, g.fetches, g.hash) == (r.k, r.cycles, r.fetches, r.hash) => {
            }
            Some(g) => f.push(format!(
                "{at}: window {k} {} cycles {} fetches hash {:016x}, RTL {} {} {:016x}",
                g.cycles, g.fetches, g.hash, r.cycles, r.fetches, r.hash
            )),
            None => {}
        }
    }
    f
}

/// Every check of a sampled workload on design `d`: its trajectory
/// ([`trajectory_failures`]), and each window's power report, VCD span,
/// clock nets (`clock_nets` traced) and Icarus messages (`interconnects`
/// SDF entries).
pub fn failures(
    d: &DesignSummary,
    s: &SampledRuns,
    rtl: &SimRun,
    golden: &[u32],
    f: &mut Vec<String>,
) {
    let at = format!("{} {} sampled", d.gating.name(), suite::NAMES[s.workload]);
    let hashes: Vec<HashLine> = s.windows.iter().map(|w| w.hash.clone()).collect();
    f.extend(trajectory_failures(
        &at,
        rtl,
        golden,
        (s.planned, &s.rtl_hashes),
        &hashes,
    ));
    let nets = d.clock.nets.len() as u64;
    for (k, w) in s.windows.iter().enumerate() {
        let at = format!("{at} window {k}");
        let periods = w.run.periods();
        if (periods - sample::WINDOW_CYCLES as f64).abs() > 0.01 {
            f.push(format!(
                "{at}: VCD spans {periods:.3} periods, not {}",
                sample::WINDOW_CYCLES
            ));
        }
        if w.run.toggles.clock_nets != nets {
            f.push(format!(
                "{at}: {} clock nets in the VCD, {nets} traced",
                w.run.toggles.clock_nets
            ));
        }
        for g in ["Sequential", "Combinational", "Clock"] {
            if w.run.power.group(g).is_none() {
                f.push(format!("{at}: no {g} group in the power report"));
            }
        }
        let err = w.run.power.reconcile_error();
        if err > 1e-4 {
            f.push(format!(
                "{at}: power report does not reconcile: {err:.2e} relative"
            ));
        }
        for m in sim::sdf_rejects(&w.messages, d.interconnects) {
            f.push(format!("{at}: Icarus message not allowed: {m}"));
        }
    }
    if s.estimate.is_none() {
        f.push(format!("{at}: no estimate"));
    }
}

/// The sampled workloads' table, and the validation table of those that
/// also have a full timed run.
pub fn sections(s: &mut String, all: &Summary) {
    for d in &all.designs {
        if d.sampled.is_empty() {
            continue;
        }
        let _ = writeln!(
            s,
            "\n## Sampled workloads: {} (timed gate-level windows)\n\nUp to {} windows of {} cycles, each after {} warm-up cycles, one per equal stratum of the run, resumed from RTL checkpoints taken at a jump target; each window's bus transactions equal the RTL run's. Standard error: the spread of the windows' energy per cycle over √n (an approximation).\n\n| workload | windows | cycles | retired | energy/run (nJ) | energy/instr (pJ) | α_CMOS | std. error | sampled share |\n|---|---|---|---|---|---|---|---|---|",
            d.gating.name(),
            sample::WINDOWS,
            sample::WINDOW_CYCLES,
            sample::WARMUP_CYCLES,
        );
        for x in &d.sampled {
            let Some(e) = &x.estimate else { continue };
            let runs: Vec<Run> = x.windows.iter().map(|w| w.run.clone()).collect();
            let se =
                sample::relative_se(&runs).map_or("-".into(), |v| format!("{:.1} %", v * 100.0));
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {:.3} | {:.2} | {:.5} | {se} | {:.2} % |",
                suite::NAMES[x.workload],
                x.windows.len(),
                e.cycles,
                e.retired,
                e.energy() * 1e9,
                e.per_instruction() * 1e12,
                e.alpha(),
                (x.windows.len() as u64 * sample::WINDOW_CYCLES) as f64 / e.cycles as f64 * 100.0
            );
        }
        let validated: Vec<_> = d
            .sampled
            .iter()
            .filter_map(|x| {
                let full = d
                    .runs
                    .iter()
                    .find(|r| r.workload == x.workload)?
                    .get("sdf")?;
                Some((x.workload, &full.run, x.estimate.as_ref()?))
            })
            .collect();
        if validated.is_empty() {
            continue;
        }
        let _ = writeln!(
            s,
            "\n## Sampling validation: {} (sampled estimate vs full timed run)\n\n| workload | energy/run full (nJ) | sampled (nJ) | error | pJ/instr full | sampled | error | α_CMOS full | sampled | error |\n|---|---|---|---|---|---|---|---|---|---|",
            d.gating.name()
        );
        let pct = |a: f64, b: f64| format!("{:+.2} %", (a / b - 1.0) * 100.0);
        for (w, full, e) in validated {
            let _ = writeln!(
                s,
                "| {} | {:.3} | {:.3} | {} | {:.2} | {:.2} | {} | {:.5} | {:.5} | {} |",
                suite::NAMES[w],
                full.energy() * 1e9,
                e.energy() * 1e9,
                pct(e.energy(), full.energy()),
                full.per_instruction() * 1e12,
                e.per_instruction() * 1e12,
                pct(e.per_instruction(), full.per_instruction()),
                full.alpha(),
                e.alpha(),
                pct(e.alpha(), full.alpha()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// fft's RTL run and its 12 timed gate-level windows (the `DONE`,
    /// `RESULT`, `HASH` lines of the slice 4 run, #272).
    fn real() -> (SimRun, Vec<HashLine>, Vec<HashLine>, u64) {
        let rtl = include_str!("../tests/data/sampled_fft_rtl.log");
        let gate = include_str!("../tests/data/sampled_fft_windows.log");
        let r = SimRun::parse(rtl).unwrap();
        let cycles = r.cycles;
        (
            r,
            HashLine::parse_all(rtl).unwrap(),
            HashLine::parse_all(gate).unwrap(),
            cycles,
        )
    }

    #[test]
    fn real_windows_follow_the_rtl_run() {
        let (rtl, rh, gh, planned) = real();
        let golden = crate::workload::golden(crate::workload::index("fft").unwrap());
        assert_eq!(
            trajectory_failures("fft", &rtl, &golden, (planned, &rh), &gh),
            Vec::<String>::new()
        );
        // a wrong RTL result is caught although the windows match
        let mut bad = rtl.clone();
        bad.results[3] ^= 1;
        assert_eq!(
            trajectory_failures("fft", &bad, &golden, (planned, &rh), &gh).len(),
            1
        );
        // so is a window that left the RTL trajectory, a missing window,
        // and a plan made from other cycles
        let mut off = gh.clone();
        off[5].hash ^= 1;
        assert_eq!(
            trajectory_failures("fft", &rtl, &golden, (planned, &rh), &off).len(),
            1
        );
        assert!(!trajectory_failures("fft", &rtl, &golden, (planned, &rh), &gh[1..]).is_empty());
        assert_eq!(
            trajectory_failures("fft", &rtl, &golden, (planned + 1, &rh), &gh).len(),
            1
        );
    }
}
