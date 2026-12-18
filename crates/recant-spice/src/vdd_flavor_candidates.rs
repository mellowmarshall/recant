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
//! DC leakage at TT 25 °C. **With the harmonic clocks** (issue #274): the
//! same rule and candidate stage once per bank of [`harmonic_banks`] (the
//! N = 9 banks of #269, plain and Lanczos-windowed), starting from the
//! trapezoid grid's rank order, so a pick that fails with a bank is
//! replaced by the next point that passes with it; the trapezoid pick's
//! whole run set (every cell, condition and the droop step) is run first
//! with each bank, with no early stop.
//!
//! [`Selection`] splits the work across processes: the grid by flavor,
//! then the candidates by clock (each clock's choices depend only on the
//! grid and its own runs), then one pass over the joined caches.

use std::path::Path;

use crate::asap7::Flavor;
use crate::bank_card_key::model_text;
use crate::clocks::{Shape, Timing};
use crate::harmonic::Bank;
use crate::lal2_chain_jobs::run_key;
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::s2lal_leakage;
use crate::s2lal_sweep::Bench;
use crate::vdd_flavor::{self as vf, Cond, FLAVORS, LATCH_RAMP};
use crate::vdd_flavor_pick::{self as pick, Pick};
use crate::vdd_flavor_results::Results;
use crate::vdd_flavor_runs::{Job, Log, WORKERS, run_jobs};

/// Most candidates tried per clock before the sweep gives up on a pick.
pub const CANDIDATES: usize = 6;

/// The order of the harmonic banks of the margin check (#269's N = 9).
pub const HARMONIC_ORDER: usize = 9;

/// The banks the datapath picks are re-checked with (issue #274): plain
/// and Lanczos-windowed, both of order [`HARMONIC_ORDER`].
pub fn harmonic_banks() -> [Bank; 2] {
    [Bank::ideal(HARMONIC_ORDER), Bank::lanczos(HARMONIC_ORDER)]
}

/// What one process runs.
#[derive(Debug, Clone, PartialEq)]
pub enum Selection {
    /// The grid of these flavors only.
    Grid(Vec<Flavor>),
    /// The grid (from the cache) and the candidates of these pick ramps
    /// (the latch pair goes with [`LATCH_RAMP`]); with `false`, without the
    /// CSWAP (the picks are then provisional: [`pick::provisional`]); the
    /// harmonic stage with the bank of [`harmonic_banks`] at this index
    /// only (`None`: every bank), so two processes can share one pick.
    Ramps(Vec<f64>, bool, Option<usize>),
    /// Everything.
    All,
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
                        wire: None,
                    });
                }
            }
        }
    }
    r.runs.extend(run_jobs(cache, &jobs, log)?);
    Ok(())
}

/// Whether a finished run of `cell` at (`f`, `vdd`, `ramp`) with clock
/// `shape` already uses more than `limit` of the tolerances, so the point
/// cannot pass.
fn misses(
    r: &Results,
    shape: &Shape,
    cell: Cell,
    f: Flavor,
    vdd: f64,
    ramp: f64,
    limit: f64,
) -> bool {
    let t = pick::clocks(vdd, ramp, shape);
    Cond::all()
        .into_iter()
        .filter_map(|c| r.run_with(cell, f, c, &t))
        .any(|x| x.outcome.is_some() && pick::used(Some(x)) > limit)
}

/// Run `cell` at (`f`, `vdd`, `ramp`) with clock `shape` at every
/// condition, [`WORKERS`] conditions at a time, while no finished run
/// uses more than `limit`; whether none does.
#[allow(clippy::too_many_arguments)]
fn fill_until(
    tools: &Path,
    cache: &mut Cache,
    r: &mut Results,
    shape: &Shape,
    (f, vdd, ramp): (Flavor, f64, f64),
    cell: Cell,
    limit: f64,
    log: Log,
) -> Result<bool, String> {
    let t = |v: f64| pick::clocks(v, ramp, shape);
    for conds in Cond::all().chunks(WORKERS) {
        if misses(r, shape, cell, f, vdd, ramp, limit) {
            return Ok(false);
        }
        fill(tools, cache, r, f, &[vdd], conds, &[cell], &t, log)?;
    }
    Ok(!misses(r, shape, cell, f, vdd, ramp, limit))
}

/// Complete the candidates of `cells` at `ramp` with clock `shape` until
/// one passes: per candidate in the grid's rank order, the cheap cells at
/// the point (within [`pick::MARGIN`]) and at its droop step (within the
/// plain tolerance), then the CSWAP the same way if the cheap cells are
/// eligible; each run set stops at the first finished run beyond its
/// limit.
#[allow(clippy::too_many_arguments)]
fn candidates(
    tools: &Path,
    cache: &mut Cache,
    r: &mut Results,
    shape: &Shape,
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
    for (f, vdd) in pick::candidates(r, &cells[..1], ramp)
        .into_iter()
        .take(CANDIDATES)
    {
        let steps: Vec<(f64, f64)> = [
            Some((vdd, pick::MARGIN)),
            pick::below(vdd).map(|v| (v, 1.0)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let groups = [cheap, last.as_slice()];
        'point: for (k, group) in groups.iter().enumerate() {
            if k > 0 && !pick::eligible(r, shape, cheap, &all, f, vdd, ramp) {
                break;
            }
            for &(v, limit) in &steps {
                for &cell in group.iter() {
                    if !fill_until(tools, cache, r, shape, (f, v, ramp), cell, limit, log)? {
                        break 'point;
                    }
                }
            }
        }
        if let Some(p) = pick::best(r, shape, cells, ramp) {
            return Ok(Some(p));
        }
    }
    Ok(pick::best(r, shape, cells, ramp))
}

/// The cache key of DC leakage for `cell` on bench `b` (`f` at `vdd`),
/// fingerprinting the portable leakage deck and calibrated model text.
pub fn leak_key(b: &Bench, cell: Cell, f: Flavor, vdd: f64) -> Result<String, String> {
    let base = format!("vf leak {} {} {}", cell.name(), f.lib(), vdd);
    let deck = s2lal_leakage::key_deck(b.tools(), &b.setup, cell, vdd);
    let model = model_text(b.tools())?;
    Ok(run_key(&base, &deck, &model))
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
    let k = leak_key(&b, cell, p.flavor, p.vdd)?;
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
        Selection::Ramps(rs, cswap, _) => (rs.clone(), *cswap),
        Selection::All => (pick::PICK_RAMPS.to_vec(), true),
    };
    for &ramp in pick::PICK_RAMPS.iter().filter(|x| ramps.contains(x)) {
        let cells = &pick::DATAPATH_CELLS;
        candidates(
            tools,
            cache,
            &mut r,
            &Shape::Trapezoid,
            cells,
            ramp,
            cswap,
            log,
        )?;
        let Some(p) = pick::datapath(&r, ramp).or(pick::provisional(&r, ramp)) else {
            continue;
        };
        leak(tools, cache, &mut r, Cell::Buffer, p)?;
        // with each bank, the trapezoid pick's whole run set first (every
        // cell and condition: the point for both banks, then the droop
        // step for both, no early stop), so each bank's verdict on it rests
        // on runs made; then the rule's search
        let full: &[Cell] = if cswap {
            cells
        } else {
            &cells[..cells.len() - 1]
        };
        let only = match sel {
            Selection::Ramps(_, _, b) => *b,
            _ => None,
        };
        let shapes: Vec<Shape> = harmonic_banks()
            .into_iter()
            .enumerate()
            .filter(|(i, _)| only.is_none_or(|b| b == *i))
            .map(|(_, b)| Shape::Harmonic(b))
            .collect();
        for v in [Some(p.vdd), pick::below(p.vdd)].into_iter().flatten() {
            for shape in &shapes {
                let t = |v: f64| pick::clocks(v, ramp, shape);
                fill(
                    tools,
                    cache,
                    &mut r,
                    p.flavor,
                    &[v],
                    &Cond::all(),
                    full,
                    &t,
                    log,
                )?;
            }
        }
        for shape in &shapes {
            candidates(tools, cache, &mut r, shape, cells, ramp, cswap, log)?;
        }
    }
    if ramps.contains(&LATCH_RAMP)
        && let Some(p) = candidates(
            tools,
            cache,
            &mut r,
            &Shape::Trapezoid,
            &[Cell::Latch],
            LATCH_RAMP,
            true,
            log,
        )?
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
        assert!(TEMPS.len() == 5 && pick::PICK_RAMPS.contains(&LATCH_RAMP));
        let labels = harmonic_banks().map(|b| Shape::Harmonic(b).label());
        assert_eq!(labels, ["N=9", "N=9 Lanczos"].map(String::from));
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
            rule: None,
            error: None,
        };
        let trap = Shape::Trapezoid;
        let m = |r: &Results, s: &Shape, v: f64, lim: f64| {
            misses(r, s, Cell::Cswap, Flavor::Rvt, v, 1e-9, lim)
        };
        r.runs.push(run(Cond::TYPICAL, 0.01));
        assert!(!m(&r, &trap, 0.65, pick::MARGIN));
        let ss = Cond {
            corner: "SS",
            temp: -40.0,
        };
        r.runs.push(run(ss, 0.0162));
        assert!(m(&r, &trap, 0.65, pick::MARGIN) && !m(&r, &trap, 0.65, 1.0));
        assert!(!m(&r, &trap, 0.70, pick::MARGIN));
        // the trapezoid runs say nothing about a harmonic bank
        let bank = Shape::Harmonic(harmonic_banks()[0]);
        assert!(!m(&r, &bank, 0.65, pick::MARGIN));
    }
}
