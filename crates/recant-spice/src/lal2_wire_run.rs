//! The wire-loaded 2LAL runs of issue #17 (`recant-s2lal --wires`): the
//! buffer and the AND of #269 on the #16 bench at TT 25 °C, without wires
//! and with the median and the 90th-percentile stage wires of
//! [`crate::lal2_wire`], at each #16 datapath pick (read from the #16
//! Vdd × flavor cache, simulating nothing there) and at the conditions of
//! `recant-sim`'s τ_stage preset (LVT TT, [`tgate_tau::VDD`], the fast
//! ramp). Each run gives the energy per operation, the margin used (the
//! #16 rule: the larger of the swing and window tracking deviations over
//! their tolerances) and the stage lag from its clock
//! ([`lal2_wire_deck::lag`]), both read at the far end of the output wires.
//! The wired runs carry the in-cell extracted capacitance of the #94 row at
//! the near end; the runs without wires are the #16 bench (none).
//! At each pick, and at the next swept supply above it, the wired cells
//! also run at every corner and temperature, for the pick rule's margin
//! ([`pick::MARGIN`]) with the wires: the rule's other cells (latch,
//! CSWAP), its lower-supply condition and the other flavors are not rerun.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::lal2_wire::{Quantile, StageLoad};
use crate::lal2_wire_deck;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Outcome, SWING_TOL, TRACK_TOL};
use crate::s2lal_cache::Cache;
use crate::s2lal_sweep::Bench;
use crate::tgate_sweep::VDDS;
use crate::tgate_tau;
use crate::vdd_flavor::{self, Cond, GRID_RAMPS};
use crate::vdd_flavor_pick::{self as pick, PICK_RAMPS};
use crate::vdd_flavor_results::Results;
use crate::vdd_flavor_runs::window_of;
use crate::wire::Rc;
use crate::wire_nets::Row;
use crate::wire_preset;

/// The cells run.
pub const CELLS: [Cell; 2] = [Cell::Buffer, Cell::And];

/// Simulations at once.
pub const WORKERS: usize = 4;

/// One operating point.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// What the point is.
    pub label: String,
    /// Flavor.
    pub flavor: Flavor,
    /// Supply, volts.
    pub vdd: f64,
    /// Clock ramp, seconds.
    pub ramp: f64,
    /// The #16 cache's TT 25 °C buffer energy per operation there, joules.
    pub cached: Option<f64>,
    /// Whether the wired cells also run at every corner and temperature.
    pub corners: bool,
}

/// One run.
#[derive(Debug, Clone, PartialEq)]
pub struct WireRun {
    /// Index into [`WireResults::points`].
    pub point: usize,
    /// The corner and temperature.
    pub cond: Cond,
    /// The cell.
    pub cell: Cell,
    /// The stage wires, or none.
    pub wires: Option<Quantile>,
    /// The outcome.
    pub outcome: Outcome,
    /// The margin used ([`SWING_TOL`], [`TRACK_TOL`] over the window).
    pub used: f64,
    /// The stage lag from its clock, seconds.
    pub lag: Option<f64>,
}

/// Everything the report needs.
#[derive(Debug, Clone)]
pub struct WireResults {
    /// The points.
    pub points: Vec<Point>,
    /// The runs (a failed run is left out and logged).
    pub runs: Vec<WireRun>,
    /// The stage loads `(cell, quantile, load)`.
    pub loads: Vec<(Cell, Quantile, StageLoad)>,
    /// The runs asked for.
    pub jobs: usize,
}

impl WireResults {
    /// The TT 25 °C run of `cell` at point `p` with `wires`.
    pub fn run(&self, p: usize, cell: Cell, wires: Option<Quantile>) -> Option<&WireRun> {
        self.runs
            .iter()
            .find(|r| r.point == p && r.cell == cell && r.wires == wires && r.cond == Cond::TYPICAL)
    }

    /// The largest margin used at point `p` with `wires` over every cell
    /// and condition run, and its run; `None` without runs.
    pub fn worst(&self, p: usize, wires: Option<Quantile>) -> Option<&WireRun> {
        self.runs
            .iter()
            .filter(|r| r.point == p && r.wires == wires)
            .max_by(|a, b| a.used.total_cmp(&b.used))
    }

    /// The conditions run at point `p` with `wires`.
    pub fn conds(&self, p: usize, wires: Option<Quantile>) -> usize {
        let n = self
            .runs
            .iter()
            .filter(|r| r.point == p && r.wires == wires)
            .count();
        n / CELLS.len()
    }

    /// The stage load of `cell` at `q`.
    pub fn load(&self, cell: Cell, q: Quantile) -> Option<&StageLoad> {
        find_load(&self.loads, cell, q)
    }
}

fn find_load(loads: &[(Cell, Quantile, StageLoad)], cell: Cell, q: Quantile) -> Option<&StageLoad> {
    loads.iter().find(|l| l.0 == cell && l.1 == q).map(|l| &l.2)
}

/// The points: each #16 datapath pick of `r` and the next swept supply
/// above it (same flavor and ramp), then the preset's point.
pub fn points(r: &Results) -> Vec<Point> {
    let mut out = Vec::new();
    for ramp in PICK_RAMPS {
        let Some(p) = pick::datapath(r, ramp) else {
            continue;
        };
        let ns = ramp * 1e9;
        out.push(Point {
            label: format!("#16 datapath pick, ramp {ns} ns"),
            flavor: p.flavor,
            vdd: p.vdd,
            ramp,
            cached: Some(p.energy),
            corners: true,
        });
        if let Some(&vdd) = VDDS.iter().find(|&&v| v > p.vdd + 1e-9) {
            out.push(Point {
                label: format!("next supply above the {ns} ns pick"),
                flavor: p.flavor,
                vdd,
                ramp,
                cached: pick::typical_energy(
                    r,
                    &Shape::Trapezoid,
                    Cell::Buffer,
                    p.flavor,
                    vdd,
                    ramp,
                ),
                corners: true,
            });
        }
    }
    out.push(Point {
        label: "the τ_stage preset's point".into(),
        flavor: Flavor::Lvt,
        vdd: tgate_tau::VDD,
        ramp: GRID_RAMPS[0],
        cached: None,
        corners: false,
    });
    out
}

/// One run of `cell` at `t` on bench `b` with `load` (none: the #16 deck;
/// [`WireRun::point`], [`WireRun::cond`] and [`WireRun::wires`] left for
/// the caller).
pub fn simulate(
    b: &Bench,
    cell: Cell,
    t: &Timing,
    load: Option<&StageLoad>,
) -> Result<WireRun, String> {
    let s = &b.setup;
    let d = s2lal_bench::deck(s, cell, t, false, false);
    let d = match load {
        Some(l) => lal2_wire_deck::wired(&d, l)?,
        None => d,
    };
    let outs: Vec<String> = d.loads.keys().cloned().collect();
    // the outputs keep their names at the far end: the bench reads them already
    let (o, tab) = s2lal_bench::run_deck_with(b.tools(), s, cell, t, &d, &[])?;
    let w = window_of(&tab, s.family, cell, t, &d.pattern)?;
    let ops = d.pattern.len();
    let (t0, t1) = (ops as f64 * t.cycle(), 2.0 * ops as f64 * t.cycle());
    let lag = lal2_wire_deck::lag(&tab, t, &outs, t0, t1)?;
    Ok(WireRun {
        point: 0,
        cond: Cond::TYPICAL,
        cell,
        wires: None,
        used: (o.swing_error / SWING_TOL).max(w / TRACK_TOL),
        outcome: o,
        lag,
    })
}

/// Run every point of `r` (benches from the #16 cache `vf`) with the net
/// summary `rows` and the layer values `rc`, [`WORKERS`] at a time: each
/// point at TT 25 °C without and with each wire, and each #16 pick with
/// each wire at every corner and temperature ([`Cond::all`]).
pub fn run_all(
    tools: &Path,
    r: &Results,
    vf: &mut Cache,
    rows: &[Row],
    rc: &Rc,
    log: &(dyn Fn(&str) + Sync),
) -> Result<WireResults, String> {
    let points = points(r);
    let conds = Cond::all();
    let mut benches = Vec::new();
    for p in &points {
        let b: Result<Vec<Bench>, String> = conds
            .iter()
            .map(|&c| vdd_flavor::bench(tools, vf, p.flavor, c))
            .collect();
        benches.push(b?);
    }
    let row = wire_preset::tau_row(crate::lal2_wire_report::TAU)?;
    let mut loads = Vec::new();
    for cell in CELLS {
        for q in Quantile::ALL {
            loads.push((cell, q, wire_preset::load(cell, q, &row, rows, rc)?));
        }
    }
    let wires = [None, Some(Quantile::Median), Some(Quantile::P90)];
    let mut jobs: Vec<(usize, usize, Cell, Option<Quantile>)> = Vec::new();
    for (p, pt) in points.iter().enumerate() {
        for (ci, &c) in conds.iter().enumerate() {
            for cell in CELLS {
                for w in wires {
                    let typical = c == Cond::TYPICAL;
                    if typical || (pt.corners && w.is_some()) {
                        jobs.push((p, ci, cell, w));
                    }
                }
            }
        }
    }
    let mut runs = Vec::new();
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let tx = tx.clone();
            let (next, jobs, points, loads, benches) = (&next, &jobs, &points, &loads, &benches);
            s.spawn(recant_meter::carry(move || {
                while let Some(&(p, ci, cell, w)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let pt = &points[p];
                    let t = Timing::new(pt.vdd, pt.ramp);
                    let load = w.and_then(|q| find_load(loads, cell, q));
                    let r = simulate(&benches[p][ci], cell, &t, load);
                    if tx.send((p, ci, cell, w, r)).is_err() {
                        break;
                    }
                }
            }));
        }
        drop(tx);
        for (p, ci, cell, w, r) in rx {
            let (pt, c) = (&points[p], conds[ci]);
            let what = format!(
                "{} {} {:.2} V ramp {:e} s {} {} °C, wires {}",
                cell.name(),
                pt.flavor.lib(),
                pt.vdd,
                pt.ramp,
                c.corner,
                c.temp,
                w.map_or("none", Quantile::name)
            );
            match r {
                Ok(run) => {
                    log(&format!(
                        "{what}: {:.4} aJ/op, used {:.3}, lag {:?}",
                        run.outcome.per_op() * 1e18,
                        run.used,
                        run.lag
                    ));
                    runs.push(WireRun {
                        point: p,
                        cond: c,
                        wires: w,
                        ..run
                    });
                }
                Err(e) => log(&format!("{what}: ERROR {}", e.lines().next().unwrap_or(""))),
            }
        }
    });
    let want = jobs.len();
    Ok(WireResults {
        points,
        runs,
        loads,
        jobs: want,
    })
}
