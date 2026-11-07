//! The Vdd × Vt-flavor sweep of issue #16 (binary `recant-s2lal
//! --vdd-flavor`): the 2LAL cells of #269 (the working family of #15) over
//! supply, every flavor the cards have, every corner and the industrial
//! temperature range, at the reference design's ramps (#142: 1–10 MHz) and
//! one fast point, and the recommended supply and flavor per domain
//! ([`crate::vdd_flavor_pick`]; [`crate::vdd_flavor_report`] writes them
//! out).
//!
//! **Bench.** The cell bench of #88/#269 ([`Bench`], [`Family::Lal2`],
//! buffer load) with one change of parameters: each flavor and corner gets
//! its own cards, its own fitted `dvtshift` pair ([`Case::fit`], #94) and
//! the swept temperature. SRAM has a Liberty file only at TT, so its SS and
//! FF runs use the SS and FF cards with the shift fitted at TT
//! ([`Case::load_with`]). The 1-fin gate load is from the TT Liberty file,
//! as in #88.
//!
//! **Grid** (every flavor × [`VDDS`] × [`CORNERS`] × [`GRID_TEMPS`]): the buffer
//! at [`GRID_RAMPS`] (and at [`SPLIT_RAMP`] at TT 25 °C, for the energy
//! split), the latch pair at [`RETENTION_RAMP`] (retention), the mid-swing
//! and worst-point T-gate on-resistance of 1–3 T-gates in series (the #86
//! DC sweep, on the same devices) and the constant-current thresholds
//! (the `Vdd ≳ 2|Vt|` rule of #2 §4.4); at [`CHAIN_CONDS`], the transient
//! series-depth and fan-out chains of [`crate::vdd_flavor_chain`].
//! **Candidates:** the buffer, the AND and the latch at every corner and
//! every temperature of [`TEMPS`], at the point and one supply step below,
//! for the best grid candidates of each ramp of
//! [`crate::vdd_flavor_pick::PICK_RAMPS`] in rank order until one passes;
//! the same for the latch alone at the retention ramp; the CSWAP and the
//! DC leakage at the picks only.
//!
//! **Retention.** 2LAL has no null state, so #2's Tier 0 parking does not
//! exist in this family. Here retention is **a 2LAL latch pair (the
//! forward/reverse pair of #269) holding one bit through every cycle at
//! the slowest clock of the reference design ([`RETENTION_RAMP`], 1 MHz)**:
//! the bench applies every input value and checks the held outputs at
//! every sample time and over the whole run. Its cost per bit is the
//! latch's energy per cycle there; its hold margin is how far the worst
//! output deviation stays inside the tracking tolerance. The bench cannot
//! stop the clocks at a level, so a clock-stopped hold is not measured.
//!
//! **Warm-up.** The bench's tracking check covers the whole run, the
//! warm-up pass and its DC operating point at `t = 0` included. Cold SRAM
//! latches start there up to 44 mV off (the same at 10 and 100 ns ramps,
//! before any clock moves). A run whose worst tracking deviation lies in
//! the warm-up pass and exceeds the margin is run again and checked over
//! the measurement window only ([`Run::window`]); every other run keeps
//! its whole-run value, which bounds the window's.
//!
//! A run that ngspice fails, or whose clock rails are off, counts as a
//! functional failure (the outcome is `None`); the failure is cached.

use std::path::Path;

use crate::asap7::{Case, Flavor};
use crate::clocks::Timing;
use crate::devices::{self, Tg};
use crate::lal2::Family;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Outcome, Setup, TRACK_TOL};
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_leakage;
use crate::s2lal_load::{self, Fanout};
use crate::s2lal_sweep::Bench;
use crate::tgate::Sweep;
use crate::tgate_sweep::{self, CORNERS, TEMPS, VDDS};
use crate::vdd_flavor_chain::{self as chain, Arrival};
use crate::vdd_flavor_pick as pick;
use crate::vdd_flavor_results::{ChainRun, Results, Run, Tgate};

/// Temperatures of the grid, °C: the ends of [`TEMPS`] (the weakest
/// T-gate is cold, the largest leakage hot) and 25 °C; the candidates run
/// at every temperature of [`TEMPS`].
pub const GRID_TEMPS: [f64; 3] = [-40.0, 25.0, 125.0];

/// Flavors: every flavor the cards have.
pub const FLAVORS: [Flavor; 4] = Flavor::ALL;

/// Ramps of the grid, seconds: the fast point (1 ns, 100 MHz) and the
/// reference design's 10 and 100 ns (cycles of 100 ns and 1 µs).
pub const GRID_RAMPS: [f64; 3] = [1e-9, 10e-9, 100e-9];

/// The extra ramp at TT 25 °C for the three-point energy split, seconds.
pub const SPLIT_RAMP: f64 = 30e-9;

/// The retention ramp (the slowest clock), seconds.
pub const RETENTION_RAMP: f64 = 100e-9;

/// The corners and temperatures of the chain runs: typical, the weakest
/// T-gate (SS cold) and the leakiest (FF hot).
pub const CHAIN_CONDS: [Cond; 3] = [
    Cond::TYPICAL,
    Cond {
        corner: "SS",
        temp: -40.0,
    },
    Cond {
        corner: "FF",
        temp: 125.0,
    },
];

/// Ramps of the chain runs, seconds.
pub const CHAIN_RAMPS: [f64; 2] = [1e-9, 100e-9];

/// A corner at a temperature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cond {
    /// `TT`, `FF` or `SS`.
    pub corner: &'static str,
    /// °C.
    pub temp: f64,
}

impl Cond {
    /// TT at 25 °C.
    pub const TYPICAL: Cond = Cond {
        corner: "TT",
        temp: 25.0,
    };

    /// Every corner at every temperature.
    pub fn all() -> Vec<Cond> {
        CORNERS
            .iter()
            .flat_map(|&corner| TEMPS.map(|temp| Cond { corner, temp }))
            .collect()
    }

    /// Every corner at every temperature of [`GRID_TEMPS`].
    pub fn grid() -> Vec<Cond> {
        CORNERS
            .iter()
            .flat_map(|&corner| GRID_TEMPS.map(|temp| Cond { corner, temp }))
            .collect()
    }

    /// `TT 25 °C`.
    pub fn label(&self) -> String {
        format!("{} {} °C", self.corner, self.temp)
    }
}

fn has_liberty(t: &Path, f: Flavor, corner: &str) -> bool {
    t.join(format!(
        "asap7-lib/asap7sc7p5t_INVBUF_{}_{corner}_nldm_220122.lib",
        f.lib()
    ))
    .exists()
}

/// The 2LAL bench of flavor `f` at `c` (see the module notes).
pub fn bench(t: &Path, cache: &mut Cache, f: Flavor, c: Cond) -> Result<Bench, String> {
    let fit_corner = if has_liberty(t, f, c.corner) {
        c.corner
    } else {
        "TT"
    };
    let s = cache.numbers(&format!("vf shift {} {fit_corner}", f.lib()), || {
        let (n, p) = Case::load(t, f, fit_corner)?.fit()?;
        Ok(vec![n, p])
    })?;
    let case = Case::load_with(t, f, fit_corner, c.corner)?;
    let cell = devices::from_extract(case.extract()).ok_or("no devices in the INVx1 extract")?;
    let tg = tgate_sweep::Bench::new(case, (s[0], s[1]), Tg::bare(&cell.with_nfin(1)))?;
    let setup = Setup {
        pair: cell.with_nfin(1),
        temp: c.temp,
        gate_cap: s2lal_load::gate_cap(t, f, cell.nmos.nfin)?,
        fanout: Fanout::Buffer,
        family: Family::Lal2,
    };
    Ok(Bench { tg, setup })
}

fn key(cell: Cell, f: Flavor, c: Cond, t: &Timing) -> String {
    format!(
        "vf {} {} {} {} {} {:e}",
        cell.name(),
        f.lib(),
        c.corner,
        c.temp,
        t.vdd,
        t.ramp
    )
}

/// `run` through the cache, a failure cached as the numbers `[0]` under
/// `fail:<key>` (logged, not returned).
fn cached<T>(
    cache: &mut Cache,
    key: &str,
    log: &dyn Fn(&str),
    run: impl FnOnce(&mut Cache) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let fail = format!("fail:{key}");
    if cache.numbers(&fail, || Err(String::new())).is_ok() {
        return Ok(None);
    }
    match run(cache) {
        Ok(v) => Ok(Some(v)),
        Err(e) => {
            log(&format!(
                "{key}: FAILED: {}",
                e.lines().next().unwrap_or("")
            ));
            cache.numbers(&fail, || Ok(vec![0.0]))?;
            Ok(None)
        }
    }
}

/// Run `cell` on bench `b` (flavor `f`, condition `c`) at `t`.
fn cell_run(
    cache: &mut Cache,
    b: &Bench,
    cell: Cell,
    f: Flavor,
    c: Cond,
    t: Timing,
    log: &dyn Fn(&str),
) -> Result<Run, String> {
    let k = key(cell, f, c, &t);
    let outcome = cached(cache, &k, log, |cache| {
        cache.outcome(&k, || b.run(cell, &t, Fanout::Buffer, false, false))
    })?;
    let mut window = None;
    if let Some(o) = &outcome {
        log(&format!(
            "{k}: {:.4} aJ, swing {:.4}, track {:?}",
            o.per_op() * 1e18,
            o.swing_error,
            o.track.as_ref().map(|x| x.0)
        ));
        if needs_window(o, &t) {
            let wk = format!("window {k}");
            window = cached(cache, &wk, log, |cache| {
                cache.numbers(&wk, || Ok(vec![window_track(b, cell, &t)?]))
            })?
            .map(|v| v[0]);
            log(&format!("{k}: window track {window:?}"));
        }
    }
    Ok(Run {
        cell,
        flavor: f,
        cond: c,
        timing: t,
        outcome,
        window,
    })
}

/// Whether the worst tracking deviation of `o` is in the warm-up pass and
/// beyond the margin, so the measurement window decides the pass.
fn needs_window(o: &Outcome, t: &Timing) -> bool {
    o.track.as_ref().is_some_and(|(v, at)| {
        *v > pick::MARGIN * TRACK_TOL
            && s2lal_checks::track_time(at).is_some_and(|x| x < o.ops as f64 * t.cycle())
    })
}

/// The tracking deviation of `cell` at `t` over the measurement window
/// (the second pass) only.
fn window_track(b: &Bench, cell: Cell, t: &Timing) -> Result<f64, String> {
    let s = b.setup.with_fanout(Fanout::Buffer);
    let d = s2lal_bench::deck(&s, cell, t, false, false);
    let (_, tab) = s2lal_bench::run_deck_with(b.tools(), &s, cell, t, &d, &[])?;
    let ops = d.pattern.len();
    let from = ops as f64 * t.cycle();
    let tr = s2lal_checks::track_from(&tab, s.family, cell, t, &d.pattern, 2 * ops, from)?;
    tr.map(|x| x.0).ok_or("no tracking check".into())
}

/// The grid of flavor `f` (see the module notes) into `r`.
pub fn run_grid(
    tools: &Path,
    cache: &mut Cache,
    f: Flavor,
    r: &mut Results,
    log: &dyn Fn(&str),
) -> Result<(), String> {
    for c in Cond::grid() {
        let b = bench(tools, cache, f, c)?;
        let tag = format!("{} {}", f.lib(), c.label());
        let vt = cache.numbers(&format!("vf vt {tag}"), || {
            let th = b.tg.threshold(c.temp)?;
            Ok(vec![th.vtn, th.vtp])
        })?;
        for vdd in VDDS {
            let mut ramps = GRID_RAMPS.to_vec();
            if c == Cond::TYPICAL {
                ramps.push(SPLIT_RAMP);
            }
            for ramp in ramps {
                let run = cell_run(cache, &b, Cell::Buffer, f, c, Timing::new(vdd, ramp), log)?;
                r.runs.push(run);
            }
            let t = Timing::new(vdd, RETENTION_RAMP);
            r.runs.push(cell_run(cache, &b, Cell::Latch, f, c, t, log)?);
            let tk = format!("vf tg {tag} {vdd}");
            let g = cached(cache, &tk, log, |cache| {
                cache.numbers(&tk, || {
                    let s = tgate_sweep::summary(&b.tg.run(&Sweep::new(vdd, c.temp))?);
                    let mut v = vec![s.r_mid];
                    v.extend(s.worst.iter().map(|w| w.r));
                    Ok(v)
                })
            })?;
            if let Some(g) = g.filter(|g| g.len() == 4) {
                r.tgate.push(Tgate {
                    flavor: f,
                    cond: c,
                    vdd,
                    r_mid: g[0],
                    r_worst: [g[1], g[2], g[3]],
                    vt: (vt[0], vt[1]),
                });
            }
            if !CHAIN_CONDS.contains(&c) {
                continue;
            }
            for ramp in CHAIN_RAMPS {
                let t = Timing::new(vdd, ramp);
                for ch in chain::configurations() {
                    let ck = format!("vf chain {tag} {vdd} {ramp:e} {} {}", ch.depth, ch.fanout);
                    let s = &b.setup;
                    let a = cached(cache, &ck, log, |cache| {
                        cache.numbers(&ck, || {
                            let a = chain::run(b.tools(), &s.pair, s.gate_cap, c.temp, ch, &t)?;
                            Ok(vec![a.loss, a.lag])
                        })
                    })?;
                    r.chain.push(ChainRun {
                        flavor: f,
                        cond: c,
                        timing: t,
                        chain: ch,
                        arrival: a.map(|v| Arrival {
                            loss: v[0],
                            lag: v[1],
                        }),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Most candidates tried per ramp before the sweep gives up on a pick.
pub const CANDIDATES: usize = 6;

/// Run `cells` at every corner and temperature for each candidate in
/// `cands` (at its supply and one step below), up to [`CANDIDATES`] of
/// them, until [`pick::best`] finds a point that passes; that point.
fn fill_until(
    tools: &Path,
    cache: &mut Cache,
    r: &mut Results,
    cands: &[(Flavor, f64)],
    cells: &[Cell],
    ramp: f64,
    log: &dyn Fn(&str),
) -> Result<Option<pick::Pick>, String> {
    for &(f, vdd) in cands.iter().take(CANDIDATES) {
        let vdds = [Some(vdd), pick::below(vdd)];
        for c in Cond::all() {
            let b = bench(tools, cache, f, c)?;
            for v in vdds.into_iter().flatten() {
                for &cell in cells {
                    if r.run(cell, f, c, v, ramp).is_none() {
                        let run = cell_run(cache, &b, cell, f, c, Timing::new(v, ramp), log)?;
                        r.runs.push(run);
                    }
                }
            }
        }
        if let Some(p) = pick::best(r, cells, ramp) {
            return Ok(Some(p));
        }
    }
    Ok(pick::best(r, cells, ramp))
}

/// The whole sweep: the grid of every flavor in `flavors`, then (with all
/// of [`FLAVORS`]) the candidates and the picks' CSWAP and leakage.
pub fn run_all(
    tools: &Path,
    cache: &mut Cache,
    flavors: &[Flavor],
    log: &dyn Fn(&str),
) -> Result<Results, String> {
    let mut r = Results::default();
    for &f in flavors {
        run_grid(tools, cache, f, &mut r, log)?;
    }
    if flavors != FLAVORS {
        return Ok(r);
    }
    let mut picks = Vec::new();
    for ramp in pick::PICK_RAMPS {
        let cands = pick::candidates(&r, &[Cell::Buffer], ramp);
        let p = fill_until(
            tools,
            cache,
            &mut r,
            &cands,
            &pick::DATAPATH_CELLS,
            ramp,
            log,
        )?;
        if let Some(p) = p {
            picks.push((Cell::Buffer, p.flavor, p.vdd, ramp));
        }
    }
    let cands = pick::candidates(&r, &[Cell::Latch], RETENTION_RAMP);
    if let Some(p) = fill_until(
        tools,
        cache,
        &mut r,
        &cands,
        &[Cell::Latch],
        RETENTION_RAMP,
        log,
    )? {
        picks.push((Cell::Latch, p.flavor, p.vdd, RETENTION_RAMP));
    }
    for &(cell, f, vdd, ramp) in &picks {
        for c in CHAIN_CONDS {
            let b = bench(tools, cache, f, c)?;
            if cell == Cell::Buffer && r.run(Cell::Cswap, f, c, vdd, ramp).is_none() {
                let run = cell_run(cache, &b, Cell::Cswap, f, c, Timing::new(vdd, ramp), log)?;
                r.runs.push(run);
            }
            if c != Cond::TYPICAL || r.leak.iter().any(|l| (l.0, l.1, l.2) == (cell, f, vdd)) {
                continue;
            }
            let lk = format!("vf leak {} {} {vdd}", cell.name(), f.lib());
            let leak = cache.leak(&lk, || s2lal_leakage::cell(b.tools(), &b.setup, cell, vdd))?;
            r.leak.push((cell, f, vdd, leak));
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_covers_the_issue() {
        assert_eq!(Cond::all().len(), 15);
        assert_eq!(Cond::grid().len(), 9);
        assert!(Cond::grid().iter().all(|c| Cond::all().contains(c)));
        assert!(GRID_TEMPS.iter().all(|t| TEMPS.contains(t)));
        assert!(Cond::all().contains(&Cond::TYPICAL));
        assert!(CHAIN_CONDS.iter().all(|c| Cond::grid().contains(c)));
        // the reference design's 1–10 MHz and the fast point
        let f = |ramp: f64| 1.0 / Timing::new(0.7, ramp).cycle();
        assert!((f(GRID_RAMPS[1]) - 10e6).abs() < 1.0);
        assert!((f(RETENTION_RAMP) - 1e6).abs() < 1e-3);
        assert_eq!(GRID_RAMPS[0], 1e-9);
        assert_eq!(VDDS.len(), 7);
        assert!(FLAVORS.contains(&Flavor::Sram));
        let k = key(
            Cell::And,
            Flavor::Rvt,
            Cond::TYPICAL,
            &Timing::new(0.45, 1e-8),
        );
        assert_eq!(k, "vf and RVT TT 25 0.45 1e-8");
    }
}
