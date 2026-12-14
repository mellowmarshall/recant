//! The register-file row runs of issue #20 ([`crate::lal2_rf`]) at the
//! three picks of #290 with the median wire, at the prefix slice's
//! conditions ([`DATAPATH_CONDS`]), and their report.

use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_jobs::{self as cj, Job};
use crate::lal2_chain_run::Outcome;
use crate::lal2_prefix::{PICKS, Pick};
use crate::lal2_prefix_report::DATAPATH_CONDS;
use crate::lal2_rf::{self as rf, BITS, GROUPS, Ops, READS, WRITES};
use crate::lal2_ring::STAGES;
use crate::lal2_wire::Quantile;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_runs::Log;

/// The picks the row runs at: every pick that holds with [`WIRE`].
pub fn picks() -> Vec<Pick> {
    PICKS
        .iter()
        .copied()
        .filter(|p| p.wires.contains(&WIRE))
        .collect()
}

/// The wire of the row's runs.
pub const WIRE: Quantile = Quantile::Median;

/// One finished run.
#[derive(Debug, Clone)]
pub struct Run {
    /// The pick.
    pub pick: Pick,
    /// The condition.
    pub cond: Cond,
    /// The outcome.
    pub o: Outcome,
}

/// Every row run.
pub fn run_all(tools: &Path, cache: &mut Cache, log: Log) -> Result<Vec<Run>, String> {
    let ps = picks();
    let chains: Vec<Chain> = ps
        .iter()
        .map(|p| rf::chain(&Timing::new(p.vdd, p.ramp)))
        .collect();
    for c in &chains {
        c.check()?;
    }
    let mut jobs = Vec::new();
    let mut what = Vec::new();
    for (p, chain) in ps.iter().zip(&chains) {
        for c in DATAPATH_CONDS {
            jobs.push(Job {
                key: format!(
                    "rf {} {} {} {} {:e} {}",
                    p.flavor.lib(),
                    c.corner,
                    c.temp,
                    p.vdd,
                    p.ramp,
                    WIRE.name()
                ),
                chain,
                cond: c,
                t: Timing::new(p.vdd, p.ramp),
                wiring: Some(cj::wiring(WIRE)?),
            });
            what.push((*p, c));
        }
    }
    let mut out = Vec::new();
    for f in Flavor::ALL {
        let idx: Vec<usize> = (0..jobs.len()).filter(|&i| what[i].0.flavor == f).collect();
        if idx.is_empty() {
            continue;
        }
        let mine: Vec<Job> = idx.iter().map(|&i| jobs[i].clone()).collect();
        for (i, o) in cj::run_jobs(tools, cache, f, &mine, log)? {
            let (pick, cond) = what[idx[i]];
            out.push(Run { pick, cond, o });
        }
    }
    let at = |r: &Run| {
        (
            PICKS.iter().position(|p| *p == r.pick),
            DATAPATH_CONDS.iter().position(|c| *c == r.cond),
        )
    };
    out.sort_by_key(at);
    Ok(out)
}

/// The worst unit of `o` among those whose name starts with `prefix`.
fn worst<'a>(o: &'a Outcome, prefix: &str) -> (&'a str, f64) {
    o.units
        .iter()
        .filter(|u| u.0.starts_with(prefix))
        .map(|u| (u.0.as_str(), u.1.used()))
        .fold(("", 0.0), |a, b| if b.1 > a.1 { b } else { a })
}

/// The report section.
pub fn render(runs: &[Run]) -> String {
    let aj = |x: f64| format!("{:.1}", x * 1e18);
    let ops: Vec<Ops> = runs.iter().map(|r| Ops::of(&r.o)).collect();
    let spread = ops
        .iter()
        .map(|x| {
            (x.write[0] - x.write[1])
                .abs()
                .max((x.read[0] - x.read[1]).abs())
        })
        .fold(0.0, f64::max);
    let mut s = format!(
        "### Register-file row\n\n{BITS} bits, each a retention ring of {STAGES} stages with the shared link-swap write port and a gate-coupled read \
(a latch-pair read stage of level {}: the ring node S_0 gates its forward T-gates, which pass a gated φ1 onto the bit line; its reverse gate reads the ring's S_2 on a gated φ3). \
{} cycles: writes in cycles {} (each a swap: both values in the row), reads in cycles {:?}; every ring node, port and bit line is checked in every cycle from cycle 1. \
Energies are per row of {BITS} bits and include every source: the clocks, the clamps, the gated read clocks, the write port's ideal controls and drivers, the supply. \
Write and read are the energy above the mean hold cycle over the cycles they touch, the mean of the {} writes and of the {} reads (they differ by at most {} aJ). \
The read-node column is the worst tracking of S_0 over the {BITS} bits in the read cycles and in the hold cycles. \
Wire: the {} stage wire on every ring stage and bit line.\n\n",
        rf::READ_PH,
        rf::CYCLES,
        WRITES
            .iter()
            .map(|w| w.0.to_string())
            .collect::<Vec<_>>()
            .join(" and "),
        READS,
        WRITES.len(),
        READS.len(),
        aj(spread),
        WIRE.name()
    );
    s += "| clock | pick | condition | functional | worst ring stage used | worst bit line used | read node track, read / hold cycles | hold (aJ/bit/cycle) | write (aJ/row) | read (aJ/row) |\n|---|---|---|---|---|---|---|---|---|---|\n";
    for (r, x) in runs.iter().zip(&ops) {
        let (rs, ru) = worst(&r.o, "r");
        let (_, bu) = worst(&r.o, "bl");
        let node = |k: usize| x.node.iter().map(|n| n[k]).fold(0.0, f64::max);
        let mean = |v: [f64; 2]| 0.5 * (v[0] + v[1]);
        s += &format!(
            "| {} MHz | {} {:.2} V | {} | {} | {ru:.3} ({rs}) | {bu:.3} | {:.4} / {:.4} | {} | {} | {} |\n",
            r.pick.hz / 1e6,
            r.pick.flavor.lib(),
            r.pick.vdd,
            r.cond.label(),
            if r.o.functional() { "yes" } else { "NO" },
            node(0),
            node(1),
            aj(x.hold_bit),
            aj(mean(x.write)),
            aj(mean(x.read)),
        );
    }
    s += &format!(
        "\nThe write and read energies split by where they go (aJ per row, above hold): {}.\n\n| clock | condition | operation | {} | sum |\n|---|---|---|{}---|\n",
        GROUPS.join(", "),
        GROUPS.join(" | "),
        "---|".repeat(GROUPS.len())
    );
    for (r, x) in runs.iter().zip(&ops) {
        for (op, g) in [("write", x.write_groups), ("read", x.read_groups)] {
            let cells: Vec<String> = g.iter().map(|&v| aj(v)).collect();
            s += &format!(
                "| {} MHz | {} | {op} | {} | {} |\n",
                r.pick.hz / 1e6,
                r.cond.label(),
                cells.join(" | "),
                aj(g.iter().sum())
            );
        }
    }
    s
}

/// The runs planned: every pick at every condition.
pub fn planned() -> usize {
    picks().len() * DATAPATH_CONDS.len()
}

/// The runs that failed a check.
pub fn failures(runs: &[Run]) -> usize {
    runs.iter().filter(|r| !r.o.functional()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_runs_at_every_pick_with_the_median_wire() {
        let hz: Vec<f64> = picks().iter().map(|p| p.hz).collect();
        assert_eq!(hz, [10e6, 1e6, 100e6]);
        assert_eq!(planned(), 12);
    }
}
