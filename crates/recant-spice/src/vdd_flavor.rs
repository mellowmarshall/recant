//! The Vdd × Vt-flavor sweep of issue #16 (binary `recant-s2lal
//! --vdd-flavor`): the 2LAL cells of #269 (the working family of #15) over
//! supply, every flavor the cards have, every corner and the industrial
//! temperature range, at the reference design's ramps (#142: 1–10 MHz) and
//! one fast point, and the recommended supply and flavor per domain
//! ([`crate::vdd_flavor_pick`]; [`crate::vdd_flavor_candidates`] runs the
//! candidates, [`crate::vdd_flavor_report`] writes it out).
//!
//! **Bench.** The cell bench of #88/#269 ([`Bench`], [`Family::Lal2`],
//! buffer load, trapezoid clocks) with one change of parameters: each
//! flavor and corner gets its own cards, its own fitted `dvtshift` pair
//! ([`Case::fit`], #94) and the swept temperature. SRAM fits its own shifts
//! at TT and SS (#2098); `scripts/spice/setup.sh` omits SRAM FF because at
//! 0.77 V, 0 °C BSIM-CMG 111's non-subthreshold NMOS-off floor sits above
//! Liberty's 18.3236 pW target (`Case::fit` cannot converge), so SRAM FF
//! runs use the PDK's FF cards with the shift fitted at TT
//! ([`fit_corner`], [`Case::load_with`]). The 1-fin gate load is from the
//! TT Liberty file, as in #88.
//!
//! **Grid** (every flavor × [`VDDS`] × [`CORNERS`] × [`GRID_TEMPS`]): the
//! buffer at [`GRID_RAMPS`] (and at [`SPLIT_RAMP`] at TT 25 °C, for the
//! energy split), the latch pair at [`LATCH_RAMP`], the mid-swing and
//! worst-point on-resistance of 1–3 T-gates in series (the #86 DC sweep,
//! on the same devices) and the constant-current thresholds (the
//! `Vdd ≳ 2|Vt|` rule of #2 §4.4); at [`CHAIN_CONDS`] and [`CHAIN_RAMPS`],
//! the RC chains of [`crate::vdd_flavor_chain`].
//!
//! **The clocked latch pair** (the retention proxy). 2LAL has no null
//! state, so #2's Tier 0 parking does not exist in this family. What is
//! measured is **one latch pair (the forward/reverse pair of #269) clocked
//! at the slowest clock ([`LATCH_RAMP`], 1 MHz) with ideal neighbours**:
//! its stored symbol is valid for ticks 1–5 of each cycle, and the ideal
//! drivers write its inputs again every cycle, so the bit lives in the
//! drivers, not in the pair. A real 2LAL store is a recirculating ring of
//! such stages, measured in #274 ([`crate::lal2_ring`]).
//! The bench cannot stop the clocks at a level, so a clock-stopped hold
//! is not measured either.
//!
//! Each run's tracking check is reported over the whole run and over the
//! measurement window ([`crate::vdd_flavor_runs`]).

use std::path::Path;

use crate::asap7::{self, Case, Flavor};
use crate::bank_card_key::{bench_suffix, check_lal2_bench, fingerprint_bytes, model_text};
use crate::bank_trap_feol::portable_deck;
use crate::clocks::Timing;
use crate::devices::{self, Tg};
use crate::lal2::Family;
use crate::lal2_chain_jobs::{fingerprint, run_key, transient_key};
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Setup};
use crate::s2lal_cache::Cache;
use crate::s2lal_load::{self, Fanout};
use crate::s2lal_sweep::Bench;
use crate::tgate::{self, Sweep};
use crate::tgate_sweep::{self, CORNERS, TEMPS, VDDS};
use crate::threshold;
use crate::vdd_flavor_chain::{self as chain, Arrival, Chain};
use crate::vdd_flavor_results::{ChainRun, Results, Tgate};
use crate::vdd_flavor_runs::{self as runs, Job, Log, run_jobs};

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

/// The ramp of the clocked latch pair (the slowest clock), seconds.
pub const LATCH_RAMP: f64 = GRID_RAMPS[2];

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

/// Ramps of the chain runs, seconds: those of the grid.
pub const CHAIN_RAMPS: [f64; 3] = GRID_RAMPS;

/// A corner at a temperature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cond {
    /// `TT`, `FF` or `SS`.
    pub corner: &'static str,
    /// °C.
    pub temp: f64,
}

impl Cond {
    pub(crate) fn check_transient(&self, t: &Timing, step: f64) -> Result<(), String> {
        if !self.temp.is_finite() || !CORNERS.contains(&self.corner) {
            return Err(format!("invalid condition {}", self.label()));
        }
        s2lal_bench::check_timing(t)?;
        s2lal_bench::check_step(step)
    }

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

/// The corner whose Liberty leakage the shift of flavor `f` at `corner` is
/// fitted to: `corner`, or TT where `f` has no Liberty file there.
pub fn fit_corner(t: &Path, f: Flavor, corner: &'static str) -> &'static str {
    if asap7::liberty_path(t, f, corner).exists() {
        corner
    } else {
        "TT"
    }
}

/// The cache key of the fitted `dvtshift` pair for flavor `f` at corner `fit`,
/// fingerprinting the Liberty file, PEX netlist, converted BSIM-CMG cards
/// (`bsimcmg_parameters.include` and `7nm_<fit>_160803.pm`), and `bsimcmg.osdi`
/// binary bytes.
pub fn shift_key(t: &Path, f: Flavor, fit: &str) -> Result<String, String> {
    let read =
        |p: std::path::PathBuf| std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()));
    let lib = read(asap7::liberty_path(t, f, fit))?;
    let pex = read(t.join(format!("asap7-lib/pex_{}.sp", f.suffix())))?;
    let cards = asap7::cards(t, fit)?;
    let osdi = read(t.join("src/va/bsimcmg.osdi"))?;
    Ok(format!(
        "vf shift {} {fit} lib {:016x} pex {:016x} cards {:016x} osdi {:016x}:{}",
        f.lib(),
        fingerprint_bytes(&lib),
        fingerprint_bytes(&pex),
        fingerprint(&cards),
        fingerprint_bytes(&osdi),
        osdi.len()
    ))
}

/// DC and chain runs take their temperature directly from `c`. The cell
/// runner also checks it against the setup temperature it simulates.
pub(crate) fn check_bench(b: &Bench, f: Flavor, c: Cond) -> Result<(), String> {
    check_lal2_bench(b, f)?;
    if b.tg.corner != c.corner || !c.temp.is_finite() {
        return Err(format!(
            "bench cond {} {} C does not match job cond {} {} C",
            b.tg.corner, b.setup.temp, c.corner, c.temp
        ));
    }
    Ok(())
}

fn dc_key(b: &Bench, base: &str, deck: &str) -> Result<String, String> {
    let model = model_text(b.tools())?;
    let base = format!("{base}{}", bench_suffix(b));
    Ok(run_key(&base, &portable_deck(deck), &model))
}

/// The cache key of [`thresholds`] on bench `b` for flavor `f` at `c`,
/// fingerprinting the portable threshold deck and calibrated model text.
pub fn vt_key(b: &Bench, f: Flavor, c: Cond) -> Result<String, String> {
    check_bench(b, f, c)?;
    let cell = &b.tg.cell;
    if (&cell.nmos.model, &cell.pmos.model) != (&b.setup.pair.nmos.model, &b.setup.pair.pmos.model)
    {
        return Err("threshold device models do not match the bench flavor".into());
    }
    let base = format!("vf vt {} {}", f.lib(), c.label());
    dc_key(b, &base, &threshold::deck(b.tools(), cell, c.temp))
}

/// The cache key of [`tgate_figures`] on bench `b` for flavor `f` at `c`
/// and `vdd`, fingerprinting the portable T-gate deck and calibrated model
/// text.
pub fn tg_key(b: &Bench, f: Flavor, c: Cond, vdd: f64) -> Result<String, String> {
    check_bench(b, f, c)?;
    let tg = &b.tg.tg;
    if (&tg.nmos.model, &tg.pmos.model) != (&b.setup.pair.nmos.model, &b.setup.pair.pmos.model) {
        return Err("T-gate device models do not match the bench flavor".into());
    }
    if !vdd.is_finite() || vdd <= 0.0 {
        return Err(format!("invalid T-gate supply {vdd}"));
    }
    let base = format!("vf tg {} {} {vdd}", f.lib(), c.label());
    dc_key(
        b,
        &base,
        &tgate::deck(b.tools(), tg, &Sweep::new(vdd, c.temp)),
    )
}

/// The cache key of [`chain_arrival`] on bench `b` for flavor `f` at `c`,
/// chain `ch` and clocks `t`, fingerprinting the chain deck body and
/// calibrated model text.
pub fn chain_key(b: &Bench, f: Flavor, c: Cond, ch: Chain, t: &Timing) -> Result<String, String> {
    check_bench(b, f, c)?;
    s2lal_bench::check_timing(t)?;
    if ch.depth == 0 || ch.fanout == 0 {
        return Err(format!("invalid chain {ch:?}"));
    }
    let base = format!(
        "vf chain {} {} {} {:e} {} {}{}{}",
        f.lib(),
        c.label(),
        t.vdd,
        t.ramp,
        ch.depth,
        ch.fanout,
        s2lal_bench::flat_suffix(t),
        bench_suffix(b)
    );
    let (body, _) = chain::deck(&b.setup.pair, b.setup.gate_cap, ch, t);
    let model = model_text(b.tools())?;
    transient_key(&base, &body, &model, s2lal_bench::tmax(t))
}

/// The 2LAL bench of flavor `f` at `c` (see the module notes).
pub fn bench(t: &Path, cache: &mut Cache, f: Flavor, c: Cond) -> Result<Bench, String> {
    let fit = fit_corner(t, f, c.corner);
    let sk = shift_key(t, f, fit)?;
    let s = cache.numbers(&sk, || {
        let (n, p) = Case::load(t, f, fit)?.fit()?;
        Ok(vec![n, p])
    })?;
    let [dn, dp]: [f64; 2] = s
        .try_into()
        .map_err(|_| format!("{sk}: expected 2 shift values"))?;
    let case = Case::load_with(t, f, fit, c.corner)?;
    let cell = devices::from_extract(case.extract()).ok_or("no devices in the INVx1 extract")?;
    let tg = tgate_sweep::Bench::new(case, (dn, dp), Tg::bare(&cell.with_nfin(1)))?;
    let setup = Setup {
        pair: cell.with_nfin(1),
        temp: c.temp,
        gate_cap: s2lal_load::gate_cap(t, f, cell.nmos.nfin)?,
        fanout: Fanout::Buffer,
        family: Family::Lal2,
    };
    Ok(Bench { tg, setup })
}

/// The benches of flavor `f` at `conds`.
pub fn benches(
    t: &Path,
    cache: &mut Cache,
    f: Flavor,
    conds: &[Cond],
) -> Result<Vec<Bench>, String> {
    conds.iter().map(|&c| bench(t, cache, f, c)).collect()
}

/// The DC T-gate figures of bench `b` at `c` and `vdd`: the mid-swing
/// on-resistance and the worst-point one of 1, 2 and 3 in series, ohms.
pub fn tgate_figures(b: &Bench, c: Cond, vdd: f64) -> Result<Vec<f64>, String> {
    let s = tgate_sweep::summary(&b.tg.run(&Sweep::new(vdd, c.temp))?);
    let mut v = vec![s.r_mid];
    v.extend(s.worst.iter().map(|w| w.r));
    Ok(v)
}

/// The thresholds `[Vtn, |Vtp|]` (V) of bench `b`'s devices at `c`.
pub fn thresholds(b: &Bench, c: Cond) -> Result<Vec<f64>, String> {
    let th = b.tg.threshold(c.temp)?;
    Ok(vec![th.vtn, th.vtp])
}

/// The chain `ch` on bench `b` at `c` with the clocks `t`.
pub fn chain_arrival(b: &Bench, c: Cond, ch: Chain, t: &Timing) -> Result<Arrival, String> {
    let s = &b.setup;
    chain::run(b.tools(), &s.pair, s.gate_cap, c.temp, ch, t)
}

/// The grid of flavor `f` (see the module notes) into `r`.
pub fn run_grid(
    tools: &Path,
    cache: &mut Cache,
    f: Flavor,
    r: &mut Results,
    log: Log,
) -> Result<(), String> {
    let conds = Cond::grid();
    let bs = benches(tools, cache, f, &conds)?;
    let mut jobs = Vec::new();
    for (b, &c) in bs.iter().zip(&conds) {
        if !r.shifts.iter().any(|x| (x.0, x.1) == (f, c.corner)) {
            r.shifts
                .push((f, c.corner, fit_corner(tools, f, c.corner), b.tg.shift));
        }
        for vdd in VDDS {
            let mut ramps = GRID_RAMPS.to_vec();
            if c == Cond::TYPICAL {
                ramps.push(SPLIT_RAMP);
            }
            let job = |cell, ramp| Job {
                bench: b,
                cell,
                flavor: f,
                cond: c,
                timing: Timing::new(vdd, ramp),
                wire: None,
            };
            jobs.extend(ramps.into_iter().map(|x| job(Cell::Buffer, x)));
            jobs.push(job(Cell::Latch, LATCH_RAMP));
        }
    }
    r.runs.extend(run_jobs(cache, &jobs, log)?);
    for (b, &c) in bs.iter().zip(&conds) {
        let vk = vt_key(b, f, c)?;
        let vt = runs::numbers(cache, &vk, log, || thresholds(b, c))?;
        for vdd in VDDS {
            let tk = tg_key(b, f, c, vdd)?;
            let g = runs::numbers(cache, &tk, log, || tgate_figures(b, c, vdd))?;
            if let Some(vt) = &vt {
                r.tgate.push(Tgate {
                    flavor: f,
                    cond: c,
                    vdd,
                    r: g.filter(|g| g.len() == 4)
                        .map(|g| (g[0], [g[1], g[2], g[3]])),
                    vt: (vt[0], vt[1]),
                });
            }
            if !CHAIN_CONDS.contains(&c) {
                continue;
            }
            for ramp in CHAIN_RAMPS {
                let t = Timing::new(vdd, ramp);
                for ch in chain::configurations() {
                    let ck = chain_key(b, f, c, ch, &t)?;
                    let a = runs::numbers(cache, &ck, log, || {
                        chain_arrival(b, c, ch, &t).map(|a| vec![a.loss, a.lag])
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
        let f = |ramp: f64| 1.0 / Timing::new(0.7, ramp).cycle();
        assert!((f(GRID_RAMPS[1]) - 10e6).abs() < 1.0);
        assert!((f(LATCH_RAMP) - 1e6).abs() < 1e-3);
        assert_eq!(GRID_RAMPS[0], 1e-9);
        assert_eq!(VDDS.len(), 7);
        assert!(FLAVORS.contains(&Flavor::Sram));
    }
}
