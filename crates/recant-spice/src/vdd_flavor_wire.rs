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
//! factor scales the output wire's R and C (the maximum stage wire,
//! [`max_length`]); a coupling factor scales its C only ([`coupling`]).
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
use crate::vdd_flavor_runs::{Job, Log, run_jobs};
use crate::wire::{Rc, Wire};
use crate::wire_nets::{self, DATA, Row};

/// Most candidates tried per clock and wire: every point of the grid (a
/// rejection stops at its first run beyond the limit, so it is cheap).
pub const CANDIDATES: usize = FLAVORS.len() * VDDS.len();

/// The cells checked before the CSWAP (the CSWAP runs only where they pass).
pub const CHEAP: [Cell; 3] = [Cell::Buffer, Cell::And, Cell::Latch];

/// The length factors the maximum-wire search tries first (then it halves
/// the bracket [`BISECTIONS`] times).
pub const LENGTHS: [f64; 4] = [2.0, 4.0, 8.0, 16.0];

/// Bisections of the maximum-wire bracket (geometric).
pub const BISECTIONS: usize = 2;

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
    let b = Bound(sets, o);
    let mut jobs = Vec::new();
    for &w in want.iter().filter(|&&w| !b.known_within(w, limit)) {
        let (cell, flavor, cond, vdd, ramp) = w;
        let bench = ctx.bench(flavor, cond).ok_or("no bench")?;
        let l = &loads.iter().find(|l| l.0 == cell).ok_or("no load")?.1;
        jobs.push(Job {
            bench,
            cell,
            flavor,
            cond,
            timing: Timing::new(vdd, ramp),
            wire: Some((&tag, l)),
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
    let Some(steps) = steps(vdd) else {
        return Ok(false);
    };
    let order = cond_order();
    let chunks = [&order[..2], &order[2..6], &order[6..10], &order[10..]];
    for group in [&CHEAP[..], &[Cell::Cswap]] {
        for (v, limit) in steps {
            for chunk in chunks {
                let want: Vec<Want> = group
                    .iter()
                    .flat_map(|&cell| chunk.iter().map(move |&c| (cell, f, c, v, ramp)))
                    .collect();
                fill(ctx, cache, sets, o, &want, limit, log)?;
                let b = Bound(sets, o);
                if want.iter().any(|&w| b.misses(w, limit)) {
                    return Ok(false);
                }
            }
        }
    }
    Ok(Bound(sets, o).eligible(f, vdd, ramp))
}

/// One clock's search with one wire.
#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    /// The ramp, seconds.
    pub ramp: f64,
    /// The wire.
    pub opt: WireOpt,
    /// The candidates tried, in order, with their wired TT 25 °C energy.
    pub tried: Vec<Pick>,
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
    let mut ranked: Vec<Pick> = cands
        .iter()
        .filter_map(|&(flavor, vdd)| {
            let r = sets.run(o, (Cell::Buffer, flavor, Cond::TYPICAL, vdd, ramp))?;
            Some(Pick {
                flavor,
                vdd,
                energy: r.outcome.as_ref()?.per_op(),
            })
        })
        .collect();
    ranked.sort_by(|a, b| a.energy.total_cmp(&b.energy));
    let mut out = Search {
        ramp,
        opt: o,
        tried: Vec::new(),
        pick: None,
    };
    for p in ranked.into_iter().take(CANDIDATES) {
        out.tried.push(p);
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

/// The binding runs of a pick: per cell, the condition with the largest
/// margin used at the point (limit [`MARGIN`]) and at its droop step (limit
/// 1), with wire `o`.
pub fn binding(sets: &Sets, o: WireOpt, p: Pick, ramp: f64) -> Vec<(Want, f64)> {
    let b = Bound(sets, o);
    let mut out = Vec::new();
    for (v, limit) in steps(p.vdd).into_iter().flatten() {
        for cell in pick::DATAPATH_CELLS {
            let worst = Cond::all()
                .into_iter()
                .map(|c| (cell, p.flavor, c, v, ramp))
                .max_by(|&x, &y| b.used(x).total_cmp(&b.used(y)));
            out.extend(worst.map(|w| (w, limit)));
        }
    }
    out
}

/// The binding runs of `p` with wire `o`, run again with `probe`: whether
/// all stay within their limits, and the worst fraction of its limit used.
pub fn probe(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (o, p, ramp): (WireOpt, Pick, f64),
    probe: WireOpt,
    log: Log,
) -> Result<(bool, f64), String> {
    let bind = binding(sets, o, p, ramp);
    let want: Vec<Want> = bind.iter().map(|b| b.0).collect();
    fill(ctx, cache, sets, probe, &want, f64::NEG_INFINITY, log)?;
    let b = Bound(sets, probe);
    let worst = bind
        .iter()
        .map(|&(w, limit)| b.used(w) / limit)
        .fold(0.0, f64::max);
    Ok((worst <= 1.0, worst))
}

/// The maximum-wire search at a pick: each length factor tried and its
/// worst fraction of the limit; the longest that passed.
#[derive(Debug, Clone, PartialEq)]
pub struct Longest {
    /// `(length factor, worst fraction of its limit)`, in the order run.
    pub tried: Vec<(f64, f64)>,
    /// The longest factor that passed (1: the pick's own wire).
    pub pass: f64,
    /// The shortest that failed, if any.
    pub fail: Option<f64>,
}

/// The longest output wire (a factor on `o`'s) at which the binding runs
/// of the pick `p` stay within their limits: [`LENGTHS`] until one fails,
/// then [`BISECTIONS`] geometric bisections.
pub fn max_length(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (o, p, ramp): (WireOpt, Pick, f64),
    log: Log,
) -> Result<Longest, String> {
    let mut out = Longest {
        tried: Vec::new(),
        pass: 1.0,
        fail: None,
    };
    let mut at = |k: f64, out: &mut Longest| -> Result<bool, String> {
        let (ok, worst) = probe(
            ctx,
            cache,
            sets,
            (o, p, ramp),
            WireOpt { length: k, ..o },
            log,
        )?;
        out.tried.push((k, worst));
        if ok {
            out.pass = out.pass.max(k);
        } else {
            out.fail = Some(out.fail.map_or(k, |f| f.min(k)));
        }
        Ok(ok)
    };
    for k in LENGTHS {
        if !at(k, &mut out)? {
            break;
        }
    }
    for _ in 0..BISECTIONS {
        let Some(f) = out.fail else { break };
        let mid = ((out.pass * f).sqrt() * 100.0).round() / 100.0;
        if mid <= out.pass || mid >= f {
            break;
        }
        at(mid, &mut out)?;
    }
    Ok(out)
}

/// The binding runs of `p` with the coupling factor on `o`'s wire C:
/// `(factor, within limits, worst fraction of the limit)`.
pub fn coupling(
    ctx: &Ctx,
    cache: &mut Cache,
    sets: &mut Sets,
    (o, p, ramp): (WireOpt, Pick, f64),
    log: Log,
) -> Result<(f64, bool, f64), String> {
    let k = coupling_factor(&ctx.rows)?;
    let (ok, worst) = probe(
        ctx,
        cache,
        sets,
        (o, p, ramp),
        WireOpt { coupling: k, ..o },
        log,
    )?;
    Ok((k, ok, worst))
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
