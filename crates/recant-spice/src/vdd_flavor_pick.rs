//! The recommendation rule of issue #16 and the energy split
//! ([`crate::vdd_flavor`] measures, [`crate::vdd_flavor_report`] shows).
//!
//! **Pass with margin.** A run passes with margin when it finished and its
//! worst output deviation is at most [`MARGIN`] of the bench's tolerances,
//! both at the sample times ([`SWING_TOL`], every cycle) and over the
//! measurement window ([`TRACK_TOL`]; see [`used`]). The report also
//! shows the whole-run value ([`used_whole`]), which includes the DC
//! operating point at `t = 0`.
//!
//! **Supply margin.** A point (flavor, Vdd) is eligible only if the same
//! cells also pass (plain tolerances) at the next lower swept supply, at
//! every corner and temperature: one swept supply step of droop. So the
//! lowest swept supply is never recommended.
//!
//! **Candidates** are the points eligible on the grid's conditions
//! ([`Cond::grid`]); the sweep completes them at every temperature.
//!
//! **Datapath**, per ramp of [`PICK_RAMPS`]: among the points whose
//! [`DATAPATH_CELLS`] pass with margin at every corner and temperature
//! (and the supply margin), the lowest buffer energy per operation at TT
//! 25 °C. **Clocked latch pair** (the retention proxy, see
//! [`crate::vdd_flavor`]): among the points whose latch pair passes with
//! margin at [`LATCH_RAMP`] at every corner and temperature (and the
//! supply margin), the lowest latch energy per cycle at TT 25 °C.
//!
//! **Energy split** at TT 25 °C: the fit `E = a/T + b·T` (`T` the cycle)
//! through the buffer's energies at the long ramps ([`SPLIT_RAMPS`]),
//! weighted by `1/E²`: the adiabatic dynamic part falls as `RC/T`, the
//! leakage part grows as `P·T`. `b` is the leakage power, `b·T` the
//! leakage part of an operation and `E − b·T` its dynamic part.

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::energy;
use crate::s2lal::Cell;
use crate::s2lal_bench::{Outcome, SWING_TOL, TRACK_TOL};
use crate::tgate_sweep::VDDS;
use crate::vdd_flavor::{Cond, FLAVORS, GRID_RAMPS, LATCH_RAMP, SPLIT_RAMP};
use crate::vdd_flavor_results::{Results, Run};

/// The fraction of the tolerances a pass with margin may use.
pub const MARGIN: f64 = 0.5;

/// The ramps a datapath point is picked for: the reference design's 10 and
/// 100 ns, and the fast point (1 ns).
pub const PICK_RAMPS: [f64; 3] = [GRID_RAMPS[1], GRID_RAMPS[2], GRID_RAMPS[0]];

/// The cells a datapath point must pass (the CSWAP last: the candidate
/// stage runs it only where the others pass).
pub const DATAPATH_CELLS: [Cell; 4] = [Cell::Buffer, Cell::And, Cell::Latch, Cell::Cswap];

/// The ramps of the energy split, seconds.
pub const SPLIT_RAMPS: [f64; 3] = [GRID_RAMPS[1], SPLIT_RAMP, GRID_RAMPS[2]];

fn used_with(run: Option<&Run>, track: &dyn Fn(&Run, &Outcome) -> f64) -> f64 {
    let Some((o, run)) = run.and_then(|r| Some((r.outcome.as_ref()?, r))) else {
        return f64::INFINITY;
    };
    (o.swing_error / SWING_TOL).max(track(run, o) / TRACK_TOL)
}

/// The worst output deviation of `run` as a fraction of its tolerance:
/// the larger of the swing check (every cycle) and the tracking check
/// over the measurement window ([`Run::window`]); 1 or more fails;
/// infinite for a missing run or one that could not finish.
pub fn used(run: Option<&Run>) -> f64 {
    used_with(run, &|r, o| {
        r.window.or(o.track.as_ref().map(|t| t.0)).unwrap_or(0.0)
    })
}

/// [`used`] with the tracking check over the whole run (the warm-up pass
/// and the DC operating point at `t = 0` included).
pub fn used_whole(run: Option<&Run>) -> f64 {
    used_with(run, &|_, o| o.track.as_ref().map_or(0.0, |t| t.0))
}

/// Whether `run` could not finish (a tool error, not a functional result).
pub fn errored(run: Option<&Run>) -> bool {
    run.is_some_and(|r| r.error.is_some())
}

/// The clocks of a point: `vdd`, `ramp` and the clock `shape` (the rule
/// of #16 uses the trapezoid; issue #274 applies it with the harmonic
/// banks).
pub fn clocks(vdd: f64, ramp: f64, shape: &Shape) -> Timing {
    Timing::new(vdd, ramp).with_shape(*shape)
}

/// The largest [`used`] of `cell` at flavor `f`, `vdd`, `ramp` with clock
/// `shape` over `conds` (infinite if any run is missing or failed).
pub fn worst_used(
    r: &Results,
    shape: &Shape,
    cell: Cell,
    conds: &[Cond],
    f: Flavor,
    vdd: f64,
    ramp: f64,
) -> f64 {
    let t = clocks(vdd, ramp, shape);
    conds
        .iter()
        .map(|&c| used(r.run_with(cell, f, c, &t)))
        .fold(0.0, f64::max)
}

/// The next lower swept supply.
pub fn below(vdd: f64) -> Option<f64> {
    VDDS.iter().rev().copied().find(|&v| v < vdd - 1e-9)
}

/// Whether `cells` at (`f`, `vdd`, `ramp`) with clock `shape` pass with
/// margin at every condition of `conds` and plainly there at the next
/// lower supply.
pub fn eligible(
    r: &Results,
    shape: &Shape,
    cells: &[Cell],
    conds: &[Cond],
    f: Flavor,
    vdd: f64,
    ramp: f64,
) -> bool {
    let all = |v: f64, frac: f64| {
        cells
            .iter()
            .all(|&cell| worst_used(r, shape, cell, conds, f, v, ramp) <= frac)
    };
    all(vdd, MARGIN) && below(vdd).is_some_and(|lo| all(lo, 1.0))
}

/// The energy per operation of `cell` at TT 25 °C with clock `shape`,
/// joules.
pub fn typical_energy(
    r: &Results,
    shape: &Shape,
    cell: Cell,
    f: Flavor,
    vdd: f64,
    ramp: f64,
) -> Option<f64> {
    let run = r.run_with(cell, f, Cond::TYPICAL, &clocks(vdd, ramp, shape))?;
    run.outcome.as_ref().map(Outcome::per_op)
}

/// A recommended point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    /// The flavor.
    pub flavor: Flavor,
    /// Supply, volts.
    pub vdd: f64,
    /// The objective's energy at TT 25 °C, joules.
    pub energy: f64,
}

/// The points eligible for `cells` at `ramp` with clock `shape` over
/// `conds`, lowest TT 25 °C energy of `cells[0]` first.
fn ranked(r: &Results, shape: &Shape, cells: &[Cell], conds: &[Cond], ramp: f64) -> Vec<Pick> {
    let mut v: Vec<Pick> = FLAVORS
        .iter()
        .flat_map(|&f| VDDS.map(|vdd| (f, vdd)))
        .filter(|&(f, vdd)| eligible(r, shape, cells, conds, f, vdd, ramp))
        .filter_map(|(f, vdd)| {
            Some(Pick {
                flavor: f,
                vdd,
                energy: typical_energy(r, shape, cells[0], f, vdd, ramp)?,
            })
        })
        .collect();
    v.sort_by(|a, b| a.energy.total_cmp(&b.energy));
    v
}

/// The points eligible for `cells` at `ramp` on the grid's conditions
/// ([`Cond::grid`]), best first: the candidates the sweep completes.
pub fn candidates(r: &Results, cells: &[Cell], ramp: f64) -> Vec<(Flavor, f64)> {
    ranked(r, &Shape::Trapezoid, cells, &Cond::grid(), ramp)
        .into_iter()
        .map(|p| (p.flavor, p.vdd))
        .collect()
}

/// The best point for `cells` at `ramp` with clock `shape` over every
/// corner and temperature.
pub fn best(r: &Results, shape: &Shape, cells: &[Cell], ramp: f64) -> Option<Pick> {
    ranked(r, shape, cells, &Cond::all(), ramp).first().copied()
}

/// The datapath pick at `ramp` (see the module notes).
pub fn datapath(r: &Results, ramp: f64) -> Option<Pick> {
    best(r, &Shape::Trapezoid, &DATAPATH_CELLS, ramp)
}

/// The best point at `ramp` on the datapath cells without the CSWAP: the
/// provisional pick where the CSWAP runs are not complete.
pub fn provisional(r: &Results, ramp: f64) -> Option<Pick> {
    best(
        r,
        &Shape::Trapezoid,
        &DATAPATH_CELLS[..DATAPATH_CELLS.len() - 1],
        ramp,
    )
}

/// The clocked latch pair pick (see the module notes).
pub fn latch_pair(r: &Results) -> Option<Pick> {
    best(r, &Shape::Trapezoid, &[Cell::Latch], LATCH_RAMP)
}

/// The fit `E = a/T + b·T` (see the module notes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// The dynamic coefficient, J·s.
    pub a: f64,
    /// The leakage power, W.
    pub b: f64,
    /// The largest relative residual of the fitted points.
    pub residual: f64,
}

/// The energy split of the buffer at flavor `f` and `vdd`, TT 25 °C.
pub fn split(r: &Results, f: Flavor, vdd: f64) -> Option<Split> {
    let (mut t, mut e) = (Vec::new(), Vec::new());
    for ramp in SPLIT_RAMPS {
        let run = r.run(Cell::Buffer, f, Cond::TYPICAL, vdd, ramp)?;
        t.push(run.timing.cycle());
        e.push(run.outcome.as_ref()?.per_op());
    }
    let inv: Vec<f64> = t.iter().map(|x| 1.0 / x).collect();
    let w: Vec<f64> = e.iter().map(|x| 1.0 / (x * x)).collect();
    let fit = energy::lsq2(&inv, &t, &e, &w)?;
    let [a, b] = fit.p;
    let residual = t
        .iter()
        .zip(&e)
        .map(|(x, y)| ((a / x + b * x - y) / y).abs())
        .fold(0.0, f64::max);
    Some(Split { a, b, residual })
}

/// `(dynamic, leakage)` energy of one operation of cycle `cycle` (s) with
/// total `total` (J) under the split `l`.
pub fn parts(l: &Split, total: f64, cycle: f64) -> (f64, f64) {
    let leak = l.b * cycle;
    (total - leak, leak)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clocks::Timing;
    use crate::energy::Flow;

    fn outcome(per_op: f64, swing: f64) -> Outcome {
        Outcome {
            ops: 1,
            phases: vec![Flow {
                delivered: per_op,
                returned: 0.0,
            }],
            data: Flow::default(),
            supply: Flow::default(),
            clamps: Flow::default(),
            swing_error: swing,
            worst: String::new(),
            track: Some((swing, String::new())),
            devices: None,
            loads: 0.0,
            transistors: 0,
            points: 0,
        }
    }

    /// Every cell of `cells` at every condition, flavor `f`, `vdd`, `ramp`.
    fn grid(r: &mut Results, cells: &[Cell], f: Flavor, vdd: f64, ramp: f64, e: f64, sw: f64) {
        for &cell in cells {
            for c in Cond::all() {
                r.runs.push(Run {
                    cell,
                    flavor: f,
                    cond: c,
                    timing: Timing::new(vdd, ramp),
                    outcome: Some(outcome(e, sw)),
                    window: None,
                    rule: None,
                    error: None,
                });
            }
        }
    }

    #[test]
    fn picks_the_cheapest_point_that_passes_everywhere() {
        let ramp = GRID_RAMPS[2];
        let mut r = Results::default();
        let cells = DATAPATH_CELLS;
        // RVT passes at 0.45 and 0.50 V; LVT at 0.50 V costs more
        grid(&mut r, &cells, Flavor::Rvt, 0.45, ramp, 2e-18, 0.0);
        grid(&mut r, &cells, Flavor::Rvt, 0.50, ramp, 3e-18, 0.0);
        grid(&mut r, &cells, Flavor::Lvt, 0.45, ramp, 9e-18, 0.0);
        grid(&mut r, &cells, Flavor::Lvt, 0.50, ramp, 10e-18, 0.0);
        let p = datapath(&r, ramp).unwrap();
        assert_eq!((p.flavor, p.vdd), (Flavor::Rvt, 0.50));
        // RVT 0.45 V has no lower point, so no supply margin
        assert!(!eligible(
            &r,
            &Shape::Trapezoid,
            &cells,
            &Cond::all(),
            Flavor::Rvt,
            0.45,
            ramp
        ));
        // one corner of the RVT 0.50 V AND fails: LVT 0.50 V wins
        let i = r
            .runs
            .iter()
            .position(|x| {
                (x.cell, x.flavor, x.timing.vdd, x.cond.corner, x.cond.temp)
                    == (Cell::And, Flavor::Rvt, 0.50, "SS", -40.0)
            })
            .unwrap();
        r.runs[i].outcome = None;
        let p = datapath(&r, ramp).unwrap();
        assert_eq!((p.flavor, p.vdd), (Flavor::Lvt, 0.50));
        // a deviation beyond the margin (but within tolerance) fails too
        r.runs[i].outcome = Some(outcome(3e-18, 0.6 * SWING_TOL));
        assert_eq!(datapath(&r, ramp).unwrap().flavor, Flavor::Lvt);
        r.runs[i].outcome = Some(outcome(3e-18, 0.4 * SWING_TOL));
        assert_eq!(datapath(&r, ramp).unwrap().flavor, Flavor::Rvt);
        // the supply step below may use the whole tolerance, not more
        let j = r
            .runs
            .iter()
            .position(|x| (x.flavor, x.timing.vdd) == (Flavor::Rvt, 0.45))
            .unwrap();
        r.runs[j].outcome = Some(outcome(2e-18, 1.1 * SWING_TOL));
        assert_eq!(datapath(&r, ramp).unwrap().flavor, Flavor::Lvt);
        // the latch alone still passes at RVT 0.45 V, so its pick keeps RVT
        let rp = latch_pair(&r).map(|p| (p.flavor, p.vdd));
        assert_eq!(rp, Some((Flavor::Rvt, 0.50)));
        let c = candidates(&r, &[Cell::Buffer], ramp);
        assert_eq!(c, [(Flavor::Lvt, 0.50)]);
    }

    #[test]
    fn split_adds_up_and_keeps_the_leakage() {
        // E = a/T + 300 pW · T at every split ramp
        let mut r = Results::default();
        for ramp in SPLIT_RAMPS {
            let t = Timing::new(0.5, ramp);
            let e = 5e-27 / t.cycle() + 300e-12 * t.cycle();
            grid(&mut r, &[Cell::Buffer], Flavor::Sram, 0.5, ramp, e, 0.0);
        }
        let l = split(&r, Flavor::Sram, 0.5).unwrap();
        assert!((l.a / 5e-27 - 1.0).abs() < 1e-9 && (l.b / 300e-12 - 1.0).abs() < 1e-9);
        assert!(l.residual < 1e-9, "{l:?}");
        let cycle = Timing::new(0.5, 1e-7).cycle();
        let total = 5e-27 / cycle + 300e-12 * cycle;
        let (dynamic, leak) = parts(&l, total, cycle);
        assert!((leak / (300e-12 * cycle) - 1.0).abs() < 1e-9, "{leak}");
        assert!((dynamic / (5e-27 / cycle) - 1.0).abs() < 1e-6, "{dynamic}");
        assert!((dynamic + leak - total).abs() < 1e-30);
    }

    #[test]
    fn used_reads_both_checks_and_the_window() {
        assert_eq!(used(None), f64::INFINITY);
        let mut o = outcome(1e-18, 0.0);
        o.track = Some((0.05, String::new()));
        let mut run = Run {
            cell: Cell::Latch,
            flavor: Flavor::Sram,
            cond: Cond::TYPICAL,
            timing: Timing::new(0.6, 1e-7),
            outcome: Some(o),
            window: None,
            rule: None,
            error: None,
        };
        assert!((used(Some(&run)) - 0.5).abs() < 1e-12);
        run.window = Some(0.02);
        assert!((used(Some(&run)) - 0.2).abs() < 1e-12);
        // the whole-run value keeps the t = 0 point
        assert!((used_whole(Some(&run)) - 0.5).abs() < 1e-12);
        assert!(!errored(Some(&run)));
        run.outcome = None;
        run.error = Some("ngspice: timestep too small".into());
        assert_eq!(used(Some(&run)), f64::INFINITY);
        assert!(errored(Some(&run)));
    }
}
