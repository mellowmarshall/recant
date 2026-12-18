//! The power-clock experiments of issue #105 (binary `recant-clockgen`), on
//! the #88 bench: the LVT buffer at 0.7 V with 1 ns ramps and the buffer
//! load (TT, 25 °C). [`crate::clockgen_report`] writes them out.
//!
//! 1. **Rail flatness.** The buffer's energy per operation with one rail of
//!    its clock pair perturbed ([`Kind`], [`OFFSETS`]); the spec is the
//!    smallest perturbation that adds 10% ([`spec`]).
//! 2. **Ramp shape.** Linear against half-cosine ramps with ideal flats, at
//!    [`SHAPE_RAMPS`].
//! 3. **Flying inductor.** One pair on a linear load of [`LOAD`] per rail
//!    (the clock capacitance of [`Results::cells`] buffers, from the
//!    per-phase energy the ideal clocks deliver), over [`QS`] and
//!    [`TRANSFER_FINS`] with [`CLAMP_FINS`]`[1]` clamps, the transfer time
//!    calibrated for each; then, at [`REAL_Q`] with the best transfer gate,
//!    the other clamp sizes and the load ±30% ([`LOAD_SCALES`], timing kept).
//! 4. **Stepwise.** [`STEPS`] × [`STEP_FINS`] (less [`STEP_CUT`]), tanks of [`TANK_RATIO`] times
//!    the load; the best of each `N` at ±30% load.
//! 5. **Buffer on the generators.** The best flying inductor at [`REAL_Q`]
//!    and the best stepwise driver drive the buffer
//!    ([`crate::clockgen_run::bench`]).
//!
//! The gate drive is measured once per switch size and type
//! ([`crate::clockgen_run::chain`]); every gate source of the generator
//! runs uses the slowest chain edge ([`Results::edge`]). "Best" is the
//! highest efficiency with the real gate drive.

use std::path::Path;

use crate::asap7::Flavor;
use crate::clockgen::{Generator, Inductor, Stepwise};
use crate::clockgen_measure::GenRun;
use crate::clockgen_results::{self, Driven, GenPoint, Kind, Results, best, flat_spec, gate_real};
use crate::clockgen_run::{self, Chain, Sim, Start};
use crate::clockgen_wave::{self, Recorded};
use crate::clocks::Timing;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Outcome};
use crate::s2lal_cache::Cache;
use crate::s2lal_leakage;
use crate::s2lal_load::Fanout;
use crate::s2lal_reference::RANDOM_ALPHA;
use crate::s2lal_sweep::Bench;
use crate::sweep_cache_key;

/// Supply, volts.
pub const VDD: f64 = 0.7;

/// Ramp time, seconds.
pub const RAMP: f64 = 1e-9;

/// The flavor.
pub const FLAVOR: Flavor = Flavor::Lvt;

/// Perturbations of experiment 1, volts.
pub const OFFSETS: [f64; 5] = [2e-3, 5e-3, 10e-3, 20e-3, 50e-3];

/// Ramps of experiment 2, seconds.
pub const SHAPE_RAMPS: [f64; 2] = [100e-12, 1e-9];

/// The nominal load of one rail of a generator, farads.
pub const LOAD: f64 = 20e-12;

/// Inductor quality factors.
pub const QS: [f64; 3] = [10.0, 20.0, 50.0];

/// The quality factor of an on-chip or package inductor taken as realistic.
pub const REAL_Q: f64 = 20.0;

/// Fins of each transfer-gate device.
pub const TRANSFER_FINS: [u32; 5] = [100, 300, 1000, 3000, 10000];

/// Fins of each clamp (the middle one in the main sweep).
pub const CLAMP_FINS: [u32; 3] = [300, 1000, 3000];

/// Load variations, times [`LOAD`].
pub const LOAD_SCALES: [f64; 2] = [0.7, 1.3];

/// Steps of the stepwise driver.
pub const STEPS: [usize; 2] = [4, 8];

/// Fins of each stepwise switch device.
pub const STEP_FINS: [u32; 4] = [300, 1000, 3000, 10000];

/// Stepwise points cut, `(steps, fins)`: `N = 8` at 10⁴ fins did not finish
/// in 10 minutes (the time step collapsed), and it cannot be the best: at
/// 10⁴ fins `N = 4` already loses more to its gate drive than it moves
/// (real-drive efficiency −0.59), and `N = 8` at 3000 fins is below zero.
pub const STEP_CUT: [(usize, u32); 1] = [(8, 10000)];

/// Tank capacitance, times [`LOAD`].
pub const TANK_RATIO: f64 = 10.0;

fn outcome(
    cache: &mut Cache,
    key: &str,
    run: impl FnOnce() -> Result<Outcome, String>,
    log: &impl Fn(&str),
) -> Result<Outcome, String> {
    let o = cache.outcome(key, run)?;
    log(&format!("{key}: {:.4} aJ/op", o.per_op() * 1e18));
    Ok(o)
}

/// Run every experiment, taking finished runs from `cache` and adding new
/// ones; `log` gets a line per run.
pub fn run_all(tools_dir: &Path, cache: &mut Cache, log: impl Fn(&str)) -> Result<Results, String> {
    let b = Bench::load(tools_dir, FLAVOR)?;
    let s = b.setup.with_fanout(Fanout::Buffer);
    let sim = Sim {
        tools: b.tools(),
        pair: &s.pair,
        temp: s.temp,
    };
    let t = Timing::new(VDD, RAMP);
    let mut r = Results::default();
    let cell = Cell::Buffer;
    let cycles = 2 * crate::s2lal::pattern(cell, false).len();
    let base_deck = s2lal_bench::deck(&s, cell, &t, false, false);
    let base_key = sweep_cache_key::cell_deck_key("cell baseline", b.tools(), &s, &t, &base_deck)?;
    let base = outcome(
        cache,
        &base_key,
        || s2lal_bench::run_deck(b.tools(), &s, cell, &t, &base_deck),
        &log,
    )?;
    r.c_cell = clockgen_results::c_cell(&base, VDD);
    r.cells = (LOAD / r.c_cell).round();
    r.baseline = Some(base);
    let cm_key = sweep_cache_key::cmos_key("cmos fo1", &b, VDD, RAMP, 2)?;
    let cm = cache.cmos(&cm_key, || b.cmos(VDD, RAMP, 2))?;
    let leak_key =
        sweep_cache_key::inverter_leak_key("cmos leak", b.tools(), &s.pair, s.temp, VDD)?;
    let leak = cache.numbers(&leak_key, || {
        Ok(vec![s2lal_leakage::inverter(
            b.tools(),
            &s.pair,
            s.temp,
            VDD,
        )?])
    })?;
    r.cmos = cm.at_activity(RANDOM_ALPHA, t.cycle(), leak[0]);
    // 1. rail flatness
    let knots = clockgen_wave::dense_knots(&t, cycles);
    for kind in Kind::ALL {
        for dv in OFFSETS {
            let p = kind.perturb(dv);
            let d = s2lal_bench::deck_with(&s, cell, &t, false, false, &knots, &|i, x| {
                clockgen_wave::perturbed(&t, &p, i, x)
            });
            let fk = sweep_cache_key::cell_deck_key(
                &format!("flat {kind:?} {dv:e}"),
                b.tools(),
                &s,
                &t,
                &d,
            )?;
            let o = outcome(
                cache,
                &fk,
                || s2lal_bench::run_deck(b.tools(), &s, cell, &t, &d),
                &log,
            )?;
            r.flat.push((kind, dv, o));
        }
    }
    // 2. ramp shape
    for ramp in SHAPE_RAMPS {
        let tr = Timing::new(VDD, ramp);
        let d_lin = s2lal_bench::deck(&s, cell, &tr, false, false);
        let k_lin = sweep_cache_key::cell_deck_key(
            &format!("shape linear {ramp:e}"),
            b.tools(),
            &s,
            &tr,
            &d_lin,
        )?;
        let lin = outcome(
            cache,
            &k_lin,
            || s2lal_bench::run_deck(b.tools(), &s, cell, &tr, &d_lin),
            &log,
        )?;
        let k = clockgen_wave::dense_knots(&tr, cycles);
        let mut d_half = s2lal_bench::deck_with(&s, cell, &tr, false, false, &k, &|i, x| {
            clockgen_wave::shaped(&tr, i, x)
        });
        d_half.ideal_clocks = true;
        let k_half = sweep_cache_key::cell_deck_key(
            &format!("shape half-sine {ramp:e}"),
            b.tools(),
            &s,
            &tr,
            &d_half,
        )?;
        let half = outcome(
            cache,
            &k_half,
            || s2lal_bench::run_deck(b.tools(), &s, cell, &tr, &d_half),
            &log,
        )?;
        r.shape.push((ramp, lin, half));
    }
    // gate drive
    let mut sizes: Vec<u32> = TRANSFER_FINS
        .iter()
        .chain(&CLAMP_FINS)
        .chain(&STEP_FINS)
        .copied()
        .collect();
    sizes.sort();
    sizes.dedup();
    for &fins in &sizes {
        for pmos in [false, true] {
            let ck =
                sweep_cache_key::chain_key(&format!("chain {fins} {pmos}"), &sim, VDD, fins, pmos)?;
            let x = cache.numbers(&ck, || {
                let c = clockgen_run::chain(&sim, VDD, fins, pmos)?;
                Ok(vec![c.e_pulse, c.p_leak, c.edge])
            })?;
            let c = Chain {
                e_pulse: x[0],
                p_leak: x[1],
                edge: x[2],
            };
            log(&format!(
                "chain {fins} {pmos}: {:.4e} J/pulse, edge {:.1} ps",
                c.e_pulse,
                c.edge * 1e12
            ));
            r.chains.push((fins, pmos, c));
        }
    }
    r.edge = r.chains.iter().map(|c| c.2.pwl_edge()).fold(0.0, f64::max);
    let edge = r.edge;
    // 3. flying inductor
    // `cal`: calibrate the flying inductor's transfer time on this load
    let point = |cache: &mut Cache,
                 g: Generator,
                 load: f64,
                 cal: bool,
                 r: &Results|
     -> Result<GenPoint, String> {
        let base = format!("gen {g:?} {load:e} {edge:e}");
        let (key, generator, run) = match g {
            Generator::Inductor(ind) if cal => {
                let k = sweep_cache_key::calibrate_key(
                    &format!("cal {base}"),
                    &sim,
                    &t,
                    ind,
                    load,
                    edge,
                )?;
                let x = cache.numbers(&k, || {
                    let (cal, run) = clockgen_run::calibrate(&sim, &t, ind, load, edge)?;
                    Ok([vec![cal.t_on], run.numbers()].concat())
                })?;
                (
                    k,
                    Generator::Inductor(Inductor { t_on: x[0], ..ind }),
                    GenRun::from_numbers(&x[1..])?,
                )
            }
            _ => {
                let k = sweep_cache_key::standalone_key(&base, &sim, &t, &g, load, edge)?;
                let x = cache.numbers(&k, || {
                    Ok(clockgen_run::standalone(&sim, &t, &g, load, edge)?
                        .run
                        .numbers())
                })?;
                (k, g, GenRun::from_numbers(&x)?)
            }
        };
        let gate_real = gate_real(&run.pulses, &r.chains, t.cycle())?;
        let p = GenPoint {
            generator,
            load,
            buffers: r.cells * load / LOAD,
            calibrated: cal,
            run,
            gate_real,
        };
        log(&format!(
            "{key}: eta ideal {:.4}, real {:.4}",
            p.eta_ideal(),
            p.eta_real()
        ));
        Ok(p)
    };
    let ind = |q, fins_t, fins_c| {
        Generator::Inductor(Inductor {
            c_nom: LOAD,
            q,
            fins_t,
            fins_c,
            t_on: RAMP,
        })
    };
    for q in QS {
        for ft in TRANSFER_FINS {
            let p = point(cache, ind(q, ft, CLAMP_FINS[1]), LOAD, true, &r)?;
            r.inductor.push(p);
        }
    }
    let real_q = |p: &GenPoint| matches!(p.generator, Generator::Inductor(i) if i.q == REAL_Q);
    let best_ind = best(&r.inductor, LOAD, real_q)
        .ok_or("no inductor")?
        .clone();
    let Generator::Inductor(bi) = best_ind.generator else {
        return Err("no inductor".into());
    };
    for fc in [CLAMP_FINS[0], CLAMP_FINS[2]] {
        let p = point(cache, ind(REAL_Q, bi.fins_t, fc), LOAD, true, &r)?;
        r.inductor.push(p);
    }
    let best_ind = best(&r.inductor, LOAD, real_q)
        .ok_or("no inductor")?
        .clone();
    for k in LOAD_SCALES {
        for cal in [false, true] {
            let p = point(cache, best_ind.generator, k * LOAD, cal, &r)?;
            r.inductor.push(p);
        }
    }
    // 4. stepwise
    for steps in STEPS {
        for fins in STEP_FINS {
            if STEP_CUT.contains(&(steps, fins)) {
                continue;
            }
            let g = Generator::Stepwise(Stepwise {
                steps,
                fins,
                tank: TANK_RATIO * LOAD,
            });
            let p = point(cache, g, LOAD, false, &r)?;
            r.stepwise.push(p);
        }
        let bs = best(
            &r.stepwise,
            LOAD,
            |p| matches!(p.generator, Generator::Stepwise(x) if x.steps == steps),
        )
        .ok_or("no stepwise point")?
        .clone();
        for k in LOAD_SCALES {
            let p = point(cache, bs.generator, k * LOAD, false, &r)?;
            r.stepwise.push(p);
        }
    }
    // 5. the buffer on the best generators: the best at REAL_Q, the best
    // there within the flatness spec (if another), the best stepwise
    let mut picks = vec![best_ind.clone()];
    if let Some((spec, _)) = flat_spec(&r)
        && let Some(p) = best(&r.inductor, LOAD, |p| real_q(p) && p.run.input_rms <= spec)
        && p.generator != best_ind.generator
    {
        picks.push(p.clone());
    }
    picks.push(
        best(&r.stepwise, LOAD, |_| true)
            .ok_or("no stepwise point")?
            .clone(),
    );
    for p in picks {
        let base = format!("driven {:?} {edge:e} {}", p.generator, r.cells);
        let st = start(cache, &sim, &t, &p.generator, edge, &base)?;
        let key = sweep_cache_key::driven_key(
            &base,
            &b,
            &t,
            &p.generator,
            (LOAD, r.cells, edge),
            Some(&st),
        )?;
        let drive = || clockgen_run::bench(b.tools(), &s, &t, &p.generator, r.cells, &st, edge);
        let mut run = None;
        let o = outcome(
            cache,
            &key,
            || {
                let (o, g, reltol) = drive()?;
                run = Some((g, reltol));
                Ok(o)
            },
            &log,
        )?;
        // the tolerance (NaN: the header's), then the generator; a run
        // stopped between the two entries recomputes the generator's
        let numbers = |(g, reltol): (GenRun, Option<f64>)| {
            [vec![reltol.unwrap_or(f64::NAN)], g.numbers()].concat()
        };
        let g = cache.numbers(&format!("gen {key}"), || match run.take() {
            Some(x) => Ok(numbers(x)),
            None => drive().map(|(_, g, reltol)| numbers((g, reltol))),
        })?;
        r.driven.push(Driven {
            point: p,
            outcome: o,
            reltol: (!g[0].is_nan()).then_some(g[0]),
            run: GenRun::from_numbers(&g[1..])?,
        });
    }
    Ok(r)
}

/// The final state of a standalone run of `g` on the nominal load, which
/// starts the driven run `base` (cached as the number of tanks, their
/// voltages and the record).
fn start(
    cache: &mut Cache,
    sim: &Sim,
    t: &Timing,
    g: &Generator,
    edge: f64,
    base: &str,
) -> Result<Start, String> {
    let k = sweep_cache_key::standalone_key(&format!("start {base}"), sim, t, g, LOAD, edge)?;
    let v = cache.numbers(&k, || {
        let st = clockgen_run::standalone(sim, t, g, LOAD, edge)?.start;
        Ok([vec![st.tanks.len() as f64], st.tanks, st.rec.values].concat())
    })?;
    let n = 1 + v.first().copied().ok_or("empty start")? as usize;
    let rec = Recorded::from_values(
        t,
        clockgen_run::PHASE,
        v.get(n..).ok_or("short start")?.to_vec(),
    );
    Ok(Start {
        rec,
        tanks: v[1..n].to_vec(),
    })
}
