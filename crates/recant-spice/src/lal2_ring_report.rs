//! The retention check of issue #274 at the #16 retention pick, and its
//! report: the 2LAL ring of [`crate::lal2_ring`] at every corner and
//! temperature, against the clocked latch pair (the #16 proxy).

use std::fmt::Write;
use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_clampgen::SHARE;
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
    /// Helper clamp gates per held bit.
    pub clamp_gates: usize,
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

    fn short(&self, c: Cond, settle: bool) -> Option<&RingOutcome> {
        self.runs
            .iter()
            .find(|(j, _)| j.0 == c && j.3 == SETTLE_CYCLES && j.4 == settle)
            .map(|x| &x.1)
    }

    /// The settling correction at `c`: the short run's energy per bit per
    /// cycle with the settling source over that without.
    pub fn correction(&self, c: Cond) -> Option<f64> {
        Some(self.short(c, true)?.per_bit_cycle() / self.short(c, false)?.per_bit_cycle())
    }

    /// The full run's energy per bit per cycle at `c` with the settling
    /// correction measured there, joules.
    pub fn settled(&self, c: Cond) -> Option<f64> {
        Some(self.at(c)?.per_bit_cycle() * self.correction(c)?)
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
    let b = crate::vdd_flavor::bench(tools, cache, p.flavor, Cond::TYPICAL)?;
    Ok(Retention {
        pick: p,
        proxy,
        runs,
        clamp_gates: crate::lal2_ring::clamp_gates_per_bit(&b.setup.pair),
    })
}

fn flavor_point(f: Flavor, vdd: f64) -> String {
    format!("{} {vdd:.2} V", f.lib())
}

/// The report section; `gate` is the helper generator's energy per clamp
/// gate per cycle at the pick ([`crate::lal2_clampgen_report::per_clamp_gate`]).
pub fn render(x: &Retention, gate: Option<f64>) -> String {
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
    let settled = x.settled(Cond::TYPICAL);
    let stage_ratio = match (settled, x.proxy) {
        (Some(s), Some(q)) => format!("{:.2}", s / STAGES as f64 / q),
        _ => "—".into(),
    };
    let gen_bit = gate.map(|g| g * x.clamp_gates as f64);
    let total = settled.zip(gen_bit).map(|(s, g)| s + g);
    let t = Timing::new(p.vdd, LATCH_RAMP);
    let pw = |e: f64| format!("{:.1}", e / t.cycle() * 1e12);
    let _ = writeln!(
        out,
        "## 2LAL retention ring (#274)\n\nA recirculating 2LAL ring of {STAGES} latch-pair stages (one per phase: the bit returns to the first stage every cycle) at the #16 retention pick, {point} at {} (trapezoid, ramp {:e} s), written once through a one-cycle write port and then free-running for {HOLD_CYCLES} cycles, no ideal driver after the write. Two rings per deck, written {} and {}, share the clocks.\n\n**Holds both values at {held} of {} corner × temperature pairs. Energy per held bit per cycle at TT 25 °C: {e} aJ ({per_stage} aJ per stage) without the corner-settling source; {} aJ with the settling correction measured at TT 25 °C. Settled against settled, a ring stage costs {stage_ratio}× the clocked latch pair (the #16 proxy, {proxy} aJ per cycle). With the real helper generator ({} helper clamp gates per bit, {} aJ per bit per cycle at {SHARE} gates per helper): {} aJ per bit per cycle, {} pW per held bit at TT 25 °C.**\n",
        mhz(LATCH_RAMP),
        LATCH_RAMP,
        VALUES[0] as u8,
        VALUES[1] as u8,
        Cond::all().len(),
        settled.map_or("—".into(), aj),
        x.clamp_gates,
        gen_bit.map_or("—".into(), aj),
        total.map_or("—".into(), aj),
        total.map_or("—".into(), pw),
    );
    let _ = writeln!(
        out,
        "Per pair: energy per held bit per cycle and per stage (aJ, without the settling source), the sources' net energy per bit per cycle (aJ: clocks / helper clamps / supply / write port), the margin used by the bit checks of the ring written 0 and 1 (% of the bench tolerances: swing at the sample times, tracking, and the adiabatic rule on every buffer input; every cycle from the first after the write; `fail` beyond them; within {:.0}% is the #16 margin), and the worst deviation of a ring wire at `t = 0` from the old value (% of Vdd: the operating point held the old value, so the ring was written).\n",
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
    let _ = writeln!(
        out,
        "### Settling correction\n\nThe 100-cycle runs leave out the cell bench's corner-settling source (it would add about 75 steps per corner). At {} pairs a {SETTLE_CYCLES}-cycle run with and without it gives the correction (with / without), applied to the full run there; the other {} pairs are not settled.\n",
        rr::SETTLE_CONDS.len(),
        Cond::all().len() - rr::SETTLE_CONDS.len()
    );
    header(
        &mut out,
        &[
            "condition",
            "without (short)",
            "with (short)",
            "correction",
            "full run settled",
        ]
        .map(String::from),
    );
    for c in rr::SETTLE_CONDS {
        let f = |b: bool| x.short(c, b).map_or("—".into(), |o| aj(o.per_bit_cycle()));
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            c.label(),
            f(false),
            f(true),
            x.correction(c)
                .map_or("—".into(), |k| format!("{:+.1}%", 100.0 * (k - 1.0))),
            x.settled(c).map_or("—".into(), aj)
        );
    }
    out.push('\n');
    let _ = writeln!(
        out,
        "### Parking in 2LAL (against #2's tiers)\n\n#2 §4.2's Tier 0 is null parking: idle signals sit at their null and only the activity factor α falls; live data is Tier 1 (park at the peak). 2LAL has no null and α = 1 (every wire pair pulses every cycle), so there is no Tier 0 equivalent; the ring replaces Tier 1 for a live bit, at the cost above ({} pW per held bit at TT 25 °C, generator included). The ring's energy at 1 MHz is mostly leakage (it grows with temperature as leakage does: {} aJ at TT −40 °C, {} aJ at TT 125 °C), so a slower retention clock lowers the cost per bit per second little. Datapath stages behind a parked bit still cost their clocked energy; that is close to their leakage only at the 1 MHz clock. Stopping a domain's clocks and helpers at the low level and restarting it (both wires at 0, so every pass PMOS conducts) is not simulated.\n",
        total.map_or("—".into(), pw),
        x.at(Cond {
            corner: "TT",
            temp: -40.0
        })
        .map_or("—".into(), |o| aj(o.per_bit_cycle())),
        x.at(Cond {
            corner: "TT",
            temp: 125.0
        })
        .map_or("—".into(), |o| aj(o.per_bit_cycle())),
    );
    out
}
