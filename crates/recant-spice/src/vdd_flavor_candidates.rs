//! The candidate stage of the Vdd × flavor sweep (issue #16): from the grid
//! of [`crate::vdd_flavor`], complete the best points of each clock at
//! every corner and temperature until one passes the rule of
//! [`crate::vdd_flavor_pick`], then measure the picks further.
//!
//! **Datapath**, per ramp of [`pick::PICK_RAMPS`]: for each grid candidate
//! in rank order (at most [`CANDIDATES`]), the buffer, AND and latch at
//! every corner and every temperature of [`TEMPS`], at the point and one
//! supply step below; if those pass, the CSWAP the same way (the point
//! before its droop step, skipped once a finished CSWAP run of the point
//! misses the margin). **Clocked
//! latch pair:** the latch alone at [`LATCH_RAMP`]. **At the picks:** the
//! DC leakage at TT 25 °C, and the datapath cells once with the harmonic
//! clock of #269 ([`HARMONIC_ORDER`], plain bank) at [`HARMONIC_CONDS`],
//! as a check of the trapezoid results (the waveform loss itself is #269's).
//!
//! [`Selection`] splits the work across processes: the grid by flavor,
//! then the candidates by clock (each clock's choices depend only on the
//! grid and its own runs), then one pass over the joined caches.

use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::harmonic::Bank;
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::s2lal_leakage;
use crate::vdd_flavor::{self as vf, Cond, FLAVORS, LATCH_RAMP};
use crate::vdd_flavor_pick::{self as pick, Pick};
use crate::vdd_flavor_results::Results;
use crate::vdd_flavor_runs::{Job, Log, run_jobs};

/// Most candidates tried per clock before the sweep gives up on a pick.
pub const CANDIDATES: usize = 6;

/// The order of the plain harmonic bank of the check at the picks.
pub const HARMONIC_ORDER: usize = 9;

/// The conditions of the harmonic check: typical and the weakest T-gate.
pub const HARMONIC_CONDS: [Cond; 2] = [
    Cond::TYPICAL,
    Cond {
        corner: "SS",
        temp: -40.0,
    },
];

/// What one process runs.
#[derive(Debug, Clone, PartialEq)]
pub enum Selection {
    /// The grid of these flavors only.
    Grid(Vec<Flavor>),
    /// The grid (from the cache) and the candidates of these pick ramps
    /// (the latch pair goes with [`LATCH_RAMP`]); with `false`, without the
    /// CSWAP (the picks are then provisional: [`pick::provisional`]).
    Ramps(Vec<f64>, bool),
    /// Everything.
    All,
}

/// The harmonic clocks of the check at `vdd` and `ramp`.
pub fn harmonic(vdd: f64, ramp: f64) -> Timing {
    Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(HARMONIC_ORDER)))
}

/// Run `cells` of flavor `f` at `vdd` (and one supply step below, if
/// `droop`) with `timing(v)` at `conds`, where not yet in `r`.
#[allow(clippy::too_many_arguments)]
fn fill(
    tools: &Path,
    cache: &mut Cache,
    r: &mut Results,
    f: Flavor,
    vdds: &[f64],
    conds: &[Cond],
    cells: &[Cell],
    timing: &dyn Fn(f64) -> Timing,
    log: Log,
) -> Result<(), String> {
    let bs = vf::benches(tools, cache, f, conds)?;
    let mut jobs = Vec::new();
    for (b, &c) in bs.iter().zip(conds) {
        for &v in vdds {
            for &cell in cells {
                let t = timing(v);
                if r.run_with(cell, f, c, &t).is_none() {
                    jobs.push(Job {
                        bench: b,
                        cell,
                        flavor: f,
                        cond: c,
                        timing: t,
                    });
                }
            }
        }
    }
    r.runs.extend(run_jobs(cache, &jobs, log)?);
    Ok(())
}

fn with_droop(vdd: f64) -> Vec<f64> {
    [Some(vdd), pick::below(vdd)]
        .into_iter()
        .flatten()
        .collect()
}

/// Whether a finished run of `cell` at (`f`, `vdd`, `ramp`) already uses
/// more than the margin, so the point cannot pass.
fn misses(r: &Results, cell: Cell, f: Flavor, vdd: f64, ramp: f64) -> bool {
    Cond::all()
        .into_iter()
        .filter_map(|c| r.run(cell, f, c, vdd, ramp))
        .any(|x| x.outcome.is_some() && pick::used(Some(x)) > pick::MARGIN)
}

/// Complete the candidates of `cells` at `ramp` until one passes.
fn candidates(
    tools: &Path,
    cache: &mut Cache,
    r: &mut Results,
    cells: &[Cell],
    ramp: f64,
    cswap: bool,
    log: Log,
) -> Result<Option<Pick>, String> {
    let (cheap, last) = match cells.split_last() {
        Some((&Cell::Cswap, rest)) => (rest, cswap.then_some(Cell::Cswap)),
        _ => (cells, None),
    };
    let cells = if last.is_some() { cells } else { cheap };
    let all = Cond::all();
    let trap = |v: f64| Timing::new(v, ramp);
    for (f, vdd) in pick::candidates(r, &cells[..1], ramp)
        .into_iter()
        .take(CANDIDATES)
    {
        let vdds = with_droop(vdd);
        fill(tools, cache, r, f, &vdds, &all, cheap, &trap, log)?;
        if let Some(c) = last
            && pick::eligible(r, cheap, &all, f, vdd, ramp)
        {
            // the point first, then its droop step, each only while no
            // finished run of the point already misses the margin
            for v in &vdds {
                if misses(r, c, f, vdd, ramp) {
                    break;
                }
                fill(tools, cache, r, f, &[*v], &all, &[c], &trap, log)?;
            }
        }
        if let Some(p) = pick::best(r, cells, ramp) {
            return Ok(Some(p));
        }
    }
    Ok(pick::best(r, cells, ramp))
}

/// The leakage of `cell` at the pick `p`, TT 25 °C, into `r`.
fn leak(
    tools: &Path,
    cache: &mut Cache,
    r: &mut Results,
    cell: Cell,
    p: Pick,
) -> Result<(), String> {
    if r.leak
        .iter()
        .any(|l| (l.0, l.1, l.2) == (cell, p.flavor, p.vdd))
    {
        return Ok(());
    }
    let b = vf::bench(tools, cache, p.flavor, Cond::TYPICAL)?;
    let k = format!("vf leak {} {} {}", cell.name(), p.flavor.lib(), p.vdd);
    let l = cache.leak(&k, || s2lal_leakage::cell(b.tools(), &b.setup, cell, p.vdd))?;
    r.leak.push((cell, p.flavor, p.vdd, l));
    Ok(())
}

/// Run the selection `sel` (see [`Selection`]).
pub fn run_all(
    tools: &Path,
    cache: &mut Cache,
    sel: &Selection,
    log: Log,
) -> Result<Results, String> {
    let mut r = Results::default();
    let flavors = match sel {
        Selection::Grid(fs) => fs.clone(),
        _ => FLAVORS.to_vec(),
    };
    for f in flavors {
        vf::run_grid(tools, cache, f, &mut r, log)?;
    }
    let (ramps, cswap) = match sel {
        Selection::Grid(_) => return Ok(r),
        Selection::Ramps(rs, cswap) => (rs.clone(), *cswap),
        Selection::All => (pick::PICK_RAMPS.to_vec(), true),
    };
    for &ramp in pick::PICK_RAMPS.iter().filter(|x| ramps.contains(x)) {
        let cells = &pick::DATAPATH_CELLS;
        candidates(tools, cache, &mut r, cells, ramp, cswap, log)?;
        let Some(p) = pick::datapath(&r, ramp).or(pick::provisional(&r, ramp)) else {
            continue;
        };
        leak(tools, cache, &mut r, Cell::Buffer, p)?;
        let h = |v: f64| harmonic(v, ramp);
        let cells = &pick::DATAPATH_CELLS[..3];
        fill(
            tools,
            cache,
            &mut r,
            p.flavor,
            &[p.vdd],
            &HARMONIC_CONDS,
            cells,
            &h,
            log,
        )?;
    }
    if ramps.contains(&LATCH_RAMP)
        && let Some(p) = candidates(tools, cache, &mut r, &[Cell::Latch], LATCH_RAMP, true, log)?
    {
        leak(tools, cache, &mut r, Cell::Latch, p)?;
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tgate_sweep::TEMPS;

    #[test]
    fn selection_and_checks() {
        assert!(HARMONIC_CONDS.iter().all(|c| Cond::all().contains(c)));
        assert!(TEMPS.len() == 5 && pick::PICK_RAMPS.contains(&LATCH_RAMP));
        assert_eq!(with_droop(0.4), [0.4]);
        assert_eq!(with_droop(0.55), [0.55, 0.5]);
        assert_eq!(harmonic(0.6, 1e-8).shape.label(), "N=9");
        assert_eq!(pick::DATAPATH_CELLS.last(), Some(&Cell::Cswap));
        // a point with one finished run beyond the margin misses; a
        // missing or within-margin run does not
        let mut r = Results::default();
        let o = |sw: f64| crate::s2lal_bench::Outcome {
            ops: 1,
            phases: vec![crate::energy::Flow::default(); 8],
            data: Default::default(),
            supply: Default::default(),
            clamps: Default::default(),
            swing_error: sw,
            worst: String::new(),
            track: Some((0.0, String::new())),
            devices: None,
            loads: 0.0,
            transistors: 0,
            points: 0,
        };
        let run = |c: Cond, sw: f64| crate::vdd_flavor_results::Run {
            cell: Cell::Cswap,
            flavor: Flavor::Rvt,
            cond: c,
            timing: Timing::new(0.65, 1e-9),
            outcome: Some(o(sw)),
            window: Some(0.0),
            error: None,
        };
        r.runs.push(run(Cond::TYPICAL, 0.01));
        assert!(!misses(&r, Cell::Cswap, Flavor::Rvt, 0.65, 1e-9));
        r.runs.push(run(HARMONIC_CONDS[1], 0.0162));
        assert!(misses(&r, Cell::Cswap, Flavor::Rvt, 0.65, 1e-9));
        assert!(!misses(&r, Cell::Cswap, Flavor::Rvt, 0.70, 1e-9));
    }
}
