//! The power step's outputs (#276). For one gate-level run, OpenSTA's
//! power report on the run's VCD ([`POWER`]) and the toggle counts of the
//! same VCD ([`TOGGLES`]), each stamped with the netlist key
//! ([`crate::provenance`]) of the netlist the run simulated; the VCD is
//! deleted once both are written (a timed VCD of a full run is gigabytes).
//! The report step reads a run back through [`read`], which refuses a
//! log, report or toggle file made on another netlist.

use crate::design::Gating;
use crate::flow::{Flow, mkdir, write};
use crate::netlist::ClockTree;
use crate::reports::Power;
use crate::vcd::Toggles;
use crate::{pnr, provenance, vcd};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The power report, in the run's power directory.
pub const POWER: &str = "power.rpt";
/// The toggle counts of the run's VCD, in its power directory.
pub const TOGGLES: &str = "toggles.txt";

/// What the power step needs of design `g`, read once per step: the
/// clock network of its netlist (the toggle counts' clock nets) and its
/// netlist key.
pub struct Design {
    /// The design option.
    pub gating: Gating,
    /// The clock network of the routed netlist.
    pub clock: ClockTree,
    /// [`provenance::current`] of the design.
    pub key: u64,
}

impl Design {
    /// Read design `g` of `flow`.
    pub fn read(flow: &Flow, g: Gating) -> Result<Self, String> {
        let netlist = flow.design_dir(g, "pnr").join(pnr::files::NETLIST);
        let text =
            std::fs::read_to_string(&netlist).map_err(|e| format!("{}: {e}", netlist.display()))?;
        Ok(Design {
            gating: g,
            clock: ClockTree::trace(&text)?,
            key: provenance::current(flow, g)?,
        })
    }
}

impl Flow {
    /// The power analysis of the run whose output is `log` and `vcd`, in
    /// `dir`: refused unless the run simulated design `d`'s current
    /// netlist; then the stamped report and toggle counts, and the VCD
    /// deleted. Neither output of an earlier analysis stays: both are
    /// removed first and written only when both are made. A run whose
    /// VCD is gone is done when both outputs read back on the current
    /// netlist ([`read`]); otherwise it is an error.
    pub(crate) fn power_of(
        &self,
        d: &Design,
        (log, vcd): (&Path, &Path),
        dir: &Path,
    ) -> Result<(), String> {
        if !vcd.exists() {
            return read(log, dir, d.key).map(|_| ()).map_err(|e| {
                format!(
                    "{}: no such file, and no power analysis of it on the current netlist ({e}): run the simulation again",
                    vcd.display()
                )
            });
        }
        let text = std::fs::read_to_string(log).map_err(|e| format!("{}: {e}", log.display()))?;
        provenance::check(log, &text, d.key)?;
        let dir = mkdir(dir)?;
        for name in [POWER, TOGGLES] {
            match std::fs::remove_file(dir.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", dir.join(name).display()));
                }
                _ => {}
            }
        }
        let libs = self.libs();
        let refs: Vec<&Path> = libs.iter().map(PathBuf::as_path).collect();
        write(
            &dir.join("power.tcl"),
            &pnr::power_script(&self.design_dir(d.gating, "pnr"), &refs, vcd, &dir),
        )?;
        let mut c = self.tools.openroad();
        c.arg("power.tcl").current_dir(&dir);
        crate::flow::run(c, &dir.join("power.log"))?;
        let report = dir.join(POWER);
        let power =
            std::fs::read_to_string(&report).map_err(|e| format!("{}: {e}", report.display()))?;
        Power::parse(&power).map_err(|e| format!("{}: {e}", report.display()))?;
        let file = std::fs::File::open(vcd).map_err(|e| format!("{}: {e}", vcd.display()))?;
        let toggles = vcd::count(std::io::BufReader::new(file), &["tb", "dut"], &|n| {
            d.clock.is_clock(n)
        })
        .map_err(|e| format!("{}: {e}", vcd.display()))?;
        // OpenSTA's unstamped report is refused until both are written
        let stamp = provenance::line(d.key);
        write(
            &dir.join(TOGGLES),
            &format!("{stamp}\n{}", toggles_text(&toggles)),
        )?;
        write(&report, &format!("{stamp}\n{power}"))?;
        std::fs::remove_file(vcd).map_err(|e| format!("{}: {e}", vcd.display()))
    }
}

/// The toggle counts as text, one quantity per line (each clock net's
/// count as `clock NAME N`, by name); [`parse_toggles`] reads it back.
pub fn toggles_text(t: &Toggles) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "data_nets {}", t.data_nets);
    let _ = writeln!(s, "data_toggles {}", t.data_toggles);
    let _ = writeln!(s, "clock_nets {}", t.clock_nets);
    let _ = writeln!(s, "clock_toggles {}", t.clock_toggles);
    let _ = writeln!(s, "time {} {}", t.time.0, t.time.1);
    let _ = writeln!(s, "timescale_s {:?}", t.timescale_s);
    let mut nets: Vec<_> = t.clock_by_net.iter().collect();
    nets.sort();
    for (n, c) in nets {
        let _ = writeln!(s, "clock {n} {c}");
    }
    s
}

/// The toggle counts of a [`toggles_text`]; the [`provenance`] line is
/// skipped, and every quantity must be present.
pub fn parse_toggles(text: &str) -> Result<Toggles, String> {
    let mut t = Toggles::default();
    let mut seen = Vec::new();
    for l in text.lines().filter(|l| !l.starts_with(provenance::WORD)) {
        let f: Vec<&str> = l.split_whitespace().collect();
        let num = |i: usize| -> Result<u64, String> {
            f.get(i)
                .and_then(|x| x.parse().ok())
                .ok_or(format!("toggles line {l:?}"))
        };
        match f.first().copied() {
            Some("data_nets") => t.data_nets = num(1)?,
            Some("data_toggles") => t.data_toggles = num(1)?,
            Some("clock_nets") => t.clock_nets = num(1)?,
            Some("clock_toggles") => t.clock_toggles = num(1)?,
            Some("time") => t.time = (num(1)?, num(2)?),
            Some("timescale_s") => {
                t.timescale_s = f
                    .get(1)
                    .and_then(|x| x.parse().ok())
                    .ok_or(format!("toggles line {l:?}"))?;
            }
            Some("clock") => {
                let name = f.get(1).ok_or(format!("toggles line {l:?}"))?;
                t.clock_by_net.insert((*name).to_string(), num(2)?);
                continue;
            }
            _ => return Err(format!("toggles line {l:?}")),
        }
        seen.push(f[0]);
    }
    for q in [
        "data_nets",
        "data_toggles",
        "clock_nets",
        "clock_toggles",
        "time",
        "timescale_s",
    ] {
        if !seen.contains(&q) {
            return Err(format!("toggles: no {q}"));
        }
    }
    Ok(t)
}

/// One run read back: its log, power report and toggle counts, each
/// [`provenance::check`]ed against `current` (the design's netlist key).
pub fn read(log: &Path, dir: &Path, current: u64) -> Result<(String, Power, Toggles), String> {
    let get = |p: &Path| -> Result<String, String> {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        provenance::check(p, &text, current)?;
        Ok(text)
    };
    let text = get(log)?;
    let power = Power::parse(&get(&dir.join(POWER))?)
        .map_err(|e| format!("{}: {e}", dir.join(POWER).display()))?;
    let toggles = parse_toggles(&get(&dir.join(TOGGLES))?)
        .map_err(|e| format!("{}: {e}", dir.join(TOGGLES).display()))?;
    Ok((text, power, toggles))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key of the post-route gated netlist and SDF the #276 run
    /// measured on (slice 3's place and route), as the flow stamped it in
    /// the fixture (checked below).
    const MEASURED: u64 = 0x1c82_7165_5b40_10d9;
    /// Another key: that of slice 2's post-route ungated netlist and SDF
    /// (computed with [`provenance::key`]'s FNV-1a outside the tests; the
    /// netlist is too large to commit), so any key but [`MEASURED`].
    const OTHER: u64 = 0x93d4_d34c_6de5_a318;

    /// ekf_q16's window 0 of the #276 run, timed and zero-delay: the logs
    /// (without the timed log's `SDF` lines), and the power reports and
    /// toggle counts the power step wrote.
    fn window() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/netlist_window")
    }

    fn read_run(name: &str, current: u64) -> Result<(String, Power, Toggles), String> {
        let dir = window();
        read(
            &dir.join(format!("window_{name}.log")),
            &dir.join(name),
            current,
        )
    }

    #[test]
    fn a_run_of_another_netlist_is_refused() {
        for name in ["sdf", "zero"] {
            let stamped = std::fs::read_to_string(window().join(name).join(POWER)).unwrap();
            assert_eq!(provenance::of(&stamped), Some(MEASURED));
            let (_, power, toggles) = read_run(name, MEASURED).unwrap();
            assert!(power.total.total > 0.0 && toggles.data_toggles > 0);
            let e = read_run(name, OTHER).unwrap_err();
            assert!(
                e.contains("made on netlist 1c8271655b4010d9")
                    && e.contains("hash to 93d4d34c6de5a318"),
                "{e}"
            );
        }
        // a power report made before #276 carries no key
        let old = include_str!("../tests/data/power_sdf.rpt");
        let e = provenance::check(Path::new("power_sdf.rpt"), old, MEASURED).unwrap_err();
        assert!(e.contains("carries no NETLIST hash line"), "{e}");
    }

    #[test]
    fn toggle_counts_read_back_as_written() {
        let text = std::fs::read_to_string(window().join("sdf").join(TOGGLES)).unwrap();
        let t = parse_toggles(&text).unwrap();
        assert!(!t.clock_by_net.is_empty());
        let body: String = text.lines().skip(1).map(|l| format!("{l}\n")).collect();
        assert_eq!(toggles_text(&t), body);
        // a missing quantity is an error, not a zero
        let short: String = body
            .lines()
            .filter(|l| !l.starts_with("data_nets"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert!(parse_toggles(&short).is_err());
    }
}
