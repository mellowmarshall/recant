//! The prefix bit-slice runs of issue #20 ([`crate::lal2_prefix`]) at the
//! picks of #290 with their wires, at TT 25 °C and the two corners that
//! bind the pick rule (SS −40 °C and SS 125 °C), and their report: energy
//! per operation per clock, the margins per stage.

use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_run::{self as cr, Job, Outcome};
use crate::lal2_prefix::{self as px, COPIES, NAMES, PICKS, Pick};
use crate::lal2_wire::Quantile;
use crate::s2lal_bench::{SWING_TOL, TRACK_TOL};
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::Cond;
use crate::vdd_flavor_runs::Log;

/// The conditions of every run: typical and the two corners that bind the
/// pick rule.
pub const CONDS: [Cond; 3] = [
    Cond::TYPICAL,
    Cond {
        corner: "SS",
        temp: -40.0,
    },
    Cond {
        corner: "SS",
        temp: 125.0,
    },
];

/// The copy stage whose energy stands for each ideal reverse copy.
pub const COPY_STAGE: &str = "pa_";

/// One finished run.
#[derive(Debug, Clone)]
pub struct Run {
    /// The pick.
    pub pick: Pick,
    /// The wire.
    pub q: Quantile,
    /// The condition.
    pub cond: Cond,
    /// The outcome.
    pub o: Outcome,
}

impl Run {
    /// The slice's own energy per operation, joules.
    pub fn per_op(&self) -> f64 {
        self.o.own() / self.o.cycles as f64
    }

    /// The energy of one copy stage per operation, joules.
    pub fn copy(&self) -> f64 {
        self.o.unit(COPY_STAGE).map_or(0.0, |u| u.energy) / self.o.cycles as f64
    }

    /// The worst unit and its use of the tolerances.
    pub fn worst(&self) -> (&str, f64) {
        let w = self
            .o
            .units
            .iter()
            .max_by(|a, b| a.1.used().total_cmp(&b.1.used()));
        w.map_or(("", 0.0), |u| (name(&u.0), u.1.used()))
    }
}

/// The report name of stage `s`.
pub fn name(s: &str) -> &'static str {
    NAMES.iter().find(|n| n.0 == s).map_or("?", |n| n.1)
}

/// The cache key of a run.
pub fn key(p: &Pick, q: Quantile, c: Cond) -> String {
    format!(
        "prefix {} {} {} {} {:e} {}",
        p.flavor.lib(),
        c.corner,
        c.temp,
        p.vdd,
        p.ramp,
        q.name()
    )
}

/// Every run at the picks, flavor by flavor (the #16 shifts read from
/// `cache` too).
pub fn run_all(tools: &Path, cache: &mut Cache, log: Log) -> Result<Vec<Run>, String> {
    let chain: Chain = px::chain(&px::waves());
    chain.check()?;
    let mut out = Vec::new();
    for f in [Flavor::Sram, Flavor::Lvt] {
        let mut jobs = Vec::new();
        let mut what = Vec::new();
        for p in PICKS.iter().filter(|p| p.flavor == f) {
            for &q in p.wires {
                for c in CONDS {
                    jobs.push(Job {
                        key: key(p, q, c),
                        chain: &chain,
                        cond: c,
                        t: Timing::new(p.vdd, p.ramp),
                        wiring: Some(cr::wiring(q)?),
                    });
                    what.push((*p, q, c));
                }
            }
        }
        for (i, o) in cr::run_jobs(tools, cache, f, &jobs, log)? {
            let (pick, q, cond) = what[i];
            out.push(Run { pick, q, cond, o });
        }
    }
    Ok(out)
}

fn aj(x: f64) -> String {
    format!("{:.1}", x * 1e18)
}

/// The report section.
pub fn render(runs: &[Run]) -> String {
    let mut s = String::from("### Prefix bit-slice: energy per operation per clock\n\n");
    s += &format!(
        "One bit of a 4-bit carry tree, 9 latch-pair stages, every reachable input combination ({} combinations, {} measured cycles). \
E/op is the slice's own energy per operation (its stages' rail taps with their rail wires, and the supply), per bit. \
The {} reverse copies from ideal drivers stand for buffer stages in an array: + copies is E/op plus that many times the copy stage p′.\n\n",
        px::combos().len(),
        runs.first().map_or(0, |r| r.o.cycles),
        COPIES.len()
    );
    s += "| clock | pick | wire | condition | functional | worst used (stage) | E/op (aJ) | + copies (aJ) | loads/op (aJ) |\n|---|---|---|---|---|---|---|---|---|\n";
    for r in runs {
        let (w, u) = r.worst();
        s += &format!(
            "| {} MHz | {} {:.2} V | {} | {} | {} | {:.3} ({w}) | {} | {} | {} |\n",
            r.pick.hz / 1e6,
            r.pick.flavor.lib(),
            r.pick.vdd,
            r.q.name(),
            r.cond.label(),
            if r.o.functional() { "yes" } else { "NO" },
            u,
            aj(r.per_op()),
            aj(r.per_op() + COPIES.len() as f64 * r.copy()),
            aj(r.o.loads / r.o.cycles as f64),
        );
    }
    s += &format!(
        "\n### Prefix bit-slice: margins per stage\n\nPer stage, the worst over the conditions: tracking (deviation from the expected waveform, \
fraction of Vdd; tolerance {TRACK_TOL}), the adiabatic rule (a gate input's distance from a rail while its clock ramps; tolerance {SWING_TOL}) \
and the fraction of the tolerances used. Energy per op is at TT 25 °C.\n\n"
    );
    let mut picks: Vec<(Pick, Quantile)> = Vec::new();
    for r in runs {
        if !picks.iter().any(|p| p.0 == r.pick && p.1 == r.q) {
            picks.push((r.pick, r.q));
        }
    }
    s += "| stage | ";
    s += &picks
        .iter()
        .map(|(p, q)| {
            format!(
                "{} MHz {} track / rule / used / E (aJ)",
                p.hz / 1e6,
                q.name()
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    s += &format!(" |\n|---|{}\n", "---|".repeat(picks.len()));
    for (st, n) in NAMES {
        s += &format!("| {n} |");
        for (p, q) in &picks {
            let rs: Vec<&Run> = runs.iter().filter(|r| r.pick == *p && r.q == *q).collect();
            let u = |f: &dyn Fn(&cr::Unit) -> f64| {
                rs.iter()
                    .filter_map(|r| r.o.unit(st))
                    .map(f)
                    .fold(0.0, f64::max)
            };
            let e = rs
                .iter()
                .find(|r| r.cond == Cond::TYPICAL)
                .and_then(|r| r.o.unit(st).map(|x| x.energy / r.o.cycles as f64));
            s += &format!(
                " {:.4} / {:.5} / {:.3} / {} |",
                u(&|x| x.track),
                u(&|x| x.rule),
                u(&|x| x.used()),
                e.map_or("—".into(), aj)
            );
        }
        s += "\n";
    }
    s
}

/// The runs planned: every pick's wires at every condition.
pub fn planned() -> usize {
    PICKS.iter().map(|p| p.wires.len()).sum::<usize>() * CONDS.len()
}

/// The runs that failed the checks or the tools.
pub fn failures(runs: &[Run]) -> usize {
    runs.iter().filter(|r| !r.o.functional()).count()
}
