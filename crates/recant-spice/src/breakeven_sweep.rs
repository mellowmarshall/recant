//! The runs of the break-even map (issue #130; the model and the plan of
//! points are in [`crate::breakeven`]). Every result is cached by its
//! inputs, so a stopped sweep resumes.

use std::path::Path;

use crate::breakeven::{
    CLAMPS, Drive, FORCED_RESONANT, Point, QS, RAMPS, Site, TRANSFER_FINS, Tank, VDDS, best,
    worth_resonant,
};
use crate::breakeven_followup::{self as followup, Driven, Overshoot};
use crate::breakeven_gate::{
    self, GateTank, MAIN_CLAMPS, TANK_HALVES, TANK_Q, TANK_SIZES, TankRun,
};
use crate::clockgen::Inductor;
use crate::clockgen_measure::GenRun;
use crate::clockgen_results::gate_real;
use crate::clockgen_run::{self, Chain, Sim};
use crate::clockgen_sweep::{FLAVOR, LOAD};
use crate::clocks::Timing;
use crate::s2lal::Cell;
use crate::s2lal_bench;
use crate::s2lal_cache::Cache;
use crate::s2lal_leakage;
use crate::s2lal_load::Fanout;
use crate::s2lal_reference::RANDOM_ALPHA;
use crate::s2lal_sweep::Bench;
use crate::sweep_cache_key;

/// Everything the report shows.
#[derive(Debug, Default)]
pub struct Results {
    /// The sites, supply-major.
    pub sites: Vec<Site>,
    /// The generator points.
    pub points: Vec<Point>,
    /// The gate-driver chains: supply, fins, PMOS, measurement.
    pub chains: Vec<(f64, u32, bool, Chain)>,
    /// The gate edge (0–100%) of every generator gate source per supply:
    /// the slowest chain edge there.
    pub edges: Vec<(f64, f64)>,
    /// The buffer on the best point's generator ([`Driven`]).
    pub driven: Option<Driven>,
    /// The transfer gate's gate overshoot with the tank at the points the
    /// verdict names ([`crate::breakeven_followup::overshoots`]).
    pub overshoots: Vec<Overshoot>,
}

/// The chains at one supply: fins, PMOS, measurement.
pub(crate) type Chains = Vec<(u32, bool, Chain)>;

pub(crate) fn chains_at(r: &Results, vdd: f64) -> Chains {
    r.chains
        .iter()
        .filter(|c| c.0 == vdd)
        .map(|c| (c.1, c.2, c.3))
        .collect()
}

/// The simulator of the map.
fn bench(tools_dir: &Path) -> Result<Bench, String> {
    Bench::load(tools_dir, FLAVOR)
}

pub(crate) fn sim(b: &Bench) -> Sim<'_> {
    Sim {
        tools: b.tools(),
        pair: &b.setup.pair,
        temp: b.setup.temp,
    }
}

/// The chains at `vdd` (added to `r`): the gate edge there and the CMOS
/// inverter's leakage power.
fn at_supply(
    cache: &mut Cache,
    b: &Bench,
    r: &mut Results,
    vdd: f64,
    log: &impl Fn(&str),
) -> Result<(f64, f64), String> {
    let sim = sim(b);
    let mut sizes: Vec<u32> = TRANSFER_FINS
        .iter()
        .chain(&CLAMPS)
        .copied()
        .chain(TANK_SIZES.iter().flat_map(|&(a, b)| [a, b]))
        .collect();
    sizes.sort();
    sizes.dedup();
    for &fins in &sizes {
        for pmos in [false, true] {
            let ck = sweep_cache_key::chain_key(
                &format!("be chain {vdd} {fins} {pmos}"),
                &sim,
                vdd,
                fins,
                pmos,
            )?;
            let x = cache.numbers(&ck, || {
                let c = clockgen_run::chain(&sim, vdd, fins, pmos)?;
                Ok(vec![c.e_pulse, c.p_leak, c.edge])
            })?;
            let c = Chain {
                e_pulse: x[0],
                p_leak: x[1],
                edge: x[2],
            };
            r.chains.push((vdd, fins, pmos, c));
        }
    }
    let edge = chains_at(r, vdd)
        .iter()
        .map(|c| c.2.pwl_edge())
        .fold(0.0, f64::max);
    log(&format!("{vdd} V: gate edge {:.1} ps", edge * 1e12));
    r.edges.push((vdd, edge));
    let lk = sweep_cache_key::inverter_leak_key(
        &format!("be cmos leak {vdd}"),
        b.tools(),
        sim.pair,
        sim.temp,
        vdd,
    )?;
    let leak = cache.numbers(&lk, || {
        Ok(vec![s2lal_leakage::inverter(
            b.tools(),
            sim.pair,
            sim.temp,
            vdd,
        )?])
    })?[0];
    Ok((edge, leak))
}

/// The site at `vdd` and `ramp` (added to `r`), with the CMOS inverter's
/// leakage power `leak`: its index.
fn site(
    cache: &mut Cache,
    b: &Bench,
    r: &mut Results,
    vdd: f64,
    ramp: f64,
    leak: f64,
    log: &impl Fn(&str),
) -> Result<usize, String> {
    let t = Timing::new(vdd, ramp);
    let setup = b.setup.with_fanout(Fanout::Buffer);
    let deck = s2lal_bench::deck(&setup, Cell::Buffer, &t, false, false);
    let cell_key = sweep_cache_key::cell_deck_key(
        &format!("be cell {vdd} {ramp:e}"),
        b.tools(),
        &setup,
        &t,
        &deck,
    )?;
    let cell = cache.outcome(&cell_key, || {
        s2lal_bench::run_deck(b.tools(), &setup, Cell::Buffer, &t, &deck)
    })?;
    let cmos_key = sweep_cache_key::cmos_key(&format!("be cmos {vdd} {ramp:e}"), b, vdd, ramp, 2)?;
    let cm = cache.cmos(&cmos_key, || b.cmos(vdd, ramp, 2))?;
    let s = Site {
        vdd,
        ramp,
        cell,
        cmos: cm.at_activity(RANDOM_ALPHA, t.cycle(), leak),
    };
    log(&format!(
        "{vdd} V {} ns: E {:.2} aJ, CMOS {:.2} aJ, needs eta {:?}",
        ramp * 1e9,
        s.e() * 1e18,
        s.cmos * 1e18,
        s.eta_needed()
    ));
    r.sites.push(s);
    Ok(r.sites.len() - 1)
}

/// Run the map, taking finished runs from `cache` and adding new ones;
/// `log` gets a line per result.
pub fn run_all(tools_dir: &Path, cache: &mut Cache, log: impl Fn(&str)) -> Result<Results, String> {
    let b = bench(tools_dir)?;
    let mut r = Results::default();
    for vdd in VDDS {
        let (edge, leak) = at_supply(cache, &b, &mut r, vdd, &log)?;
        for ramp in RAMPS {
            let k = site(cache, &b, &mut r, vdd, ramp, leak, &log)?;
            if r.sites[k].eta_needed().is_some() {
                generators(cache, &sim(&b), &mut r, k, edge, &log)?;
            }
        }
    }
    followup::floor_tanks(cache, &b, &mut r, &log)?;
    r.driven = followup::driven(cache, &b, &r, &log)?;
    r.overshoots = followup::overshoots(cache, &b, &r, &log)?;
    Ok(r)
}

/// One point of the map alone (a spot check): the site at `vdd` and
/// `ramp`, and the flying inductor at `q` with `fins` transfer and `clamps`
/// clamp fins, with the resonant gate drives if `resonant`.
pub fn probe(
    tools_dir: &Path,
    cache: &mut Cache,
    (vdd, ramp, q, fins, clamps): (f64, f64, f64, u32, u32),
    resonant: bool,
    log: impl Fn(&str),
) -> Result<(Site, Point), String> {
    let b = bench(tools_dir)?;
    let mut r = Results::default();
    let (edge, leak) = at_supply(cache, &b, &mut r, vdd, &log)?;
    let k = site(cache, &b, &mut r, vdd, ramp, leak, &log)?;
    let t = Timing::new(vdd, ramp);
    let ch = chains_at(&r, vdd);
    let s = sim(&b);
    let mut p = pwl(cache, &s, &t, k, (q, fins, clamps), edge, &ch, &log)?;
    if resonant {
        for half in TANK_HALVES {
            let tank = self::resonant(cache, &s, &t, &p, half, edge, &ch, &log)?;
            p.tanks.push(tank);
        }
    }
    Ok((r.sites.swap_remove(k), p))
}

/// The generator points of site `k` (see [`crate::breakeven`]).
fn generators(
    cache: &mut Cache,
    sim: &Sim,
    r: &mut Results,
    k: usize,
    edge: f64,
    log: &impl Fn(&str),
) -> Result<(), String> {
    let (vdd, ramp) = (r.sites[k].vdd, r.sites[k].ramp);
    let needed = r.sites[k].eta_needed();
    let ch = chains_at(r, vdd);
    let t = Timing::new(vdd, ramp);
    let mut pts = Vec::new();
    for fins in TRANSFER_FINS {
        pts.push(pwl(
            cache,
            sim,
            &t,
            k,
            (QS[0], fins, CLAMPS[0]),
            edge,
            &ch,
            log,
        )?);
    }
    let mut picks: Vec<u32> = [Drive::Ideal, Drive::Chain]
        .iter()
        .filter_map(|&d| best(&pts, d, |_| true).map(|p| p.fins))
        .collect();
    let forced = (vdd, ramp) == (FORCED_RESONANT.0, FORCED_RESONANT.1);
    if forced {
        picks.push(FORCED_RESONANT.2);
    }
    picks.sort();
    picks.dedup();
    for q in QS {
        for clamps in CLAMPS {
            for &fins in &picks {
                if (q, clamps) != (QS[0], CLAMPS[0]) {
                    pts.push(pwl(cache, sim, &t, k, (q, fins, clamps), edge, &ch, log)?);
                }
            }
        }
    }
    for p in &mut pts {
        let ideal = p.eta(Drive::Ideal).unwrap_or(f64::MIN);
        if worth_resonant(ideal, needed) || (forced && p.fins == FORCED_RESONANT.2) {
            for half in TANK_HALVES {
                let tank = resonant(cache, sim, &t, p, half, edge, &ch, log)?;
                p.tanks.push(tank);
            }
        }
    }
    r.points.extend(pts);
    Ok(())
}

/// The calibrated flying inductor `(q, transfer fins, clamp fins)` with
/// PWL gate sources.
#[allow(clippy::too_many_arguments)]
fn pwl(
    cache: &mut Cache,
    sim: &Sim,
    t: &Timing,
    site: usize,
    (q, fins, clamps): (f64, u32, u32),
    edge: f64,
    ch: &Chains,
    log: &impl Fn(&str),
) -> Result<Point, String> {
    let g = inductor(q, fins, clamps, t.ramp);
    let key = sweep_cache_key::calibrate_key(
        &format!("be cal {} {:e} {q} {fins} {clamps} {edge:e}", t.vdd, t.ramp),
        sim,
        t,
        g,
        LOAD,
        edge,
    )?;
    let x = cache.numbers(&key, || {
        let (cal, run) = clockgen_run::calibrate(sim, t, g, LOAD, edge)?;
        Ok([vec![cal.t_on], run.numbers()].concat())
    })?;
    let run = GenRun::from_numbers(&x[1..])?;
    let gate_real = gate_real(&run.pulses, ch, t.cycle())?;
    let p = Point {
        site,
        q,
        fins,
        clamps,
        t_on: x[0],
        run,
        gate_real,
        tanks: Vec::new(),
    };
    log(&format!(
        "{key}: eta ideal {:.4}, chain {:.4}",
        p.eta(Drive::Ideal).unwrap_or(f64::NAN),
        p.eta(Drive::Chain).unwrap_or(f64::NAN)
    ));
    Ok(p)
}

pub(crate) fn inductor(q: f64, fins_t: u32, fins_c: u32, ramp: f64) -> Inductor {
    Inductor {
        c_nom: LOAD,
        q,
        fins_t,
        fins_c,
        t_on: ramp,
    }
}

/// The resonant gate drive of the point `p` with a tank of half period
/// `half` (see [`crate::breakeven_gate`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn resonant(
    cache: &mut Cache,
    sim: &Sim,
    t: &Timing,
    p: &Point,
    half: f64,
    edge: f64,
    ch: &Chains,
    log: &impl Fn(&str),
) -> Result<Tank, String> {
    let (vdd, ramp) = (t.vdd, t.ramp);
    let cg_key =
        sweep_cache_key::cgate_key(&format!("be cgate {vdd} {}", p.fins), sim, vdd, p.fins)?;
    let c_gate = cache.numbers(&cg_key, || {
        Ok(vec![breakeven_gate::gate_cap(sim, vdd, p.fins)?])
    })?[0];
    // the tank's own switches: the sizes with the lower isolated loss
    let mut tanks = Vec::new();
    for (tf, tc) in TANK_SIZES {
        let tank = GateTank {
            cell: Inductor {
                c_nom: c_gate,
                q: TANK_Q,
                fins_t: tf,
                fins_c: tc,
                t_on: half,
            },
            half,
        };
        let key = sweep_cache_key::tank_cal_key(
            &format!(
                "be tank {vdd} {ramp:e} {} {tf} {tc} {half:e} {edge:e}",
                p.fins
            ),
            sim,
            t,
            tank,
            p.fins,
            edge,
        )?;
        let x = cache.numbers(&key, || {
            let (cal, run) = breakeven_gate::calibrate_isolated(sim, t, tank, p.fins, edge)?;
            Ok([vec![cal.cell.t_on], run.numbers()].concat())
        })?;
        let run = TankRun::from_numbers(&x[1..])?;
        let loss = run.supply + gate_real(&run.pulses, ch, t.cycle())?;
        log(&format!(
            "{key}: t_on {:.0} ps, edge {:.0} ps, loss {:.3} pJ",
            x[0] * 1e12,
            run.edge * 1e12,
            loss * 1e12
        ));
        let cell = Inductor {
            t_on: x[0],
            ..tank.cell
        };
        tanks.push((GateTank { cell, half }, loss));
    }
    let (tank, isolated_loss) = tanks
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .ok_or("no tank")?;
    let g = inductor(p.q, p.fins, p.clamps, ramp);
    let key = sweep_cache_key::in_situ_cal_key(
        &format!(
            "be res {vdd} {ramp:e} {} {} {} {} {} {half:e} {:e} {edge:e}",
            p.q, p.fins, p.clamps, tank.cell.fins_t, tank.cell.fins_c, tank.cell.t_on
        ),
        sim,
        t,
        (g, &tank),
        (LOAD, edge),
    )?;
    let x = cache.numbers(&key, || {
        let (cal, tank, res) = breakeven_gate::calibrate_in_situ(sim, t, g, &tank, LOAD, edge)?;
        let main = res.run.numbers();
        Ok([
            vec![cal.t_on, tank.cell.t_on, main.len() as f64],
            main,
            res.tank.numbers(),
        ]
        .concat())
    })?;
    let n = 3 + *x.get(2).ok_or("short resonant entry")? as usize;
    let run = GenRun::from_numbers(x.get(3..n).ok_or("short resonant entry")?)?;
    let tr = TankRun::from_numbers(&x[n..])?;
    let chains = (
        gate_real(
            &run.pulses[..MAIN_CLAMPS.min(run.pulses.len())],
            ch,
            t.cycle(),
        )?,
        gate_real(&tr.pulses, ch, t.cycle())?,
    );
    let out = Tank {
        half,
        fins: (tank.cell.fins_t, tank.cell.fins_c),
        c_gate,
        t_on: x[1],
        main_t_on: x[0],
        isolated_loss,
        run,
        tank: tr,
        chains,
    };
    log(&format!(
        "{key}: eta {:.4} (tank loss {:.3} pJ)",
        out.eta(),
        out.loss() * 1e12
    ));
    Ok(out)
}
