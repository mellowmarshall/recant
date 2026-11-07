//! The register-file row runs of issue #20 ([`crate::lal2_rf`]) at the 1
//! and 10 MHz picks of #290 with the median wire, at the prefix slice's
//! conditions ([`CONDS`]), and their report.

use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_run::{self as cr, Job, Outcome};
use crate::lal2_prefix::{PICKS, Pick};
use crate::lal2_prefix_report::CONDS;
use crate::lal2_rf::{self as rf, BITS, Ops, READS, WRITES};
use crate::lal2_ring::STAGES;
use crate::lal2_wire::Quantile;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_runs::Log;

/// The picks the row runs at: 1 and 10 MHz (SRAM).
pub fn picks() -> Vec<Pick> {
    PICKS
        .iter()
        .copied()
        .filter(|p| p.flavor == Flavor::Sram)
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
        for c in CONDS {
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
                wiring: Some(cr::wiring(WIRE)?),
            });
            what.push((*p, c));
        }
    }
    let runs = cr::run_jobs(tools, cache, Flavor::Sram, &jobs, log)?;
    Ok(runs
        .into_iter()
        .map(|(i, o)| Run {
            pick: what[i].0,
            cond: what[i].1,
            o,
        })
        .collect())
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
    let mut s = format!(
        "### Register-file row\n\n{BITS} bits, each a retention ring of {STAGES} stages with the shared link-swap write port and a gate-coupled read \
(a latch-pair read stage of level {}: the ring node S_0 gates its forward T-gates, which pass a gated φ1 onto the bit line; its reverse gate reads the ring's S_2 on a gated φ3). {} cycles: writes in cycles {} (each a swap: both values in the row), \
reads in cycles {:?}; every ring node, port and bit line is checked in every cycle from cycle 1, the read node during each read. \
Energies are per row of {BITS} bits (per bit: divide by {BITS}); write and read are above the hold energy over the cycles they touch. \
Wire: the {} stage wire on every ring stage and bit line.\n\n",
        rf::READ_PH,
        rf::CYCLES,
        WRITES
            .iter()
            .map(|w| w.0.to_string())
            .collect::<Vec<_>>()
            .join(" and "),
        READS,
        WIRE.name()
    );
    s += "| clock | pick | condition | functional | worst ring stage used | read node used | worst bit line used | hold (aJ/bit/cycle) | write (aJ/row) | read (aJ/row) |\n|---|---|---|---|---|---|---|---|---|---|\n";
    for r in runs {
        let x = Ops::of(&r.o);
        let (rs, ru) = worst(&r.o, "r");
        let node =
            r.o.unit(&rf::stage(0, rf::READ_STAGE))
                .map_or(0.0, |u| u.used());
        let (_, bu) = worst(&r.o, "bl");
        s += &format!(
            "| {} MHz | {} {:.2} V | {} | {} | {ru:.3} ({rs}) | {node:.3} | {bu:.3} | {} | {} / {} | {} / {} |\n",
            r.pick.hz / 1e6,
            r.pick.flavor.lib(),
            r.pick.vdd,
            r.cond.label(),
            if r.o.functional() { "yes" } else { "NO" },
            aj(x.hold_bit),
            aj(x.write[0]),
            aj(x.write[1]),
            aj(x.read[0]),
            aj(x.read[1]),
        );
    }
    s
}

/// The runs planned: every pick at every condition.
pub fn planned() -> usize {
    picks().len() * CONDS.len()
}

/// The runs that failed a check.
pub fn failures(runs: &[Run]) -> usize {
    runs.iter().filter(|r| !r.o.functional()).count()
}
