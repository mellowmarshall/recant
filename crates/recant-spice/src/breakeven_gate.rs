//! The resonant (recovered) gate drive of the flying inductor's transfer
//! gate (issue #130): a second, small flying-inductor cell
//! ([`crate::clockgen_cell`], prefix [`TANK`]) whose two rails are the
//! transfer gate's NMOS and PMOS gates. They move oppositely, like a clock
//! pair: at each swap of the clock rails the tank swings the gates on (the
//! NMOS gate up, the PMOS gate down) and `t_on` later off again, moving the
//! gate charge through its inductor instead of dumping it, as a chain does.
//! Its own switches are driven by chains (no recursion), and it has its own
//! supply `Vgdg` (node [`TANK_SUPPLY`]), so its losses are metered apart:
//! the tank's loss is that supply's net plus its own chains' energy.
//!
//! **Sizing.** The tank's half period is one of [`TANK_HALVES`]; its
//! inductor is sized for the transfer gate's gate capacitance per gate
//! ([`gate_cap`], an ideal ramp on the gate with source and drain at
//! `Vdd / 2`) and has the quality factor [`TANK_Q`]. Its own transfer gate
//! and clamps are one of [`TANK_SIZES`] (the [`crate::breakeven_sweep`]
//! picks the one whose isolated loss is lower).
//!
//! **Calibration.** As in [`crate::clockgen_run::calibrate`], twice. First
//! the tank alone ([`isolated`]) on the transfer gate with source and drain
//! at `Vdd / 2`: a probe with a long on time finds its current's zero, and
//! its own transfer gate's turn-off edge is centred there. Then the clock
//! generator with that tank ([`in_situ`]): one probe (the clock
//! generator's transfer gate on for most of the tick) finds the clock
//! inductor's zero, the tank's own current zero in the generator (where its
//! gates load it more than alone) and the delay from a turn-off move to the
//! slower gate's mid-swing ([`TankRun::mid`]); the final run starts the
//! turn-off move that delay before the zero, with the tank's on time from
//! its zero in the generator, and the generator's clamps take the rails
//! back once the gates have swung (the tank's on time and one edge after
//! the move). The probe keeps the tank's isolated on time (a longer one
//! would swing the gates back during the probe), so a tank zero later than
//! that on time is cut; in these runs the two differ by 2–4 ps.

use crate::clockgen::{GDD, Gate, Inductor, Net, swaps};
use crate::clockgen_cell::{self, Drive, MAIN, Place, sense, transfer_gates};
use crate::clockgen_measure::{GenRun, Pulse, first_zero, gate_flows};
use crate::clockgen_run::{self, CYCLES, GEN_RELTOL, GEN_TMAX, PHASE, Sim, WINDOW};
use crate::clockgen_wave;
use crate::clocks::Timing;
use crate::energy::{self, Table};
use crate::ngspice;
use crate::s2lal_tran::{col, source_flow, transient};

/// The prefix of the gate-drive tank's elements.
pub const TANK: &str = "gd";

/// The gate-drive tank's supply node.
pub const TANK_SUPPLY: &str = "gdg";

/// The tank's half periods (its gates' transition time), seconds; the
/// report shows the inductance each needs.
pub const TANK_HALVES: [f64; 2] = [50e-12, 100e-12];

/// The tank inductor's quality factor (an on-chip spiral of a few nH at
/// about 5 GHz; an estimate).
pub const TANK_Q: f64 = 10.0;

/// Sizes of the tank's own switches: fins of each device of its transfer
/// gate, and of each clamp.
pub const TANK_SIZES: [(u32, u32); 4] = [(30, 30), (100, 100), (300, 300), (1000, 300)];

/// A gate-drive tank: its cell (`c_nom` the gate capacitance per gate) and
/// its half period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateTank {
    /// The flying-inductor cell.
    pub cell: Inductor,
    /// The half period its inductor is sized for, seconds.
    pub half: f64,
}

/// The node at `Vdd / 2` that holds the transfer gate's source and drain
/// in [`gate_cap`] and [`isolated`].
const MID: &str = "gdmid";

/// The edge of [`gate_cap`]'s ideal ramp, seconds.
pub const CAP_EDGE: f64 = 100e-12;

/// The deck body of [`gate_cap`] for `fins` fins at `vdd`.
pub fn gate_cap_body(sim: &Sim, vdd: f64, fins: u32) -> String {
    let [gn, gp] = transfer_gates(MAIN);
    let (t1, e) = (0.5e-9, CAP_EDGE);
    let t2 = t1 + e + 0.5e-9;
    let ramp = |from: f64, to: f64| {
        format!(
            "PWL(0 {from} {t1:e} {from} {:e} {to} {t2:e} {to} {:e} {from})",
            t1 + e,
            t2 + e
        )
    };
    format!(
        "Vgdd {GDD} 0 {vdd}\nV{MID} {MID} 0 {}\nV{gn} {gn} 0 {}\nV{gp} {gp} 0 {}\n{}",
        0.5 * vdd,
        ramp(0.0, vdd),
        ramp(vdd, 0.0),
        load(sim, fins),
    )
}

/// The gate capacitance per gate (the mean of the NMOS and the PMOS) of a
/// transfer gate of `fins` fins at `vdd`, source and drain at `vdd / 2`:
/// `C = 2 E / V²` from the energy `E` an ideal ramp of [`CAP_EDGE`]
/// delivers into each gate as it turns the device on, farads.
pub fn gate_cap(sim: &Sim, vdd: f64, fins: u32) -> Result<f64, String> {
    let [gn, gp] = transfer_gates(MAIN);
    let (t1, e) = (0.5e-9, CAP_EDGE);
    let (t2, end) = (t1 + e + 0.5e-9, t1 + 2.0 * e + 1e-9);
    let body = gate_cap_body(sim, vdd, fins);
    let vectors = [
        format!("v({gn})"),
        format!("i(v{gn})"),
        format!("v({gp})"),
        format!("i(v{gp})"),
    ];
    let tab = transient(
        sim.tools,
        "transfer-gate gate capacitance",
        sim.temp,
        vdd,
        &body,
        end,
        1e-12,
        &vectors,
    )?;
    // the NMOS gate rises at t1, the PMOS gate falls at t1 and rises at t2;
    // each source delivers ½ C V² on its rise
    let n = source_flow(&tab, &format!("v{gn}"), &gn, 0.0, t2)?.delivered;
    let p = source_flow(&tab, &format!("v{gp}"), &gp, t2, end)?.delivered;
    Ok((n + p) / (vdd * vdd))
}

/// The transfer gate of `fins` fins as a load: source and drain at
/// [`MID`], gates on the nodes of [`transfer_gates`].
fn load(sim: &Sim, fins: u32) -> String {
    let [gn, gp] = transfer_gates(MAIN);
    sim.pair
        .nmos
        .with_nfin(fins)
        .instance("gdln", MID, &gn, MID, "0")
        + &sim
            .pair
            .pmos
            .with_nfin(fins)
            .instance("gdlp", MID, &gp, MID, GDD)
}

/// The tank's moves for a clock generator whose transfer gate is on for
/// `t_on` from each swap: the gates swing on at each swap start (`up`) and
/// off `t_on` later (`down`), over `cycles` periods of `t`.
pub fn moves(t: &Timing, t_on: f64, cycles: usize) -> (Vec<f64>, Vec<f64>) {
    let (rise, fall) = swaps(t, PHASE, cycles);
    let mut up: Vec<f64> = rise.into_iter().chain(fall).collect();
    up.sort_by(f64::total_cmp);
    let down = up.iter().map(|s| s + t_on).collect();
    (up, down)
}

/// The tank `tank` for the transfer gate of a clock generator on for
/// `t_on` per swap: its supply and cell and their gate sources, and the
/// tank's moves.
fn tank_cell(
    sim: &Sim,
    t: &Timing,
    tank: &GateTank,
    t_on: f64,
    edge: f64,
) -> (String, Vec<Gate>, Vec<f64>) {
    let (up, down) = moves(t, t_on, CYCLES);
    let end = CYCLES as f64 * t.cycle() + t.tick();
    let at = Place {
        prefix: TANK,
        supply: TANK_SUPPLY,
        half: tank.half,
        hold: tank.cell.t_on,
        drive: Drive::Pwl,
    };
    let [gn, gp] = transfer_gates(MAIN);
    let (cell, gates) = clockgen_cell::cell(
        &tank.cell,
        sim.pair,
        &at,
        [&gn, &gp],
        &up,
        &down,
        end,
        edge,
        t.vdd,
    );
    let text = format!("V{TANK_SUPPLY} {TANK_SUPPLY} 0 {}\n{cell}", t.vdd);
    let mut all = up;
    all.extend(down);
    all.sort_by(f64::total_cmp);
    (text, gates, all)
}

/// The vectors the tank's measurement needs.
fn tank_vectors() -> Vec<String> {
    let [gn, gp] = transfer_gates(MAIN);
    vec![
        format!("v({TANK_SUPPLY})"),
        format!("i(v{TANK_SUPPLY})"),
        sense(TANK),
        format!("v({gn})"),
        format!("v({gp})"),
    ]
}

/// The fixed numbers of [`TankRun::numbers`] before the gates'.
const FIXED: usize = 5;

/// A gate-drive tank's measurement over the window (per cycle).
#[derive(Debug, Clone, PartialEq)]
pub struct TankRun {
    /// The tank supply's net, joules per cycle.
    pub supply: f64,
    /// Energy dissipated in the tank inductor's series resistance, joules
    /// per cycle.
    pub r_loss: f64,
    /// Mean time from a move's start to the tank current's first zero
    /// (`NaN` if a move has none), seconds.
    pub i_zero: f64,
    /// Mean 10–90% time of the NMOS gate's swings, seconds.
    pub edge: f64,
    /// Mean time from a turn-off move's start to the later of the two
    /// gates' crossing of `Vdd / 2`, seconds. The device that conducts at
    /// the end of the clock transfer (the NMOS when rail `b` ends low, the
    /// PMOS when it ends high) has its channel in strong inversion, so its
    /// gate has the larger capacitance and swings more slowly; the other
    /// device barely conducts there. That device turns off when its gate
    /// passes its threshold, somewhat after mid-swing, so this timing turns
    /// the transfer gate off slightly after the current's zero (against the
    /// resonant drive, not for it).
    pub mid: f64,
    /// The tank's own gates: fins, PMOS, pulses per cycle.
    pub pulses: Vec<Pulse>,
}

impl TankRun {
    /// As numbers (for the cache).
    pub fn numbers(&self) -> Vec<f64> {
        let mut v = vec![self.supply, self.r_loss, self.i_zero, self.edge, self.mid];
        for &(f, p, n) in &self.pulses {
            v.extend([f as f64, if p { 1.0 } else { 0.0 }, n]);
        }
        v
    }

    /// From [`TankRun::numbers`].
    pub fn from_numbers(v: &[f64]) -> Result<TankRun, String> {
        if v.len() < FIXED || !(v.len() - FIXED).is_multiple_of(3) {
            return Err(format!("tank run: {} numbers", v.len()));
        }
        Ok(TankRun {
            supply: v[0],
            r_loss: v[1],
            i_zero: v[2],
            edge: v[3],
            mid: v[4],
            pulses: v[FIXED..]
                .chunks(3)
                .map(|c| (c[0] as u32, c[1] != 0.0, c[2]))
                .collect(),
        })
    }
}

/// Measure the tank `tank` (moves `starts`, gate sources `gates`) in `tab`
/// over the last [`WINDOW`] periods of `t`.
fn measure_tank(
    tab: &Table,
    t: &Timing,
    tank: &GateTank,
    gates: &[Gate],
    starts: &[f64],
) -> Result<TankRun, String> {
    let t1 = CYCLES as f64 * t.cycle();
    let t0 = t1 - WINDOW as f64 * t.cycle();
    let cycles = WINDOW as f64;
    let time = col(tab, "time")?;
    let supply = source_flow(tab, &format!("v{TANK_SUPPLY}"), TANK_SUPPLY, t0, t1)?.net() / cycles;
    let (_, pulses) = gate_flows(tab, gates, t0, t1, cycles)?;
    let i = col(tab, &sense(TANK))?;
    let r_loss = tank.cell.r(tank.half) * energy::integrate_sq(time, i, t0, t1) / cycles;
    let [gn, gp] = transfer_gates(MAIN);
    let vg = col(tab, &format!("v({gn})"))?;
    let vp = col(tab, &format!("v({gp})"))?;
    let inside: Vec<f64> = starts
        .iter()
        .copied()
        .filter(|&s| s >= t0 && s < t1)
        .collect();
    let gap = 0.5 * t.ramp;
    let zeros: Vec<f64> = inside
        .iter()
        .filter_map(|&s| first_zero(time, i, s + 0.25 * tank.half, s + gap).map(|z| z - s))
        .collect();
    let edges: Vec<f64> = inside
        .iter()
        .filter_map(|&s| clockgen_wave::ramp_time(time, vg, s, gap, t.vdd))
        .collect();
    // turn-off moves: the NMOS gate starts high
    let offs: Vec<f64> = inside
        .iter()
        .copied()
        .filter(|&s| energy::interp(time, vg, s) > 0.5 * t.vdd)
        .collect();
    let half = |v: &[f64]| -> Vec<f64> { v.iter().map(|x| x - 0.5 * t.vdd).collect() };
    let (hn, hp) = (half(vg), half(vp));
    let mids: Vec<f64> = offs
        .iter()
        .filter_map(|&s| {
            let n = first_zero(time, &hn, s, s + gap)?;
            let p = first_zero(time, &hp, s, s + gap)?;
            Some(n.max(p) - s)
        })
        .collect();
    let mean = |v: &[f64], n: usize| {
        if v.len() == n && n > 0 {
            v.iter().sum::<f64>() / n as f64
        } else {
            f64::NAN
        }
    };
    Ok(TankRun {
        supply,
        r_loss,
        i_zero: mean(&zeros, inside.len()),
        edge: mean(&edges, inside.len()),
        mid: mean(&mids, offs.len()),
        pulses,
    })
}

fn isolated_deck(
    sim: &Sim,
    t: &Timing,
    tank: &GateTank,
    fins: u32,
    edge: f64,
) -> (String, Vec<Gate>, Vec<f64>) {
    let (cell, gates, starts) = tank_cell(sim, t, tank, t.ramp, edge);
    let [gn, gp] = transfer_gates(MAIN);
    let body = format!(
        ".options reltol={GEN_RELTOL:e}\nVgdd {GDD} 0 {v}\nV{MID} {MID} 0 {}\n{}{cell}.nodeset v({gn})=0 v({gp})={v}\n",
        0.5 * t.vdd,
        load(sim, fins),
        v = t.vdd
    );
    (body, gates, starts)
}

/// The deck body of [`isolated`] for `tank` on a `fins`-fin transfer gate.
pub fn isolated_body(sim: &Sim, t: &Timing, tank: &GateTank, fins: u32, edge: f64) -> String {
    isolated_deck(sim, t, tank, fins, edge).0
}

/// Run the tank `tank` alone on a transfer gate of `fins` fins (source and
/// drain at `Vdd / 2`) for a clock transfer time of one ramp.
pub fn isolated(
    sim: &Sim,
    t: &Timing,
    tank: &GateTank,
    fins: u32,
    edge: f64,
) -> Result<TankRun, String> {
    let (body, gates, starts) = isolated_deck(sim, t, tank, fins, edge);
    let mut vectors = tank_vectors();
    for g in &gates {
        vectors.extend([
            format!("v({})", g.node),
            format!("i({})", g.source.to_ascii_lowercase()),
        ]);
    }
    let tstop = CYCLES as f64 * t.cycle();
    let tab = ngspice::with_wall_limit(clockgen_run::wall(t), || {
        transient(
            sim.tools,
            "gate-drive tank",
            sim.temp,
            t.vdd,
            &body,
            tstop,
            GEN_TMAX,
            &vectors,
        )
    })?;
    measure_tank(&tab, t, tank, &gates, &starts)
}

/// Calibrate the tank's on time alone (see the module notes): the tank and
/// its run.
pub fn calibrate_isolated(
    sim: &Sim,
    t: &Timing,
    tank: GateTank,
    fins: u32,
    edge: f64,
) -> Result<(GateTank, TankRun), String> {
    let with = |t_on| GateTank {
        cell: Inductor { t_on, ..tank.cell },
        half: tank.half,
    };
    let probe = with(0.5 * t.ramp - 2.0 * edge);
    let p = isolated(sim, t, &probe, fins, edge)?;
    let cal = with(if p.i_zero < probe.cell.t_on {
        p.i_zero - 0.5 * edge
    } else {
        tank.half
    });
    Ok((cal, isolated(sim, t, &cal, fins, edge)?))
}

/// A clock generator whose transfer gate the tank drives, on a linear load.
#[derive(Debug, Clone, PartialEq)]
pub struct Resonant {
    /// The clock generator's measurement; its pulses are its clamps' first
    /// and then the tank's own gates.
    pub run: GenRun,
    /// The tank's measurement.
    pub tank: TankRun,
    /// The largest excursion of the transfer gate's two gates beyond the
    /// rails (above `Vdd` or below 0) over the window, volts.
    pub overshoot: f64,
}

/// The clamps of the clock generator in [`in_situ`]: four gates.
pub const MAIN_CLAMPS: usize = 4;

fn in_situ_net(
    sim: &Sim,
    t: &Timing,
    g: &Inductor,
    tank: &GateTank,
    edge: f64,
) -> (Net, Vec<Gate>, Vec<f64>, f64) {
    let rails = [crate::clocks::hat(PHASE), crate::clocks::cup(PHASE)];
    let [a, b] = [rails[0].as_str(), rails[1].as_str()];
    let (rise, fall) = swaps(t, PHASE, CYCLES);
    let end = CYCLES as f64 * t.cycle() + t.tick();
    let hold = g.t_on + tank.cell.t_on + edge;
    let at = Place {
        prefix: MAIN,
        supply: GDD,
        half: t.ramp,
        hold,
        drive: Drive::External,
    };
    let (main, mut gates) =
        clockgen_cell::cell(g, sim.pair, &at, [a, b], &rise, &fall, end, edge, t.vdd);
    let (tc, tank_gates, starts) = tank_cell(sim, t, tank, g.t_on, edge);
    gates.extend(tank_gates.iter().cloned());
    let net = Net {
        text: format!("Vgdd {GDD} 0 {}\n{main}{tc}", t.vdd),
        gates,
        tanks: Vec::new(),
        phase: PHASE,
        inductor: true,
        extra: tank_vectors(),
    };
    (net, tank_gates, starts, hold)
}

/// The deck body of [`in_situ`] for generator `g` driven by `tank` on `c_load`.
pub fn in_situ_body(
    sim: &Sim,
    t: &Timing,
    g: &Inductor,
    tank: &GateTank,
    c_load: f64,
    edge: f64,
) -> String {
    let (net, _, _, _) = in_situ_net(sim, t, g, tank, edge);
    format!("load {c_load:e} vdd {}\n{}", t.vdd, net.text)
}

/// Run the clock generator `g` (its `t_on` the tank's turn-off move) with
/// its transfer gate driven by `tank`, on a linear load of `c_load` per
/// rail; its clamps take the rails back once the tank has swung the gates
/// (its on time and one edge after the turn-off move).
pub fn in_situ(
    sim: &Sim,
    t: &Timing,
    g: &Inductor,
    tank: &GateTank,
    c_load: f64,
    edge: f64,
) -> Result<Resonant, String> {
    let (net, tank_gates, starts, hold) = in_situ_net(sim, t, g, tank, edge);
    let marked = Inductor { t_on: hold, ..*g };
    let (run, tab) = clockgen_run::on_load(sim, t, &net, c_load, Some(&marked))?;
    let tank = measure_tank(&tab, t, tank, &tank_gates, &starts)?;
    let time = col(&tab, "time")?;
    let t0 = (CYCLES - WINDOW) as f64 * t.cycle();
    let mut overshoot: f64 = 0.0;
    for node in transfer_gates(MAIN) {
        let v = col(&tab, &format!("v({node})"))?;
        for (x, y) in time.iter().zip(v) {
            if *x >= t0 {
                overshoot = overshoot.max(y - t.vdd).max(-y);
            }
        }
    }
    Ok(Resonant {
        run,
        tank,
        overshoot,
    })
}

/// Calibrate the clock generator's on time with the tank, and the tank's
/// on time in the generator (see the module notes; the gates load the tank
/// more in the generator than alone, where the transfer gate barely
/// conducts): the generator, the tank and their run.
pub fn calibrate_in_situ(
    sim: &Sim,
    t: &Timing,
    g: Inductor,
    tank: &GateTank,
    c_load: f64,
    edge: f64,
) -> Result<(Inductor, GateTank, Resonant), String> {
    let probe = Inductor {
        t_on: t.tick() - tank.cell.t_on - 3.0 * edge,
        ..g
    };
    let p = in_situ(sim, t, &probe, tank, c_load, edge)?;
    let tank_on = if p.tank.i_zero.is_finite() {
        p.tank.i_zero - 0.5 * edge
    } else {
        tank.cell.t_on
    };
    let t_on = if p.run.i_zero < probe.t_on && p.tank.mid.is_finite() {
        p.run.i_zero - p.tank.mid
    } else {
        t.ramp
    };
    let (cal, tank) = (
        Inductor { t_on, ..g },
        GateTank {
            cell: Inductor {
                t_on: tank_on,
                ..tank.cell
            },
            half: tank.half,
        },
    );
    let r = in_situ(sim, t, &cal, &tank, c_load, edge)?;
    Ok((cal, tank, r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tank_moves_follow_the_swaps() {
        let t = Timing::new(0.7, 1e-9);
        let (up, down) = moves(&t, 0.9e-9, 2);
        // the pair on phase 1 swaps at ticks 1 and 5 of each cycle
        assert_eq!(up.len(), 4);
        assert!((up[0] - 1.25e-9).abs() < 1e-18 && (up[1] - 6.25e-9).abs() < 1e-18);
        assert!((down[2] - (11.25e-9 + 0.9e-9)).abs() < 1e-18);
    }

    #[test]
    fn tank_numbers_round_trip() {
        let r = TankRun {
            supply: 1e-13,
            r_loss: 2e-14,
            i_zero: 1.05e-10,
            edge: f64::NAN,
            mid: 1.1e-10,
            pulses: vec![(300, true, 4.0)],
        };
        let back = TankRun::from_numbers(&r.numbers()).expect("parse");
        assert_eq!(back.pulses, r.pulses);
        assert!(back.edge.is_nan() && back.supply == r.supply);
        assert!(TankRun::from_numbers(&[1.0; 6]).is_err());
    }
}
