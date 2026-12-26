//! Where a cell bench run loses its energy (issue #510, item 1, step 1):
//! the energy into the transistors of [`crate::bank_margin`]'s 2LAL buffer
//! per tick of the cycle and per device role, from one metered run.
//!
//! **Ticks.** The buffer is activated on `φ1`, so in each cycle tick 0 is
//! the input's rising edge (the T-gate turns on while its clock rests at
//! the bottom), tick 1 the clock's rising ramp, ticks 2–4 the flat top,
//! tick 5 the falling ramp, tick 6 the input's falling edge (turn-off) and
//! tick 7 the rest ([`TICK_NAMES`]).
//!
//! **Reading.** Energy on the ramp ticks is channel (adiabatic) loss;
//! energy on the input's edges is switching (non-adiabatic) loss; energy on
//! the flat ticks is leakage and ripple-driven loss. A lower delivered
//! energy `D` is less charge moved.
//!
//! **Check.** The transistors' and the load capacitors' metered energy
//! must equal the sources' net ([`Split::conserved`]). The loads are ideal
//! capacitors, but their metered energy over a window is not 0 on the
//! harmonic waves (`+0.0149` points of `D` at `10 MHz`, `+0.0299` at
//! `1 MHz`, about the same for every harmonic wave; `0` on the trapezoid):
//! the step-mean rule of [`crate::energy::integrate`] on the simulator's
//! steps, not a device's loss. Issue #510's review found the split without
//! it off by that much.
//!
//! **Time step.** A mixed deck runs at the finer of its two waves' largest
//! steps ([`step_timing`]): a trapezoid's step (`ramp / 40`) under harmonic
//! gate drives moved the result by `0.34` points of `D`.
//!
//! **The old window** (issue #517): [`measure`] and [`measure_mixed`]
//! measure a window that ends with the run (the end-effect record); new
//! code uses [`crate::cell_steady`], which builds its decks with
//! [`mixed_deck_of`].

use crate::bank_margin::{card_key_at, card_key_on};
use crate::clocks::{TICKS, Timing};
use crate::energy::{Table, integrate};
use crate::lal2_sweep::CELL;
use crate::s2lal_bench::{self as sb, Outcome};
use crate::s2lal_cache::Cache;
use crate::s2lal_gates::TERMINALS;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::col;
use std::path::Path;

/// What happens in each tick of the cycle (the buffer is activated on `φ1`).
pub const TICK_NAMES: [&str; TICKS] = [
    "input rises (turn-on)",
    "clock rises",
    "flat top",
    "flat top",
    "flat top",
    "clock falls",
    "input falls (turn-off)",
    "rest",
];

/// The device roles: the T-gate's NMOS and PMOS, and the clamp NMOS.
pub const ROLES: [&str; 3] = ["T-gate NMOS", "T-gate PMOS", "clamp NMOS"];

/// One run's energy split, J per operation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// Into the transistors in each tick of the cycle.
    pub ticks: [f64; TICKS],
    /// Into the transistors of each role ([`ROLES`]).
    pub roles: [f64; 3],
    /// The sources' net: clock, data, clamps, supply.
    pub sources: [f64; 4],
    /// The clock's delivered energy.
    pub delivered: f64,
    /// The load capacitors' metered energy.
    pub loads: f64,
}

impl Split {
    /// The values in store order.
    pub fn to_vec(&self) -> Vec<f64> {
        let mut v = self.ticks.to_vec();
        v.extend(self.roles);
        v.extend(self.sources);
        v.push(self.delivered);
        v.push(self.loads);
        v
    }

    /// From [`Split::to_vec`]'s order.
    pub fn from_slice(v: &[f64]) -> Result<Split, String> {
        if v.len() != TICKS + 3 + 4 + 2 {
            return Err(format!("a split has 17 values, not {}", v.len()));
        }
        Ok(Split {
            ticks: std::array::from_fn(|i| v[i]),
            roles: std::array::from_fn(|i| v[TICKS + i]),
            sources: std::array::from_fn(|i| v[TICKS + 3 + i]),
            delivered: v[TICKS + 7],
            loads: v[TICKS + 8],
        })
    }

    /// The transistors' total.
    pub fn devices(&self) -> f64 {
        self.ticks.iter().sum()
    }

    /// The sources' total net.
    pub fn net(&self) -> f64 {
        self.sources.iter().sum()
    }

    /// Ramp ticks (1 and 5), switching ticks (0 and 6), flat ticks.
    pub fn kinds(&self) -> [f64; 3] {
        let t = &self.ticks;
        [t[1] + t[5], t[0] + t[6], t[2] + t[3] + t[4] + t[7]]
    }

    /// Whether the transistors' and the loads' total is the sources' net
    /// within `tol` (a fraction of the net).
    pub fn conserved(&self, tol: f64) -> bool {
        (self.devices() + self.loads - self.net()).abs() <= tol * self.net().abs()
    }
}

/// The role of a device with nodes `[d, g, s, b]`: 2 for a clamp (its gate
/// is a helper `cl…`), else 0 for an NMOS (bulk at ground), 1 for a PMOS.
pub fn role(nodes: &[String; 4]) -> usize {
    if nodes[1].starts_with("cl") {
        2
    } else if nodes[3] == "0" {
        0
    } else {
        1
    }
}

/// The split of the window `[t0, t0 + ops·cycle]` of the waveform `tab`
/// with the devices `devs`, per operation.
pub fn split_of(
    tab: &Table,
    devs: &[[String; 4]],
    t: &Timing,
    (t0, ops): (f64, usize),
    o: &Outcome,
) -> Result<Split, String> {
    let time = col(tab, "time")?;
    let (mut ticks, mut roles) = ([0.0; TICKS], [0.0; 3]);
    for (k, nodes) in devs.iter().enumerate() {
        for (x, node) in TERMINALS.iter().zip(nodes) {
            if node == "0" {
                continue;
            }
            let i = col(tab, &format!("i(vm{k}{x})"))?;
            let v = col(tab, &format!("v({node})"))?;
            for c in 0..ops {
                for (j, e) in ticks.iter_mut().enumerate() {
                    let a = t0 + c as f64 * t.cycle() + j as f64 * t.tick();
                    let w = integrate(time, v, i, 1.0, a, a + t.tick()).net();
                    *e += w;
                    roles[role(nodes)] += w;
                }
            }
        }
    }
    let n = ops as f64;
    Ok(Split {
        ticks: ticks.map(|e| e / n),
        roles: roles.map(|e| e / n),
        sources: [o.clocks(), o.data, o.clamps, o.supply].map(|f| f.net() / n),
        delivered: o.clocks().delivered / n,
        loads: o.loads / n,
    })
}

/// The timing whose largest simulator step ([`sb::tmax`]) is the finer of
/// `rail`'s and `gates'`: a mixed deck runs at it.
pub fn step_timing<'a>(rail: &'a Timing, gates: &'a Timing) -> &'a Timing {
    if sb::tmax(gates) < sb::tmax(rail) {
        gates
    } else {
        rail
    }
}

/// Store key of a single-wave [`measure_at`] run on `b` at largest step
/// `tmax` (s): checks `b` against `flavor` and keeps key version 1 on
/// [`crate::bank_card_key::KEPT_BENCHES`] at [`sb::stored_tmax`] (#586).
pub fn split_key(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    t: &Timing,
    tmax: f64,
) -> Result<String, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    sb::check_timing(t)?;
    sb::check_step(tmax)?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    Ok(format!(
        "split {}",
        card_key_at(flavor, t, tmax, &bsfx, &card)
    ))
}

/// The split of one metered run of the bench `b` at `t`, through the store
/// `dir/split.tsv` (keyed as the margin runs, with the bench's card and step).
pub fn measure(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    t: &Timing,
) -> Result<Split, String> {
    measure_at(b, flavor, dir, t, sb::tmax(t))
}

/// [`measure`] at largest step `tmax` (s) shared between key and transient.
pub fn measure_at(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    t: &Timing,
    tmax: f64,
) -> Result<Split, String> {
    let key = split_key(b, flavor, t, tmax)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("split.tsv")))?;
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let d = sb::deck(&s, CELL, t, true, false);
        let (o, tab) = sb::run_deck_at(b.tools(), &s, CELL, t, &d, &[], tmax)?;
        let ops = d.pattern.len();
        let sp = split_of(
            &tab,
            d.netlist.devices(),
            t,
            (ops as f64 * t.cycle(), ops),
            &o,
        )?;
        Ok(sp.to_vec())
    })?;
    Split::from_slice(&v)
}

/// The metered deck whose clock rails follow `rail` while the input drivers
/// and the helper clamps (the gate drives) follow `gates` (the causal
/// test of step 1: which wave carries the loss). Both are sampled on the
/// harmonic grid of `gates` (a trapezoid is exact on it).
pub fn mixed_deck(s: &crate::s2lal_bench::Setup, rail: &Timing, gates: &Timing) -> sb::Deck {
    mixed_deck_run(s, (rail, gates), 0)
}

/// [`mixed_deck`] with `after` cycles after the measured window (issue
/// #514: `after = 1` makes the window end in a steady cycle).
pub fn mixed_deck_run(
    s: &crate::s2lal_bench::Setup,
    (rail, gates): (&Timing, &Timing),
    after: usize,
) -> sb::Deck {
    mixed_deck_of(s, (CELL, true), (rail, gates), after)
}

/// [`mixed_deck_run`] of any `cell` of the bench's family, metered or not
/// (issue #517: the steady window of every datapath cell,
/// [`crate::cell_steady`]).
pub fn mixed_deck_of(
    s: &crate::s2lal_bench::Setup,
    (cell, meter): (crate::s2lal::Cell, bool),
    (rail, gates): (&Timing, &Timing),
    after: usize,
) -> sb::Deck {
    let cycles = 2 * crate::s2lal::pattern(cell, false).len() + after;
    let grid = if gates.shape == crate::clocks::Shape::Trapezoid {
        rail
    } else {
        gates
    };
    let knots = grid.knots(cycles);
    let wave = |i: usize, x: f64| gates.hat_at(i, x);
    let mut d = sb::deck_with_run(s, (cell, gates), (meter, false), (&knots, &wave), cycles);
    let clocks = crate::clocks::sources(&knots, &|i, x| rail.hat_at(i, x));
    let rest: String = d
        .text
        .lines()
        .filter(|l| !is_clock_line(l))
        .map(|l| format!("{l}\n"))
        .collect();
    d.text = clocks + &rest;
    d
}

/// Whether a deck line is one of the 8 clock sources (`Vph<i> ph<i> 0 …`).
pub fn is_clock_line(l: &str) -> bool {
    (0..TICKS).any(|i| l.starts_with(&format!("V{0} {0} 0 ", crate::clocks::hat(i))))
}

/// Store key of [`measure_mixed_at`] on `b` at largest step `tmax` (s).
pub fn mixed_key(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    (rail, gates): (&Timing, &Timing),
    tmax: f64,
) -> Result<String, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    sb::check_timing(rail)?;
    sb::check_timing(gates)?;
    sb::check_step(tmax)?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    let stored = sb::stored_tmax(rail).min(sb::stored_tmax(gates));
    let tsfx = sb::tmax_suffix(stored, tmax);
    Ok(format!(
        "split rail {} gates {}{tsfx}{bsfx}",
        card_key_on(flavor, rail, &card),
        card_key_on(flavor, gates, &card)
    ))
}

/// [`measure`] of [`mixed_deck`]: the rails on `rail`, the gate drives on
/// `gates`.
pub fn measure_mixed(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
) -> Result<Split, String> {
    let at = step_timing(rail, gates);
    measure_mixed_at(b, flavor, dir, (rail, gates), sb::tmax(at))
}

/// [`measure_mixed`] at largest step `tmax` (s) shared between key and run.
pub fn measure_mixed_at(
    b: &Bench,
    flavor: crate::asap7::Flavor,
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
    tmax: f64,
) -> Result<Split, String> {
    let key = mixed_key(b, flavor, (rail, gates), tmax)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("split.tsv")))?;
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let d = mixed_deck(&s, rail, gates);
        let at = step_timing(rail, gates);
        let (o, tab) = sb::run_deck_at(b.tools(), &s, CELL, at, &d, &[], tmax)?;
        let ops = d.pattern.len();
        let sp = split_of(
            &tab,
            d.netlist.devices(),
            rail,
            (ops as f64 * rail.cycle(), ops),
            &o,
        )?;
        Ok(sp.to_vec())
    })?;
    Split::from_slice(&v)
}

#[cfg(test)]
#[path = "bank_split_tests.rs"]
mod tests;
