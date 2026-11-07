//! The #16 pick rule with the #17 stage wires (issue #20, `recant-s2lal
//! --pick-wires`): the rule of [`crate::vdd_flavor_pick`] (every datapath
//! cell within [`pick::MARGIN`] at every corner and temperature, and within
//! the plain tolerance one supply step lower), each cell's outputs carrying
//! its stage wire ([`load`]) on the #16 bench ([`crate::lal2_wire_deck`]:
//! the in-cell extracted C at the near end, every check at the far end),
//! trapezoid clocks, every flavor and supply.
//!
//! **Wires** ([`WireOpt`]). The median and 90th-percentile stage wires of
//! #17, each with its T-gate width factor (the low factor with the median,
//! the high with the p90: [`Mapping::factor`]) and the #94 in-cell C. The
//! buffer and the AND take their own mapping; the latch pair and the CSWAP
//! have no CMOS cell of the same function, so they take the AND's output
//! wire ([`WIRE_LIKE`]) and their own rails ([`Mapping::like`]). A length
//! factor scales the output wire's R and C (the maximum stage wire); a
//! coupling factor scales its C only (both probed at the picks by
//! [`crate::vdd_flavor_wire_probe`]).
//!
//! **Search**, per clock and wire. A wire only adds load, so a point that
//! misses the margin on the #16 grid without wires is not tried: the
//! candidates are the #16 grid's ([`pick::candidates`] on the buffer),
//! ranked by their wired buffer energy at TT 25 °C, every one if need be.
//! Each candidate runs the buffer, AND and latch, then the CSWAP, at the
//! point and its droop step, the conditions in [`cond_order`] (the
//! weakest T-gate and the leakiest first), stopping at the first finished
//! run beyond its limit. The first candidate that passes is the pick.
//!
//! **Dominance.** The p90 wire is the median's with more R and C, so the
//! median's margin used is taken to be at most the p90's: the median search
//! runs after the p90's and skips a run whose p90 value is within its limit,
//! counting that value ([`Bound`]).

use std::path::{Path, PathBuf};

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::lal2_wire::{self, CMOS_CELLS, Mapping, Quantile, STAGE_FANOUT, StageLoad, WIRE_LIKE};
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::s2lal_sweep::Bench;
use crate::tgate_sweep::VDDS;
use crate::tgate_tau::Row as TauRow;
use crate::vdd_flavor::{self as vf, Cond, FLAVORS};
use crate::vdd_flavor_pick::{self as pick, MARGIN, Pick};
use crate::vdd_flavor_results::{Results, Run};
use crate::vdd_flavor_runs::{Job, JobWire, Log, run_jobs};
use crate::wire::{Rc, Wire};
use crate::wire_nets::{self, DATA, Row};

/// Most candidates tried per clock and wire: every point of the grid (a
/// rejection stops at its first run beyond the limit, so it is cheap).
pub const CANDIDATES: usize = FLAVORS.len() * VDDS.len();

/// The datapath cells in the two groups a candidate runs: the cells before
/// the last of [`pick::DATAPATH_CELLS`] (the CSWAP), then that one (only
/// where the others pass).
pub fn groups() -> [&'static [Cell]; 2] {
    let (last, rest) = pick::DATAPATH_CELLS.split_last().expect("cells");
    [rest, std::slice::from_ref(last)]
}

/// The stage wires of a run set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WireOpt {
    /// The routed net (and its width factor).
    pub q: Quantile,
    /// The output wire's length over the net's (R and C scale with it).
    pub length: f64,
    /// The factor on the output wire's C (opposite-moving neighbours).
    pub coupling: f64,
}

impl WireOpt {
    /// The #17 wire of `q`.
    pub const fn of(q: Quantile) -> WireOpt {
        WireOpt {
            q,
            length: 1.0,
            coupling: 1.0,
        }
    }

    /// The cache tag.
    pub fn tag(&self) -> String {
        let mut s = format!("w={}", self.q.name());
        if self.length != 1.0 {
            s += &format!(" L={}", self.length);
        }
        if self.coupling != 1.0 {
            s += &format!(" k={:.4}", self.coupling);
        }
        s
    }
}

/// The cell whose output wire `cell` takes: itself if it has a CMOS cell,
/// else [`WIRE_LIKE`].
pub fn wire_cell(cell: Cell) -> Cell {
    if CMOS_CELLS.iter().any(|c| c.0 == cell) {
        cell
    } else {
        WIRE_LIKE
    }
}

/// The stage load of `cell` with `o` (see the module notes), the in-cell C
/// from the #94 row `row`.
pub fn load(
    cell: Cell,
    o: WireOpt,
    row: &TauRow,
    rows: &[Row],
    rc: &Rc,
) -> Result<StageLoad, String> {
    let like = wire_cell(cell);
    let cell_c = row.num("c_net_f")?;
    let base = lal2_wire::stage_load(rows, &Mapping::of(like)?, o.q, rc, cell_c)?;
    let m = Mapping::like(cell, like)?;
    Ok(StageLoad {
        out: Wire {
            r: base.out.r * o.length,
            c: base.out.c * o.length * o.coupling,
        },
        rail: m.rail(rc, o.q)?,
        cell_c,
        q: o.q,
        mapping: m,
    })
}

/// The length of `cell`'s output wire with `o`, µm: the CMOS net's length
/// times the scale `s` and the length factor.
pub fn length_um(cell: Cell, o: WireOpt, rows: &[Row]) -> Result<f64, String> {
    let row = wire_nets::find(rows, DATA, STAGE_FANOUT)?;
    let len = row.num(match o.q {
        Quantile::Median => "len_med_um",
        Quantile::P90 => "len_p90_um",
    })?;
    Ok(len * Mapping::of(wire_cell(cell))?.scale(o.q) * o.length)
}

/// The coupling factor: 1 plus the coupling share of the stage nets' wire
/// C (an opposite-moving neighbour doubles the coupling part).
pub fn coupling_factor(rows: &[Row]) -> Result<f64, String> {
    let row = wire_nets::find(rows, DATA, STAGE_FANOUT)?;
    Ok(1.0 + row.num("c_coupling_f")? / row.num("c_total_f")?)
}

/// The order the conditions run in: SS −40 °C (the weakest T-gate) and
/// FF 125 °C (the leakiest) first, then the others of [`Cond::all`].
pub fn cond_order() -> Vec<Cond> {
    let first = [
        Cond {
            corner: "SS",
            temp: -40.0,
        },
        Cond {
            corner: "FF",
            temp: 125.0,
        },
    ];
    let mut v = first.to_vec();
    v.extend(Cond::all().into_iter().filter(|c| !first.contains(c)));
    v
}

/// The fixed inputs of the runs.
pub struct Ctx {
    /// The tools directory.
    pub tools: PathBuf,
    /// The #16 benches of every flavor at [`Cond::all`].
    pub benches: Vec<(Flavor, Vec<Bench>)>,
    /// The #94 row (in-cell C).
    pub row: TauRow,
    /// The net summary.
    pub rows: Vec<Row>,
    /// The layer values.
    pub rc: Rc,
}

impl Ctx {
    /// The context for `flavors`, benches built from the #16 cache `vf`
    /// (shifts read).
    pub fn new(
        tools: &Path,
        vf: &mut Cache,
        flavors: &[Flavor],
        row: TauRow,
        rows: Vec<Row>,
    ) -> Result<Ctx, String> {
        let mut benches = Vec::new();
        for &f in flavors {
            benches.push((f, vf::benches(tools, vf, f, &Cond::all())?));
        }
        Ok(Ctx {
            tools: tools.to_path_buf(),
            benches,
            row,
            rows,
            rc: Rc::asap7(),
        })
    }

    /// The bench of flavor `f` at `c`.
    pub fn bench(&self, f: Flavor, c: Cond) -> Option<&Bench> {
        let i = Cond::all().iter().position(|&x| x == c)?;
        self.benches.iter().find(|b| b.0 == f)?.1.get(i)
    }
}

/// One cell run asked for: cell, flavor, condition, supply, ramp.
pub type Want = (Cell, Flavor, Cond, f64, f64);

/// The wired run sets, one [`Results`] per [`WireOpt`].
#[derive(Debug, Default)]
pub struct Sets {
    /// The sets.
    pub sets: Vec<(WireOpt, Results)>,
}

impl Sets {
    /// The set of `o` (empty if none ran).
    pub fn get(&self, o: WireOpt) -> Option<&Results> {
        self.sets.iter().find(|s| s.0 == o).map(|s| &s.1)
    }

    fn get_mut(&mut self, o: WireOpt) -> &mut Results {
        if let Some(i) = self.sets.iter().position(|s| s.0 == o) {
            return &mut self.sets[i].1;
        }
        self.sets.push((o, Results::default()));
        &mut self.sets.last_mut().expect("pushed").1
    }

    /// The run of `w` with `o`.
    pub fn run(&self, o: WireOpt, w: Want) -> Option<&Run> {
        let (cell, f, c, vdd, ramp) = w;
        self.get(o)?.run_with(cell, f, c, &Timing::new(vdd, ramp))
    }
}

/// The margin used of a run with wire `o`, bounded by the dominating p90
/// run where the run itself is missing (see the module notes).
#[derive(Debug, Clone, Copy)]
pub struct Bound<'a>(pub &'a Sets, pub WireOpt);

impl Bound<'_> {
    fn dominating(&self) -> Option<WireOpt> {
        (self.1.q == Quantile::Median).then_some(WireOpt {
            q: Quantile::P90,
            ..self.1
        })
    }

    /// The margin used of `w` (infinite without a run).
    pub fn used(&self, w: Want) -> f64 {
        if let Some(r) = self.0.run(self.1, w) {
            return pick::used(Some(r));
        }
        self.dominating()
            .and_then(|d| self.0.run(d, w))
            .map_or(f64::INFINITY, |r| pick::used(Some(r)))
    }

    /// Whether the run of `w` is known within `limit` (its own or the
    /// dominating one).
    pub fn known_within(&self, w: Want, limit: f64) -> bool {
        self.0.run(self.1, w).is_some() || self.used(w) <= limit
    }

    /// Whether an own finished run of `w` exceeds `limit`.
    pub fn misses(&self, w: Want, limit: f64) -> bool {
        self.0
            .run(self.1, w)
            .is_some_and(|r| r.outcome.is_some() && pick::used(Some(r)) > limit)
    }

    /// The worst [`Bound::used`] of `cells` at (`f`, `vdd`, `ramp`) over
    /// every condition.
    pub fn worst(&self, cells: &[Cell], f: Flavor, vdd: f64, ramp: f64) -> f64 {
        cells
            .iter()
            .flat_map(|&cell| {
                Cond::all()
                    .into_iter()
                    .map(move |c| (cell, f, c, vdd, ramp))
            })
            .map(|w| self.used(w))
            .fold(0.0, f64::max)
    }

    /// The #16 rule with these bounds.
    pub fn eligible(&self, f: Flavor, vdd: f64, ramp: f64) -> bool {
        let cells = &pick::DATAPATH_CELLS;
        self.worst(cells, f, vdd, ramp) <= MARGIN
            && pick::below(vdd).is_some_and(|lo| self.worst(cells, f, lo, ramp) <= 1.0)
    }
}

/// The runs of `want` that [`fill`] makes under the bounds `b` (those not
/// yet known within `limit`), each with the stage wire it carries: its
/// cell's load of `loads` under the cache tag `tag`, at the point and at
/// the droop step alike.
pub fn wired<'a>(
    b: Bound,
    want: &[Want],
    limit: f64,
    tag: &'a str,
    loads: &'a [(Cell, StageLoad)],
) -> Result<Vec<(Want, Option<JobWire<'a>>)>, String> {
    want.iter()
        .filter(|&&w| !b.known_within(w, limit))
        .map(|&w| {
            let l = &loads.iter().find(|l| l.0 == w.0).ok_or("no load")?.1;
            Ok((w, Some((tag, l))))
        })
        .collect()
}

/// The run batches of a candidate (`f`, `vdd`, `ramp`) in the order
/// [`check`] runs them, each with its limit: per cell group of [`groups`],
/// per step of [`steps`], per chunk of [`cond_order`] (two, then four at a
/// time); `None` at the lowest supply.
pub fn batches(f: Flavor, vdd: f64, ramp: f64) -> Option<Vec<(Vec<Want>, f64)>> {
    let steps = steps(vdd)?;
    let order = cond_order();
    let chunks = [&order[..2], &order[2..6], &order[6..10], &order[10..]];
    let mut out = Vec::new();
    for group in groups() {
        for (v, limit) in steps {
            for chunk in chunks {
                let want: Vec<Want> = group
                    .iter()
                    .flat_map(|&cell| chunk.iter().map(move |&c| (cell, f, c, v, ramp)))
                    .collect();
                out.push((want, limit));
            }
        }
    }
    Some(out)
}

/// Run the runs of `want` with wire `o` not yet known within `limit` into
/// `sets`.
pub fn fill(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    o: WireOpt,
    want: &[Want],
    limit: f64,
    log: Log,
) -> Result<(), String> {
    let tag = o.tag();
    let mut loads = Vec::new();
    for cell in Cell::ALL
        .into_iter()
        .filter(|c| want.iter().any(|w| w.0 == *c))
    {
        loads.push((cell, load(cell, o, &ctx.row, &ctx.rows, &ctx.rc)?));
    }
    let mut jobs = Vec::new();
    for (w, wire) in wired(Bound(sets, o), want, limit, &tag, &loads)? {
        let (cell, flavor, cond, vdd, ramp) = w;
        jobs.push(Job {
            bench: ctx.bench(flavor, cond).ok_or("no bench")?,
            cell,
            flavor,
            cond,
            timing: Timing::new(vdd, ramp),
            wire,
        });
    }
    let runs = run_jobs(cache, &jobs, log)?;
    sets.get_mut(o).runs.extend(runs);
    Ok(())
}

/// The supplies a point at `vdd` runs at and the fraction of the
/// tolerances each may use: the point within [`MARGIN`], the droop step
/// (the next lower swept supply) within 1; `None` at the lowest supply.
pub fn steps(vdd: f64) -> Option<[(f64, f64); 2]> {
    Some([(vdd, MARGIN), (pick::below(vdd)?, 1.0)])
}

/// Whether (`f`, `vdd`) passes the rule at `ramp` with wire `o`, running
/// what it needs (see the module notes).
pub fn check(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    o: WireOpt,
    (f, vdd, ramp): (Flavor, f64, f64),
    log: Log,
) -> Result<bool, String> {
    let Some(batches) = batches(f, vdd, ramp) else {
        return Ok(false);
    };
    for (want, limit) in batches {
        fill(ctx, cache, sets, o, &want, limit, log)?;
        let b = Bound(sets, o);
        if want.iter().any(|&w| b.misses(w, limit)) {
            return Ok(false);
        }
    }
    Ok(Bound(sets, o).eligible(f, vdd, ramp))
}

/// A candidate of a search.
#[derive(Debug, Clone, PartialEq)]
pub struct Tried {
    /// The flavor.
    pub flavor: Flavor,
    /// Supply, volts.
    pub vdd: f64,
    /// Its wired TT 25 °C buffer energy per operation (J), or why there
    /// is none (the run could not finish: the candidate is not ranked).
    pub energy: Result<f64, String>,
}

impl Tried {
    /// The candidate as a pick, if it has an energy.
    pub fn pick(&self) -> Option<Pick> {
        self.energy.as_ref().ok().map(|&energy| Pick {
            flavor: self.flavor,
            vdd: self.vdd,
            energy,
        })
    }
}

/// One clock's search with one wire.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    /// The ramp, seconds.
    pub ramp: f64,
    /// The wire.
    pub opt: WireOpt,
    /// The candidates tried, in order: each with its wired TT 25 °C
    /// energy, or why its TT 25 °C buffer run gave none.
    pub tried: Vec<Tried>,
    /// The pick (the last tried, if it passed).
    pub pick: Option<Pick>,
}

/// The search at `ramp` with wire `o` from the #16 results `nowire`.
pub fn search(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    nowire: &Results,
    o: WireOpt,
    ramp: f64,
    log: Log,
) -> Result<Search, String> {
    let cands = pick::candidates(nowire, &[Cell::Buffer], ramp);
    let tt: Vec<Want> = cands
        .iter()
        .map(|&(f, v)| (Cell::Buffer, f, Cond::TYPICAL, v, ramp))
        .collect();
    fill(ctx, cache, sets, o, &tt, f64::NEG_INFINITY, log)?;
    let mut out = Search {
        ramp,
        opt: o,
        tried: Vec::new(),
        pick: None,
    };
    let mut ranked = Vec::new();
    for &(flavor, vdd) in &cands {
        let r = sets.run(o, (Cell::Buffer, flavor, Cond::TYPICAL, vdd, ramp));
        let energy = match r.map(|r| (&r.outcome, &r.error)) {
            Some((Some(x), _)) => Ok(x.per_op()),
            Some((None, e)) => Err(e.clone().unwrap_or_default()),
            None => Err("not run (frozen cache)".into()),
        };
        let t = Tried {
            flavor,
            vdd,
            energy,
        };
        match t.pick() {
            Some(p) => ranked.push(p),
            None => out.tried.push(t),
        }
    }
    ranked.sort_by(|a, b| a.energy.total_cmp(&b.energy));
    for p in ranked.into_iter().take(CANDIDATES) {
        out.tried.push(Tried {
            flavor: p.flavor,
            vdd: p.vdd,
            energy: Ok(p.energy),
        });
        log(&format!(
            "try {} {} V ramp {ramp:e} {}",
            p.flavor.lib(),
            p.vdd,
            o.tag()
        ));
        if check(ctx, cache, sets, o, (p.flavor, p.vdd, ramp), log)? {
            out.pick = Some(p);
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_wire::tests::rows;

    #[test]
    fn options_loads_and_order() {
        let p90 = WireOpt::of(Quantile::P90);
        assert_eq!(p90.tag(), "w=p90");
        let long = WireOpt { length: 2.5, ..p90 };
        assert_eq!(long.tag(), "w=p90 L=2.5");
        assert_eq!(
            WireOpt {
                coupling: 1.5,
                ..p90
            }
            .tag(),
            "w=p90 k=1.5000"
        );
        let row = crate::wire_preset::tau_row(crate::lal2_wire_report::TAU).unwrap();
        let rc = Rc::asap7();
        let and = load(Cell::And, p90, &row, &rows(), &rc).unwrap();
        let cswap = load(Cell::Cswap, p90, &row, &rows(), &rc).unwrap();
        // the CSWAP takes the AND's output wire and its own, wider rails
        assert_eq!(cswap.out, and.out);
        assert!(cswap.rail.c > and.rail.c && cswap.mapping.cell == Cell::Cswap);
        let l = load(Cell::And, long, &row, &rows(), &rc).unwrap();
        assert!((l.out.c / and.out.c - 2.5).abs() < 1e-12);
        assert!((l.out.r / and.out.r - 2.5).abs() < 1e-12);
        assert_eq!(l.rail, and.rail);
        let k = load(
            Cell::And,
            WireOpt {
                coupling: 1.5,
                ..p90
            },
            &row,
            &rows(),
            &rc,
        )
        .unwrap();
        assert!((k.out.c / and.out.c - 1.5).abs() < 1e-12 && k.out.r == and.out.r);
        let len = length_um(Cell::Latch, long, &rows()).unwrap();
        let s = Mapping::of(Cell::And).unwrap().scale(Quantile::P90);
        // p90 length of 1 … 10 µm is 9.1 µm (linear interpolation)
        let p = wire_nets::find(&rows(), DATA, STAGE_FANOUT)
            .unwrap()
            .num("len_p90_um")
            .unwrap();
        assert!((len - p * s * 2.5).abs() < 1e-9);
        // every run of a candidate carries its cell's wire under the tag,
        // at the point and at the droop step: 4 cells × 15 × 2 steps
        let loads: Vec<(Cell, StageLoad)> = pick::DATAPATH_CELLS
            .iter()
            .map(|&c| (c, load(c, p90, &row, &rows(), &rc).unwrap()))
            .collect();
        let sets = Sets::default();
        let tag = p90.tag();
        let mut all = Vec::new();
        for (want, limit) in batches(Flavor::Sram, 0.7, 1e-8).unwrap() {
            for (w, wire) in wired(Bound(&sets, p90), &want, limit, &tag, &loads).unwrap() {
                let (t, l) = wire.expect("a wire on every run");
                assert_eq!(t, "w=p90");
                assert_eq!(l.mapping.cell, w.0);
                assert!(l.out.c > 0.0 && l.cell_c > 0.0);
                all.push((w.0, w.2, w.3, limit));
            }
        }
        assert_eq!(all.len(), 4 * 15 * 2);
        for cell in pick::DATAPATH_CELLS {
            for c in Cond::all() {
                assert!(all.contains(&(cell, c, 0.7, MARGIN)));
                assert!(all.contains(&(cell, c, 0.65, 1.0)));
            }
        }
        assert!(batches(Flavor::Sram, VDDS[0], 1e-8).is_none());
        assert_eq!(groups()[1], [Cell::Cswap]);
        // the droop step: one swept supply lower, the plain tolerance
        assert_eq!(steps(0.7), Some([(0.7, MARGIN), (0.65, 1.0)]));
        assert_eq!(steps(VDDS[0]), None);
        let o = cond_order();
        assert_eq!(o.len(), 15);
        assert_eq!((o[0].corner, o[0].temp), ("SS", -40.0));
        assert!(Cond::all().iter().all(|c| o.contains(c)));
    }

    #[test]
    fn median_bounded_by_p90() {
        let mut sets = Sets::default();
        let med = WireOpt::of(Quantile::Median);
        let p90 = WireOpt::of(Quantile::P90);
        let w: Want = (Cell::And, Flavor::Sram, Cond::TYPICAL, 0.7, 1e-8);
        let b = Bound(&sets, med);
        assert_eq!(b.used(w), f64::INFINITY);
        assert!(!b.known_within(w, 0.5));
        let run = |sw: f64| Run {
            cell: Cell::And,
            flavor: Flavor::Sram,
            cond: Cond::TYPICAL,
            timing: Timing::new(0.7, 1e-8),
            outcome: Some(crate::s2lal_bench::Outcome {
                ops: 1,
                phases: vec![],
                data: Default::default(),
                supply: Default::default(),
                clamps: Default::default(),
                swing_error: sw,
                worst: String::new(),
                track: None,
                devices: None,
                loads: 0.0,
                transistors: 0,
                points: 0,
            }),
            window: Some(0.0),
            rule: None,
            error: None,
        };
        sets.get_mut(p90).runs.push(run(0.012));
        let b = Bound(&sets, med);
        // the p90 run (0.4 of the margin) bounds the missing median run
        assert!((b.used(w) - 0.4).abs() < 1e-12);
        assert!(b.known_within(w, 0.5) && !b.known_within(w, 0.3));
        assert!(!b.misses(w, 0.3));
        // an own run takes precedence and can miss
        sets.get_mut(med).runs.push(run(0.018));
        let b = Bound(&sets, med);
        assert!((b.used(w) - 0.6).abs() < 1e-12 && b.misses(w, 0.5));
        // the p90 set has no dominating set
        assert!(Bound(&sets, p90).dominating().is_none());
    }
}
