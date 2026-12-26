//! Unconditional, fail-closed disk-cache keys (`s2lal_cache::Cache`) for the
//! legacy S2LAL, 2LAL, power-clock generator, and break-even sweeps
//! (`lal2_sweep`, `s2lal_sweep`, `clockgen_sweep`, `breakeven_sweep`, and
//! `breakeven_followup`; issues #586, #2221, #2231, #2233).
//!
//! Every key appends `deck <fp> model <fp>` via [`lal2_chain_jobs::run_key`]
//! from a host-path-free deck specification and [`bank_card_key::model_text`]
//! (calibrated card plus `bsimcmg.osdi`), with no `KEPT` bypass tables.

use std::fmt::Write as _;

use crate::bank_card_key::model_text;
use crate::bank_trap_feol::portable_deck;
use crate::breakeven_gate::{self, CAP_EDGE, GateTank};
use crate::clockgen::{Generator, Inductor};
use crate::clockgen_drive::{self, CHAIN_PULSE};
use crate::clockgen_run::{
    CHAIN_TMAX, CYCLES, GEN_RELTOL, GEN_RELTOL_RETRY, GEN_TMAX, PHASE, Sim, Start, TANK_RUNS,
    TANK_TOL, WINDOW,
};
use crate::clocks::{self, Timing};
use crate::deck::Tools;
use crate::devices::{self, Pair};
use crate::lal2_chain_jobs::run_key;
use crate::s2lal::{self, Cell};
use crate::s2lal_bench::{self, Deck, STEPS_PER_RAMP, Setup};
use crate::s2lal_leakage;
use crate::s2lal_load::Fanout;
use crate::s2lal_reference::{self, CMOS_EDGE, RC_SETTLE};
use crate::s2lal_sweep::Bench;

/// Build a sweep cell once. The key and the transient use the same load,
/// metering, pattern and deck, including the sine and null-cycle runs.
pub(crate) fn cell_run(
    base: &str,
    b: &Bench,
    cell: Cell,
    t: &Timing,
    load: Fanout,
    (meter, null): (bool, bool),
) -> Result<(String, Setup, Deck), String> {
    b.setup.check()?;
    s2lal_bench::check_timing(t)?;
    let (nm, pm) = b.tg.flavor.models();
    let pair = &b.setup.pair;
    if pair.nmos.model != nm || pair.pmos.model != pm {
        return Err(format!("sweep models do not match {:?}", b.tg.flavor));
    }
    let s = b.setup.with_fanout(load);
    let d = s2lal_bench::deck(&s, cell, t, meter, null);
    let key = cell_deck_key(base, b.tools(), &s, t, &d)?;
    Ok((key, s, d))
}

/// Cache key for a single-deck [`s2lal_bench::run_deck`] run on `d`.
pub fn cell_deck_key(
    base: &str,
    tools: &Tools,
    s: &Setup,
    t: &Timing,
    d: &Deck,
) -> Result<String, String> {
    s.check()?;
    s2lal_bench::check_timing(t)?;
    let step = s2lal_bench::tmax(t);
    s2lal_bench::check_step(step)?;
    let flat = s2lal_bench::flat_suffix(t);
    let spec = format!(
        ".temp {} vdd {} cycles {} tmax {:e} ideal={}{flat}\n{}",
        s.temp, t.vdd, d.cycles, step, d.ideal_clocks, d.text
    );
    Ok(run_key(base, &spec, &model_text(tools)?))
}

/// Cache key for [`s2lal_leakage::cell`] on bench `b` for `cell` at `vdd`.
pub fn cell_leak_key(base: &str, b: &Bench, cell: Cell, vdd: f64) -> Result<String, String> {
    let deck = s2lal_leakage::key_deck(b.tools(), &b.setup, cell, vdd);
    Ok(run_key(base, &deck, &model_text(b.tools())?))
}

/// Cache key for [`s2lal_leakage::inverter`] across both input states.
pub fn inverter_leak_key(
    base: &str,
    tools: &Tools,
    pair: &Pair,
    temp: f64,
    vdd: f64,
) -> Result<String, String> {
    let lo = portable_deck(&devices::inverter_leakage(tools, pair, temp, vdd, false));
    let hi = portable_deck(&devices::inverter_leakage(tools, pair, temp, vdd, true));
    let spec = format!("{lo}\n{hi}");
    Ok(run_key(base, &spec, &model_text(tools)?))
}

/// Cache key for [`s2lal_reference::rc`] at `vdd`, `(r, c)`, and `ramp`.
pub fn rc_key(
    base: &str,
    tools: &Tools,
    vdd: f64,
    (r, c): (f64, f64),
    ramp: f64,
) -> Result<String, String> {
    let tmax = ramp.max(r * c) / STEPS_PER_RAMP;
    let body = s2lal_reference::rc_body(vdd, r, c, ramp);
    let spec = format!(".temp 25 vdd {vdd} tmax {tmax:e} settle {RC_SETTLE}\n{body}");
    Ok(run_key(base, &spec, &model_text(tools)?))
}

/// Cache key for [`Bench::cmos`] (`s2lal_reference::cmos`) at `vdd`, `ramp`,
/// and `gates` 1-fin load gates.
pub fn cmos_key(
    base: &str,
    b: &Bench,
    vdd: f64,
    ramp: f64,
    gates: usize,
) -> Result<String, String> {
    let s = &b.setup;
    let period = Timing::new(vdd, ramp).cycle();
    let load = gates as f64 * s.gate_cap;
    let tmax = (CMOS_EDGE / 10.0).max(period / 4000.0);
    let body = s2lal_reference::cmos_body(&s.pair, vdd, load, period);
    let spec = format!(
        ".temp {} vdd {vdd} period {period:e} tmax {tmax:e}\n{body}",
        s.temp
    );
    Ok(run_key(base, &spec, &model_text(b.tools())?))
}

/// Cache key for [`crate::clockgen_run::chain`] at `vdd`, `fins`, and `pmos`.
pub fn chain_key(base: &str, sim: &Sim, vdd: f64, fins: u32, pmos: bool) -> Result<String, String> {
    let body = clockgen_drive::chain_body(sim.pair, vdd, fins, pmos);
    let spec = format!(
        ".temp {} vdd {vdd} pulse {CHAIN_PULSE:?} tmax {CHAIN_TMAX:e}\n{body}",
        sim.temp
    );
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}

fn standalone_spec(sim: &Sim, t: &Timing, g: &Generator, c_load: f64, edge: f64) -> String {
    let rails = [clocks::hat(PHASE), clocks::cup(PHASE)];
    let net = g.net(
        sim.pair,
        t,
        PHASE,
        [rails[0].as_str(), rails[1].as_str()],
        CYCLES,
        edge,
    );
    format!(
        ".temp {} vdd {} load {c_load:e} cycles {CYCLES} window {WINDOW} tmax {GEN_TMAX:e} \
         reltol {GEN_RELTOL:e}/{GEN_RELTOL_RETRY:e} tank_tol {TANK_TOL:e} tank_runs {TANK_RUNS}\n{}",
        sim.temp, t.vdd, net.text
    )
}

/// Cache key for [`crate::clockgen_run::standalone`] (run or start state).
pub fn standalone_key(
    base: &str,
    sim: &Sim,
    t: &Timing,
    g: &Generator,
    c_load: f64,
    edge: f64,
) -> Result<String, String> {
    let spec = standalone_spec(sim, t, g, c_load, edge);
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}

/// Cache key for multi-deck [`crate::clockgen_run::calibrate`] on `ind`.
pub fn calibrate_key(
    base: &str,
    sim: &Sim,
    t: &Timing,
    ind: Inductor,
    c_load: f64,
    edge: f64,
) -> Result<String, String> {
    let probe = Inductor {
        t_on: t.tick() - 2.0 * edge,
        ..ind
    };
    let body = standalone_spec(sim, t, &Generator::Inductor(probe), c_load, edge);
    let spec = format!("calibrate fallback={:e} edge={edge:e}\n{body}", t.ramp);
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}

/// Cache key for [`crate::clockgen_run::bench`] driven runs (`st = Some` when
/// the standalone start state is already known, `None` when `standalone` runs
/// inline on `load`).
pub fn driven_key(
    base: &str,
    b: &Bench,
    t: &Timing,
    g: &Generator,
    (load, cells, edge): (f64, f64, f64),
    st: Option<&Start>,
) -> Result<String, String> {
    let s = &b.setup;
    let cell = Cell::Buffer;
    let cycles = 2 * s2lal::pattern(cell, false).len();
    let net = g.net(&s.pair, t, PHASE, ["cga", "cgb"], cycles, edge);
    let buf = s2lal_bench::deck(s, cell, t, false, false).text;
    let mut start_spec = String::new();
    match st {
        Some(st) => {
            let _ = write!(start_spec, "start tanks={}", st.tanks.len());
            for x in &st.tanks {
                let _ = write!(start_spec, " {:016x}", x.to_bits());
            }
            let _ = write!(
                start_spec,
                " rec={}/{:016x}/{}",
                st.rec.phase,
                st.rec.step.to_bits(),
                st.rec.values.len()
            );
            for x in &st.rec.values {
                let _ = write!(start_spec, " {:016x}", x.to_bits());
            }
        }
        None => {
            let sim = Sim {
                tools: b.tools(),
                pair: &s.pair,
                temp: s.temp,
            };
            start_spec = standalone_spec(&sim, t, g, load, edge);
        }
    }
    let spec = format!(
        ".temp {} vdd {} cells {cells:e} load {load:e} edge {edge:e} tmax {:e} \
         reltol {GEN_RELTOL:e}/{GEN_RELTOL_RETRY:e}\n{buf}\n{}\n{start_spec}",
        s.temp,
        t.vdd,
        s2lal_bench::tmax(t),
        net.text
    );
    Ok(run_key(base, &spec, &model_text(b.tools())?))
}

/// Cache key for [`breakeven_gate::gate_cap`] at `vdd` and `fins`.
pub fn cgate_key(base: &str, sim: &Sim, vdd: f64, fins: u32) -> Result<String, String> {
    let body = breakeven_gate::gate_cap_body(sim, vdd, fins);
    let spec = format!(
        ".temp {} vdd {vdd} cap_edge {CAP_EDGE:e} tmax 1e-12\n{body}",
        sim.temp
    );
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}

/// Cache key for multi-deck [`breakeven_gate::calibrate_isolated`] on `tank`.
pub fn tank_cal_key(
    base: &str,
    sim: &Sim,
    t: &Timing,
    tank: GateTank,
    fins: u32,
    edge: f64,
) -> Result<String, String> {
    let probe = GateTank {
        cell: Inductor {
            t_on: 0.5 * t.ramp - 2.0 * edge,
            ..tank.cell
        },
        half: tank.half,
    };
    let body = breakeven_gate::isolated_body(sim, t, &probe, fins, edge);
    let spec = format!(
        ".temp {} vdd {} half {:e} edge {edge:e} cycles {CYCLES} window {WINDOW} tmax {GEN_TMAX:e}\n{body}",
        sim.temp, t.vdd, tank.half
    );
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}

/// Cache key for multi-deck [`breakeven_gate::calibrate_in_situ`].
pub fn in_situ_cal_key(
    base: &str,
    sim: &Sim,
    t: &Timing,
    (g, tank): (Inductor, &GateTank),
    (c_load, edge): (f64, f64),
) -> Result<String, String> {
    let probe = Inductor {
        t_on: t.tick() - tank.cell.t_on - 3.0 * edge,
        ..g
    };
    let body = breakeven_gate::in_situ_body(sim, t, &probe, tank, c_load, edge);
    let spec = format!(
        "cal_in_situ .temp {} vdd {} ramp {:e} edge {edge:e} cycles {CYCLES} window {WINDOW} \
         tmax {GEN_TMAX:e} reltol {GEN_RELTOL:e}/{GEN_RELTOL_RETRY:e}\n{body}",
        sim.temp, t.vdd, t.ramp
    );
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}

/// Cache key for [`breakeven_gate::in_situ`] (including gate overshoot).
pub fn in_situ_key(
    base: &str,
    sim: &Sim,
    t: &Timing,
    (g, tank): (&Inductor, &GateTank),
    (c_load, edge): (f64, f64),
) -> Result<String, String> {
    let body = breakeven_gate::in_situ_body(sim, t, g, tank, c_load, edge);
    let spec = format!(
        "in_situ .temp {} vdd {} cycles {CYCLES} window {WINDOW} tmax {GEN_TMAX:e} \
         reltol {GEN_RELTOL:e}/{GEN_RELTOL_RETRY:e}\n{body}",
        sim.temp, t.vdd
    );
    Ok(run_key(base, &spec, &model_text(sim.tools)?))
}
