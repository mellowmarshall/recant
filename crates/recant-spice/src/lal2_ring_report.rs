//! The retention check of issue #274 at the #16 retention pick, and its
//! report: the 2LAL ring of [`crate::lal2_ring`] at every corner and
//! temperature, against the clocked latch pair (the #16 proxy).

use std::fmt::Write;
use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_report::{aj, header};
use crate::lal2_ring::{HOLD_CYCLES, STAGES, VALUES};
use crate::lal2_ring_run::{self as rr, Job, RingOutcome};
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{Cond, LATCH_RAMP};
use crate::vdd_flavor_candidates::{self as vc, Selection};
use crate::vdd_flavor_pick::{self as pick, MARGIN, Pick};
use crate::vdd_flavor_report::{mhz, pct};
use crate::vdd_flavor_results::Results;
use crate::vdd_flavor_runs::Log;

/// Cycles of the short TT 25 °C runs with and without the settling source.
pub const SETTLE_CYCLES: usize = 6;

/// The retention check's results.
#[derive(Debug, Clone)]
pub struct Retention {
    /// The #16 retention pick (the clocked latch pair's).
    pub pick: Pick,
    /// The latch pair's energy per cycle at the pick, TT 25 °C, joules.
    pub proxy: Option<f64>,
    /// The ring runs.
    pub runs: Vec<(Job, RingOutcome)>,
}

impl Retention {
    /// The full run at `c`.
    pub fn at(&self, c: Cond) -> Option<&RingOutcome> {
        self.runs
            .iter()
            .find(|(j, o)| j.0 == c && !j.4 && o.cycles == HOLD_CYCLES)
            .map(|x| &x.1)
    }

    /// Whether the ring held both values at every corner and temperature.
    pub fn holds_everywhere(&self) -> bool {
        Cond::all()
            .into_iter()
            .all(|c| self.at(c).is_some_and(RingOutcome::holds))
    }

    fn short(&self, settle: bool) -> Option<&RingOutcome> {
        self.runs
            .iter()
            .find(|(j, _)| j.0 == Cond::TYPICAL && j.3 == SETTLE_CYCLES && j.4 == settle)
            .map(|x| &x.1)
    }
}

/// The Vdd × flavor results of #16 from the cache `vf`, read only.
pub fn picks(tools: &Path, vf: &mut Cache, log: Log) -> Result<Results, String> {
    vf.freeze();
    vc::run_all(tools, vf, &Selection::All, log)
}

/// The ring runs at the #16 retention pick of `r`, through `cache`.
pub fn run_all(
    tools: &Path,
    r: &Results,
    cache: &mut Cache,
    log: Log,
) -> Result<Retention, String> {
    let p = pick::latch_pair(r).ok_or("no retention pick in the Vdd × flavor results")?;
    let proxy = pick::typical_energy(
        r,
        &Shape::Trapezoid,
        Cell::Latch,
        p.flavor,
        p.vdd,
        LATCH_RAMP,
    );
    let runs = rr::run_jobs(
        tools,
        cache,
        p.flavor,
        &rr::jobs(p.vdd, LATCH_RAMP, SETTLE_CYCLES),
        log,
    )?;
    Ok(Retention {
        pick: p,
        proxy,
        runs,
    })
}

fn flavor_point(f: Flavor, vdd: f64) -> String {
    format!("{} {vdd:.2} V", f.lib())
}

/// The report section.
pub fn render(x: &Retention) -> String {
    let mut out = String::new();
    let p = &x.pick;
    let point = flavor_point(p.flavor, p.vdd);
    let typ = x.at(Cond::TYPICAL);
    let e = typ.map_or("—".into(), |o| aj(o.per_bit_cycle()));
    let per_stage = typ.map_or("—".into(), |o| aj(o.per_bit_cycle() / STAGES as f64));
    let proxy = x.proxy.map_or("—".into(), aj);
    let held = Cond::all()
        .into_iter()
        .filter(|&c| x.at(c).is_some_and(RingOutcome::holds))
        .count();
    let _ = writeln!(
        out,
        "## 2LAL retention ring (#274)\n\nA recirculating 2LAL ring of {STAGES} latch-pair stages (one per phase: the bit returns to the first stage every cycle) at the #16 retention pick, {point} at {} (trapezoid, ramp {:e} s), written once through a one-cycle write port and then free-running for {HOLD_CYCLES} cycles, no ideal driver after the write. Two rings per deck, written {} and {}, share the clocks.\n\n**Energy per held bit per cycle at TT 25 °C: {e} aJ ({per_stage} aJ per stage); the clocked latch pair (the #16 proxy, ideal neighbours) at the same point: {proxy} aJ per cycle. Holds both values at {held} of {} corner × temperature pairs.**\n",
        mhz(LATCH_RAMP),
        LATCH_RAMP,
        VALUES[0] as u8,
        VALUES[1] as u8,
        Cond::all().len()
    );
    let _ = writeln!(
        out,
        "Per pair: energy per held bit per cycle and per stage (aJ), the sources' net energy per bit per cycle (aJ: clocks / helper clamps / supply / write port), the margin used by the bit checks of the ring written 0 and 1 (% of the bench tolerances, every cycle from the first after the write; `fail` beyond them; within {:.0}% is the #16 margin), and the worst deviation of a ring wire at `t = 0` from the old value (% of Vdd: the operating point held the old value).\n",
        MARGIN * 100.0
    );
    header(
        &mut out,
        &[
            "condition",
            "E/bit/cycle",
            "per stage",
            "clocks / clamps / supply / write",
            "margin 0",
            "margin 1",
            "start",
            "points",
        ]
        .map(String::from),
    );
    let per = |f: crate::energy::Flow| aj(f.net() / (VALUES.len() * HOLD_CYCLES) as f64);
    for c in Cond::all() {
        let Some(o) = x.at(c) else {
            let _ = writeln!(out, "| {} | not run | | | | | | |", c.label());
            continue;
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} / {} / {} / {} | {} | {} | {:.2} | {} |",
            c.label(),
            aj(o.per_bit_cycle()),
            aj(o.per_bit_cycle() / STAGES as f64),
            per(o.clocks),
            per(o.clamps),
            per(o.supply),
            per(o.write),
            pct(o.used(0)),
            pct(o.used(1)),
            o.start * 100.0,
            o.points
        );
    }
    out.push('\n');
    if let (Some(a), Some(b)) = (x.short(false), x.short(true)) {
        let (ea, eb) = (a.per_bit_cycle(), b.per_bit_cycle());
        let _ = writeln!(
            out,
            "**Step check** (TT 25 °C, {SETTLE_CYCLES} cycles after the write): {} aJ per bit per cycle without the cell bench's corner-settling source, {} aJ with it ({:+.2}%).\n",
            aj(ea),
            aj(eb),
            100.0 * (ea - eb) / eb
        );
    }
    let t = Timing::new(p.vdd, LATCH_RAMP);
    let _ = writeln!(
        out,
        "Tier 0 cost of a parked bit at this point: {} aJ per cycle × {:.0} cycles per second = {} pW per bit (TT 25 °C).\n",
        e,
        1.0 / t.cycle(),
        typ.map_or("—".into(), |o| format!(
            "{:.2}",
            o.per_bit_cycle() / t.cycle() * 1e12
        ))
    );
    out
}
