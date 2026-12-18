//! The runs after the break-even map (issue #130,
//! [`crate::breakeven_sweep`]): the resonant drive at the lowest-CMOS
//! supply ([`floor_tanks`]), the buffer on the best point's generator
//! ([`driven`]) and the gates' overshoot with the tank ([`overshoots`]).

use crate::breakeven::{
    Best, Drive, FLOOR_SLACK, Point, QS, RAMPS, REAL, TRANSFER_FINS, best_real, cmos_floor,
    lowest_total, margin, on_chip,
};
use crate::breakeven_gate::{self, GateTank, TANK_HALVES, TANK_Q};
use crate::breakeven_sweep::{Results, chains_at, inductor, resonant, sim};
use crate::clockgen::{Generator, Inductor};
use crate::clockgen_measure::GenRun;
use crate::clockgen_run;
use crate::clockgen_sweep::LOAD;
use crate::clocks::Timing;
use crate::s2lal_bench::Outcome;
use crate::s2lal_cache::Cache;
use crate::s2lal_sweep::Bench;
use crate::sweep_cache_key;

/// The gate overshoot of one point's tank (a rerun of its calibrated
/// generator with the tank, [`breakeven_gate::Resonant::overshoot`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Overshoot {
    /// The point's index in [`Results::points`].
    pub point: usize,
    /// The tank's half period, seconds.
    pub half: f64,
    /// The largest excursion beyond the rails, volts.
    pub volts: f64,
}

/// The buffer driven by the generator of the best point with a real drive
/// (the S2LAL bench of [`clockgen_run::bench`]: one real buffer and the
/// rest as replicas on the generator's rails). The bench's generator has
/// PWL gate sources: its rail waveform stands for the resonant drive's
/// (same inductor, switches and calibration rule).
#[derive(Debug, Clone, PartialEq)]
pub struct Driven {
    /// The point's index in [`Results::points`].
    pub point: usize,
    /// The buffer's outcome.
    pub outcome: Outcome,
    /// The generator in the bench.
    pub run: GenRun,
}

/// At the lowest-CMOS supply of each ramp, the resonant drive on each
/// transfer-gate size's lowest ideal-drive point (at the highest Q) that has
/// none yet and comes within [`FLOOR_SLACK`] of that CMOS.
pub fn floor_tanks(
    cache: &mut Cache,
    b: &Bench,
    r: &mut Results,
    log: &impl Fn(&str),
) -> Result<(), String> {
    for ramp in RAMPS {
        let Some(k) = cmos_floor(&r.sites, ramp).and_then(|f| r.sites.iter().position(|s| s == f))
        else {
            continue;
        };
        let s = r.sites[k].clone();
        let t = Timing::new(s.vdd, ramp);
        let edge = edge_at(r, s.vdd)?;
        let ch = chains_at(r, s.vdd);
        for fins in TRANSFER_FINS {
            let pick = r
                .points
                .iter()
                .enumerate()
                .filter(|(_, p)| p.site == k && p.fins == fins && p.q == QS[0])
                .filter_map(|(i, p)| p.loss(Drive::Ideal).map(|l| (i, l)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((i, loss)) = pick else { continue };
            if !r.points[i].tanks.is_empty() || margin(s.cmos, s.total(loss)) < FLOOR_SLACK {
                continue;
            }
            for half in TANK_HALVES {
                let tank = resonant(cache, &sim(b), &t, &r.points[i], half, edge, &ch, log)?;
                r.points[i].tanks.push(tank);
            }
        }
    }
    Ok(())
}

fn edge_at(r: &Results, vdd: f64) -> Result<f64, String> {
    Ok(r.edges.iter().find(|e| e.0 == vdd).ok_or("no edge")?.1)
}

/// The points whose tank's overshoot the verdict reports: the best by
/// margin at each Q (with any tank and with on-chip tanks only) and the
/// lowest total per ramp.
pub fn overshoots(
    cache: &mut Cache,
    b: &Bench,
    r: &Results,
    log: &impl Fn(&str),
) -> Result<Vec<Overshoot>, String> {
    let chip = on_chip(&r.points);
    let res = |p: &Point| p.best_tank().is_some();
    let mut picks: Vec<(usize, f64)> = Vec::new();
    let mut add = |pts: &[Point], x: Option<Best>| {
        if let Some((_, p, Drive::Resonant, ..)) = x
            && let (Some(i), Some(t)) = (pts.iter().position(|y| y == p), p.best_tank())
        {
            picks.push((i, t.half));
        }
    };
    for q in QS {
        add(
            &r.points,
            best_real(&r.sites, &r.points, move |p| p.q == q && res(p)),
        );
        add(
            &chip,
            best_real(&r.sites, &chip, move |p| p.q == q && res(p)),
        );
    }
    for ramp in RAMPS {
        let sites = &r.sites;
        add(
            &r.points,
            lowest_total(sites, &r.points, &REAL, move |p| sites[p.site].ramp == ramp),
        );
    }
    picks.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    picks.dedup();
    let mut out = Vec::new();
    for (i, half) in picks {
        let p = &r.points[i];
        let tk = p.tanks.iter().find(|t| t.half == half).ok_or("no tank")?;
        let s = &r.sites[p.site];
        let t = Timing::new(s.vdd, s.ramp);
        let edge = edge_at(r, s.vdd)?;
        let g = Inductor {
            t_on: tk.main_t_on,
            ..inductor(p.q, p.fins, p.clamps, s.ramp)
        };
        let gt = GateTank {
            cell: Inductor {
                c_nom: tk.c_gate,
                q: TANK_Q,
                fins_t: tk.fins.0,
                fins_c: tk.fins.1,
                t_on: tk.t_on,
            },
            half,
        };
        let s_sim = sim(b);
        let key = sweep_cache_key::in_situ_key(
            &format!(
                "be overshoot {} {:e} {} {} {} {half:e} {:e} {:e} {edge:e}",
                s.vdd, s.ramp, p.q, p.fins, p.clamps, tk.main_t_on, tk.t_on
            ),
            &s_sim,
            &t,
            (&g, &gt),
            (LOAD, edge),
        )?;
        let v = cache.numbers(&key, || {
            Ok(vec![
                breakeven_gate::in_situ(&s_sim, &t, &g, &gt, LOAD, edge)?.overshoot,
            ])
        })?[0];
        log(&format!("{key}: {:.0} mV", v * 1e3));
        out.push(Overshoot {
            point: i,
            half,
            volts: v,
        });
    }
    Ok(out)
}

/// The buffer on the best point's generator (see [`Driven`]).
pub fn driven(
    cache: &mut Cache,
    b: &Bench,
    r: &Results,
    log: &impl Fn(&str),
) -> Result<Option<Driven>, String> {
    let Some((s, p, ..)) = best_real(&r.sites, &r.points, |_| true) else {
        return Ok(None);
    };
    let point = r.points.iter().position(|x| x == p).ok_or("no point")?;
    let t = Timing::new(s.vdd, s.ramp);
    let edge = r.edges.iter().find(|e| e.0 == s.vdd).ok_or("no edge")?.1;
    let g = Generator::Inductor(Inductor {
        t_on: p.t_on,
        ..inductor(p.q, p.fins, p.clamps, s.ramp)
    });
    let cells = s.buffers();
    let base = format!(
        "be driven {} {:e} {} {} {} {:e} {edge:e}",
        s.vdd, s.ramp, p.q, p.fins, p.clamps, p.t_on
    );
    let key = sweep_cache_key::driven_key(&base, b, &t, &g, (LOAD, cells, edge), None)?;
    let run_bench = || -> Result<(Outcome, GenRun), String> {
        let st = clockgen_run::standalone(&sim(b), &t, &g, LOAD, edge)?.start;
        let (o, run, _) = clockgen_run::bench(b.tools(), &b.setup, &t, &g, cells, &st, edge)?;
        Ok((o, run))
    };
    let mut gen_run = None;
    let outcome = cache.outcome(&key, || {
        let (o, run) = run_bench()?;
        gen_run = Some(run);
        Ok(o)
    })?;
    let x = cache.numbers(&format!("gen {key}"), || match gen_run.take() {
        Some(run) => Ok(run.numbers()),
        None => run_bench().map(|(_, run)| run.numbers()),
    })?;
    let run = GenRun::from_numbers(&x)?;
    log(&format!(
        "{key}: cell {:.2} aJ (ideal clocks {:.2} aJ)",
        outcome.per_op() * 1e18,
        s.e() * 1e18
    ));
    Ok(Some(Driven {
        point,
        outcome,
        run,
    }))
}
