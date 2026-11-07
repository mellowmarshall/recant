//! The stop/restart runs of issue #301 ([`crate::lal2_restart`]) at the
//! 1 and 10 MHz picks of #290 with the median wire, and their report: the
//! candidate sequences at TT 25 °C, then the never-stopped reference and
//! the chosen sequence at every corner and temperature (the pick rule's
//! 15 pairs), with the energy account and the margins, and the chosen
//! sequence at the pick rule's droop (the next lower swept supply,
//! [`below`], at the plain tolerances). The restart energy is the
//! domain's own stages' with ideal enable switches; the switches' gate
//! energy is the estimate of [`crate::lal2_enable`] [I].

use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_jobs::{self as cj, Job};
use crate::lal2_chain_run::Outcome;
use crate::lal2_enable;
use crate::lal2_prefix::{PICKS, Pick};
use crate::lal2_restart::{self as rs, Account, Plan};
use crate::lal2_wire::Quantile;
use crate::s2lal_bench::TRACK_TOL;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_pick::{MARGIN, below};
use crate::vdd_flavor_runs::Log;

/// The picks run: 1 MHz first, then 10 MHz.
pub fn picks() -> [Pick; 2] {
    [PICKS[1], PICKS[0]]
}

/// Which runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sel {
    /// Every candidate and the reference at TT 25 °C.
    Candidates,
    /// The candidates and, at every condition, the chosen sequence and
    /// the reference.
    All,
}

/// One finished run.
#[derive(Debug, Clone)]
pub struct Run {
    /// The pick.
    pub pick: Pick,
    /// The schedule.
    pub plan: Plan,
    /// The condition.
    pub cond: Cond,
    /// The outcome.
    pub o: Outcome,
    /// Whether this is a droop run (the pick's supply one step lower).
    pub droop: bool,
    /// The enable switches' gate energy per stop, joules [I].
    pub switch: f64,
}

/// The cache key of a run. It covers the deck, not the checks' code:
/// delete the cache after changing [`crate::lal2_chain_run`]'s checks.
pub fn key(p: &Pick, plan: &Plan, c: Cond) -> String {
    format!(
        "restart {} {} {} {} {} {:e} median",
        plan.label(),
        p.flavor.lib(),
        c.corner,
        c.temp,
        p.vdd,
        p.ramp
    )
}

/// The domain's energy per cycle from cycle 1: its units' rail taps and
/// the supply, joules.
pub fn domain_energy(o: &Outcome) -> Vec<f64> {
    (0..o.by_cycle.len())
        .map(|i| o.units.iter().map(|u| u.1.by_cycle[i][1]).sum::<f64>() + o.by_cycle[i].supply)
        .collect()
}

/// The worst tracking of any unit in the cycles of the restarted waves,
/// fraction of `Vdd`.
pub fn track_after(o: &Outcome, plan: &Plan) -> f64 {
    let (from, to) = (plan.first() as usize - 1, plan.last() as usize);
    let units = o.units.iter().flat_map(|u| u.1.by_cycle[from..to].iter());
    units.map(|c| c[0]).fold(0.0, f64::max)
}

/// The runs `sel` plans.
pub fn planned(sel: Sel) -> usize {
    let tt = 1 + Plan::CANDIDATES.len();
    let corners = match sel {
        Sel::Candidates => 0,
        Sel::All => 3 * Cond::all().len() - 2,
    };
    picks().len() * (tt + corners)
}

/// Every run of `sel`.
pub fn run_all(tools: &Path, cache: &mut Cache, sel: Sel, log: Log) -> Result<Vec<Run>, String> {
    let mut what: Vec<(Pick, Plan, Cond, bool)> = Vec::new();
    for p in picks() {
        for plan in [Plan::REFERENCE].iter().chain(&Plan::CANDIDATES) {
            what.push((p, *plan, Cond::TYPICAL, false));
        }
    }
    if sel == Sel::All {
        for p in picks() {
            for c in Cond::all().into_iter().filter(|c| *c != Cond::TYPICAL) {
                for plan in [Plan::REFERENCE, Plan::CHOSEN] {
                    what.push((p, plan, c, false));
                }
            }
            let low = Pick {
                vdd: below(p.vdd).ok_or("no lower supply")?,
                ..p
            };
            for c in Cond::all() {
                what.push((low, Plan::CHOSEN, c, true));
            }
        }
    }
    let t = |p: &Pick| Timing::new(p.vdd, p.ramp);
    let chains: Vec<Chain> = what.iter().map(|w| w.1.chain(&t(&w.0))).collect();
    let w = cj::wiring(Quantile::Median)?;
    let jobs: Vec<Job> = what
        .iter()
        .zip(&chains)
        .map(|((p, plan, c, _), chain)| Job {
            key: key(p, plan, *c),
            chain,
            cond: *c,
            t: t(p),
            wiring: Some(w.clone()),
        })
        .collect();
    let b = vf::bench(tools, cache, Flavor::Sram, Cond::TYPICAL)?;
    let pair = b.setup.pair.clone();
    let c_fin = b.setup.gate_cap;
    let out = cj::run_jobs(tools, cache, Flavor::Sram, &jobs, log)?;
    Ok(out
        .into_iter()
        .map(|(i, o)| {
            let (pick, plan, cond, droop) = what[i];
            let switch = lal2_enable::gate_energy(&chains[i], &pair, c_fin, pick.vdd);
            Run {
                pick,
                plan,
                cond,
                o,
                droop,
                switch,
            }
        })
        .collect())
}

/// The account of `r` against the reference run at its pick and condition.
pub fn account_of(runs: &[Run], r: &Run) -> Option<Account> {
    let reference = runs
        .iter()
        .find(|x| x.plan == Plan::REFERENCE && x.pick == r.pick && x.cond == r.cond && !r.droop)?;
    rs::account(&r.plan, &domain_energy(&r.o), &domain_energy(&reference.o)).ok()
}

fn aj(x: f64) -> String {
    format!("{:.2}", x * 1e18)
}

fn rules(r: &Run) -> String {
    let t = Timing::new(r.pick.vdd, r.pick.ramp);
    match r.plan.check(&r.plan.chain(&t)) {
        Ok(()) => "keeps R0–R4".into(),
        Err(e) => format!("breaks {}", e.split(':').next().unwrap_or("?")),
    }
}

fn row(runs: &[Run], r: &Run, with_rules: bool) -> String {
    // a negative restart energy is not a restart cost (the plan stops a
    // cost the reference pays, e.g. helpers that no longer toggle)
    let a = account_of(runs, r).filter(|a| a.restart >= 0.0);
    let num = |f: &dyn Fn(&Account) -> String| a.as_ref().map_or("—".into(), f);
    let first = if with_rules {
        format!("{} | {} | ", r.plan.label(), rules(r))
    } else {
        format!("{} | ", r.cond.label())
    };
    let ds = domain_energy(&r.o);
    format!(
        "| {} MHz | {first}{} | {:.3} | {:.3} | {} | {} | {} | {} | {} | {:.1} | {} |\n",
        r.pick.hz / 1e6,
        if r.o.functional() { "yes" } else { "**NO**" },
        r.o.used(),
        track_after(&r.o, &r.plan) / TRACK_TOL,
        num(&|a| aj(a.clocked)),
        num(&|a| format!("{:.2e}", a.stopped * 1e18)),
        num(&|a| format!("{:.2}", (a.stopped - ds[rs::RUN as usize - 1]) * 1e15)),
        num(&|a| aj(a.restart)),
        num(&|a| format!("{:.4}", a.breakeven())),
        r.switch * 1e15,
        num(&|a| format!("{:.0}", (a.restart + r.switch) / a.saving())),
    )
}

/// The report section.
pub fn render(runs: &[Run]) -> String {
    let stages = 2 * rs::STAGES;
    let mut s = format!(
        "### 2LAL domain stop and restart (#301)\n\nTwo chains of {} buffer latch pairs ({stages} stages, levels 1–{}, all 8 phases), \
median #17 wire, fed by ideal latched drivers standing in for retention rings (rewritten during the stop). \
Each run computes {} waves, stops for {} waves and computes {} more. Energies are the domain's ({stages} stages: rail taps and supply), \
per cycle, aJ. used: the worst stage's fraction of the bench tolerances over the whole run; after: the worst tracking in the cycles of the \
restarted waves, fraction of the tracking tolerance. returned: the energy that flows back in the stop's first cycle, above the stopped \
draw, fJ (the same comes in again at the restart). restart: the energy of the domain's own stages above an ideal stop and start, \
**ideal enable switches excluded**; break-even: restart / (clocked − stopped), in idle cycles (—: negative, not a restart cost). \
switches [I]: the estimated gate energy of the {} enable switches per stop, fJ (each a T-gate as wide as the device terminals on its rail, \
switched off and on by a CMOS driver; their series resistance and off-state leakage are not modelled); with switches [I]: the break-even \
with that energy added, cycles.\n\n",
        rs::STAGES,
        rs::STAGES,
        rs::RUN + 1,
        rs::STOP,
        rs::AFTER,
        8 + Plan::helper_phases().len(),
    );
    let head = "functional | used | after | clocked | stopped | returned | restart | break-even | switches [I] | with switches [I] |";
    let bar = |n: usize| "|---".repeat(n) + "|\n";
    s += &format!(
        "**Candidates, TT 25 °C**\n\n| clock | sequence | rules | {head}\n{}",
        bar(13)
    );
    let nominal = |r: &&Run| !r.droop;
    for r in runs
        .iter()
        .filter(nominal)
        .filter(|r| r.plan.stop > 0 && r.cond == Cond::TYPICAL)
    {
        s += &row(runs, r, true);
    }
    let chosen = Plan::CHOSEN;
    let corners: Vec<&Run> = runs
        .iter()
        .filter(nominal)
        .filter(|r| r.plan == chosen)
        .collect();
    if corners.len() > 2 {
        let over = corners.iter().filter(|r| r.o.used() > MARGIN).count();
        s += &format!(
            "\n**{}, every corner and temperature** ({over} of {} runs use more than the pick rule's margin, {MARGIN})\n\n| clock | condition | {head}\n{}",
            chosen.label(),
            corners.len(),
            bar(12)
        );
        for r in corners {
            s += &row(runs, r, false);
        }
    }
    let droop: Vec<&Run> = runs.iter().filter(|r| r.droop).collect();
    if !droop.is_empty() {
        let over = droop.iter().filter(|r| r.o.used() > 1.0).count();
        s += &format!(
            "\n**{}, droop: the next lower swept supply, plain tolerances** ({over} of {} runs use more than the tolerances)\n\n| clock | supply | condition | functional | used | after |\n{}",
            chosen.label(),
            droop.len(),
            bar(6)
        );
        for r in droop {
            s += &format!(
                "| {} MHz | {:.2} V | {} | {} | {:.3} | {:.3} |\n",
                r.pick.hz / 1e6,
                r.pick.vdd,
                r.cond.label(),
                if r.o.functional() { "yes" } else { "**NO**" },
                r.o.used(),
                track_after(&r.o, &r.plan) / TRACK_TOL
            );
        }
    }
    s
}

/// The runs of the chosen sequence that fail the pick rule: at the pick's
/// supply, not functional or over the margin; at the droop, not
/// functional.
pub fn failures(runs: &[Run]) -> usize {
    let bad = |r: &&Run| {
        r.plan == Plan::CHOSEN && (!r.o.functional() || (!r.droop && r.o.used() > MARGIN))
    };
    runs.iter().filter(bad).count()
}
