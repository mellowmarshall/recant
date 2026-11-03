//! ngspice runs of the power-clock generators of [`crate::clockgen`] (issue
//! #105).
//!
//! - [`chain`]: the gate-driver chain of [`crate::clockgen_drive`] alone:
//!   supply energy per gate pulse (on and off), leakage power, output edge.
//! - [`standalone`]: one generator on two linear load capacitors (one per
//!   rail, each metered by a zero-volt source), [`CYCLES`] periods, the
//!   last [`WINDOW`] measured ([`GenRun`]). A stepwise driver's tanks start
//!   at `k V / n`, which is not their periodic state when the steps do not
//!   settle, and relax over tens of periods (a 40-period run of `N = 8`
//!   did not finish in 5 minutes); so the run is repeated with the tanks
//!   started at the Aitken extrapolation ([`aitken`]) of their voltages at
//!   the ends of the last three periods, until their drift in the window is
//!   under [`TANK_TOL`] of the loss or after [`TANK_RUNS`] runs.
//! - [`calibrate`]: the transfer-gate on time of a flying-inductor cell: a
//!   probe run with a long on time finds where the inductor current first
//!   crosses zero after a swap starts (the end of the half period); the
//!   transfer gate's turn-off edge is then centred there (zero-current
//!   switching with ideal timing, as an adaptive delay line would set it).
//! - [`bench`]: the S2LAL bench whose clock pair `φ̂_1`/`φ̌_1` is driven by a
//!   generator. The load is one real cell and `N − 1` replicas of it: a
//!   current-controlled current source on each generator rail that draws
//!   `N − 1` times the cell's current from that rail (N identical cells
//!   switching together, the worst case for the rails' flatness). The
//!   other phases and the data drivers are a recorded generated waveform
//!   ([`Recorded`]).
//!
//! **Energy.** Per cycle of the window: `circulated` is the energy the
//! rails delivered into their loads (the positive steps), `load_net` the
//! loads' net (zero for capacitors, the cells' clock dissipation in
//! [`bench`]), `supply` the generator supply's net, `gate_ideal` the ideal
//! gate sources' net (a gate drive that recovers its charge: the lower
//! bound), `tanks` the gain of the stepwise tanks' stored energy. The
//! generator's loss with gate drive energy `g` is
//! `supply − tanks − load_net + g`, and its efficiency is one minus the loss
//! over `circulated` (the #88 definition: a supply losing `(1 − η)` of the
//! circulated energy adds `(1 − η) D` to a cell's energy).

use std::time::Duration;

use crate::clockgen::{GDD, Generator, Inductor, Net};
use crate::clockgen_cell::{MAIN, sense, x_node};
use crate::clockgen_drive::{self, CHAIN_PULSE};
use crate::clockgen_measure::{GenRun, inductor, measure};
use crate::clockgen_wave::{self, Recorded};
use crate::clocks::{self, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Table};
use crate::ngspice;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Outcome, Setup};
use crate::s2lal_tran::{col, source_flow, transient};

/// Periods of a [`standalone`] run.
pub const CYCLES: usize = 4;

/// The largest tank drift (energy gain per cycle, either sign) as a
/// fraction of the loss for a stepwise run to count as periodic.
pub const TANK_TOL: f64 = 0.01;

/// The most runs of a stepwise [`standalone`] (see the module notes).
pub const TANK_RUNS: usize = 6;

/// The wall-time limit of one generator run ([`ngspice::with_wall_limit`]):
/// the [`standalone`] runs take 1–3 s and the [`bench`] runs under 30 s,
/// but ngspice has stalled for more than 5 minutes on a few stepwise decks
/// (2026-11-03); a run past the limit is retried like one that stops with
/// "timestep too small".
pub const GEN_WALL: Duration = Duration::from_secs(120);

/// The ramp [`GEN_WALL`] was set for, seconds.
pub const WALL_RAMP: f64 = 1e-9;

/// The wall-time limit of one generator run at `t`: [`GEN_WALL`], scaled
/// with the ramp above [`WALL_RAMP`] (the run's simulated time and its
/// steps of at most [`GEN_TMAX`] grow with it; issue #130).
pub fn wall(t: &Timing) -> Duration {
    GEN_WALL.mul_f64((t.ramp / WALL_RAMP).max(1.0))
}

/// Whether a run failed in a way a looser `reltol` may avoid.
fn stalled(err: &str) -> bool {
    err.contains("Timestep too small") || err.contains(ngspice::TIMED_OUT)
}

/// Measured periods at the end of a [`standalone`] run.
pub const WINDOW: usize = 2;

/// Largest simulator step of the generator runs, seconds.
pub const GEN_TMAX: f64 = 5e-12;

/// `reltol` of the [`standalone`] runs (the header's 1e-6 ends the
/// stepwise runs with "timestep too small" at a switch hand-over; with
/// 1e-5, 1e-4 or Gear integration their efficiencies agree within 0.1%,
/// 2026-11-02).
pub const GEN_RELTOL: f64 = 1e-5;

/// `reltol` of a second try of a [`standalone`] run that stops with
/// "timestep too small" at [`GEN_RELTOL`] (seen at some stepwise sizes).
pub const GEN_RELTOL_RETRY: f64 = 1e-4;

/// The phase of the pair (the cells' activation phase).
pub const PHASE: usize = crate::s2lal::ACT;

/// The simulator, the devices (1 fin) and the temperature of the runs.
#[derive(Debug, Clone, Copy)]
pub struct Sim<'a> {
    /// The tools.
    pub tools: &'a Tools,
    /// The devices.
    pub pair: &'a Pair,
    /// Temperature, °C.
    pub temp: f64,
}

/// The gate-driver chain's measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chain {
    /// Supply energy per gate pulse (one on and one off edge), leakage
    /// excluded, joules.
    pub e_pulse: f64,
    /// Leakage power, W.
    pub p_leak: f64,
    /// The slower 10–90% output edge, seconds.
    pub edge: f64,
}

/// The 10–90% time of a linear edge as a fraction of the edge.
pub const TEN_NINETY: f64 = 0.8;

impl Chain {
    /// The linear (0–100%) gate edge with this chain's 10–90% time.
    pub fn pwl_edge(&self) -> f64 {
        self.edge / TEN_NINETY
    }
}

/// Run the chain driving a gate of `fins` fins (`pmos` or NMOS).
pub fn chain(sim: &Sim, vdd: f64, fins: u32, pmos: bool) -> Result<Chain, String> {
    let (t1, t2, end) = CHAIN_PULSE;
    let body = clockgen_drive::chain_body(sim.pair, vdd, fins, pmos);
    let vectors = ["v(cdd)", "i(vdrv)", "v(cg)"].map(String::from);
    let tab = transient(
        sim.tools,
        "gate driver chain",
        sim.temp,
        vdd,
        &body,
        end,
        1e-12,
        &vectors,
    )?;
    let (q0, q1) = (0.3e-9, t1 - 0.05e-9);
    let leak = source_flow(&tab, "vdrv", "cdd", q0, q1)?.net() / (q1 - q0);
    let all = source_flow(&tab, "vdrv", "cdd", q1, end)?.net();
    let (time, v) = (col(&tab, "time")?, col(&tab, "v(cg)")?);
    let span = t2 - t1 - 0.1e-9;
    let edge = match (
        clockgen_wave::ramp_time(time, v, t1, span, vdd),
        clockgen_wave::ramp_time(time, v, t2, end - t2, vdd),
    ) {
        (Some(a), Some(b)) => a.max(b),
        _ => return Err(format!("chain for {fins} fins: output did not switch")),
    };
    Ok(Chain {
        e_pulse: all - leak * (end - q1),
        p_leak: leak,
        edge,
    })
}

/// The vectors a generator run writes for `net` on rails `[a, b]`.
fn vectors(net: &Net, [a, b]: [&str; 2]) -> Vec<String> {
    let mut v = vec![
        format!("v({a})"),
        format!("v({b})"),
        format!("v({GDD})"),
        "i(vgdd)".into(),
    ];
    for g in &net.gates {
        v.extend([
            format!("v({})", g.node),
            format!("i({})", g.source.to_ascii_lowercase()),
        ]);
    }
    v.extend(net.tanks.iter().map(|(n, _)| format!("v({n})")));
    if net.inductor {
        v.extend([sense(MAIN), format!("v({})", x_node(MAIN))]);
    }
    v.extend(net.extra.iter().cloned());
    v
}

/// The state a [`standalone`] run ends in, which starts a [`bench`] run.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The last period of `φ̂_1`.
    pub rec: Recorded,
    /// The tanks' voltages at the end (stepwise), volts.
    pub tanks: Vec<f64>,
}

/// A [`standalone`] run's results.
#[derive(Debug, Clone, PartialEq)]
pub struct Steady {
    /// The measurement.
    pub run: GenRun,
    /// The final state.
    pub start: Start,
}

/// The limit of `x₀, x₁, x₂` taken as a geometric sequence (Aitken's Δ²),
/// or `x₂` if they are not one (ratio outside 0..1 or no change).
pub fn aitken(x0: f64, x1: f64, x2: f64) -> f64 {
    let (d1, d2) = (x1 - x0, x2 - x1);
    let r = d2 / d1;
    if d1 != 0.0 && r > 0.0 && r < 1.0 {
        x2 + d2 * r / (1.0 - r)
    } else {
        x2
    }
}

/// Run `generator` on a linear load of `c_load` per rail (see the module
/// notes).
pub fn standalone(
    sim: &Sim,
    t: &Timing,
    generator: &Generator,
    c_load: f64,
    edge: f64,
) -> Result<Steady, String> {
    let mut ic: Option<Vec<f64>> = None;
    let mut last: Option<Steady> = None;
    for _ in 0..TANK_RUNS {
        let (st, ends) = match standalone_once(sim, t, generator, c_load, edge, ic.as_deref()) {
            Ok(x) => x,
            // a later run that fails keeps the last one (its drift is reported)
            Err(e) => return last.ok_or(e),
        };
        let drift = st.run.tanks.abs() / st.run.loss(st.run.gate_ideal).abs();
        if ends.is_empty() || drift <= TANK_TOL {
            return Ok(st);
        }
        ic = Some(ends.iter().map(|e| aitken(e[0], e[1], e[2])).collect());
        last = Some(st);
    }
    last.ok_or("no run".into())
}

/// One [`standalone`] run with the tanks started at `ic` (or `k V / n`):
/// its results and each tank's voltage at the ends of the last three
/// periods.
fn standalone_once(
    sim: &Sim,
    t: &Timing,
    generator: &Generator,
    c_load: f64,
    edge: f64,
    ic: Option<&[f64]>,
) -> Result<(Steady, Vec<[f64; 3]>), String> {
    let rails = [clocks::hat(PHASE), clocks::cup(PHASE)];
    let [a, b] = [rails[0].as_str(), rails[1].as_str()];
    let n = CYCLES;
    let mut net = generator.net(sim.pair, t, PHASE, [a, b], n, edge);
    if let Some(v) = ic {
        net.set_tank_ic(v)?;
    }
    let (r, tab) = on_load(sim, t, &net, c_load, inductor(generator))?;
    let tstop = n as f64 * t.cycle();
    let time = col(&tab, "time")?;
    let rec = Recorded::from_run(
        t,
        PHASE,
        time,
        col(&tab, &format!("v({a})"))?,
        tstop - t.cycle(),
    );
    let ends = net
        .tanks
        .iter()
        .map(|(node, _)| {
            let v = col(&tab, &format!("v({node})"))?;
            let at = |c: usize| energy::interp(time, v, (n - c) as f64 * t.cycle());
            Ok([at(2), at(1), at(0)])
        })
        .collect::<Result<Vec<[f64; 3]>, String>>()?;
    let tanks = ends.iter().map(|e| e[2]).collect();
    let st = Steady {
        run: r,
        start: Start { rec, tanks },
    };
    Ok((st, ends))
}

/// Run the netlist `net` of a generator on the rails `φ̂_1`/`φ̌_1` (built
/// for [`CYCLES`] periods of `t`) on a linear load of `c_load` per rail
/// (see the module notes; [`GEN_RELTOL`], on a stall [`GEN_RELTOL_RETRY`],
/// each run limited to [`wall`]): the measurement over the last [`WINDOW`]
/// periods (`ind`: the flying inductor, whose `t_on` marks where the
/// clamps take the rails back) and the waveforms.
pub fn on_load(
    sim: &Sim,
    t: &Timing,
    net: &Net,
    c_load: f64,
    ind: Option<&Inductor>,
) -> Result<(GenRun, Table), String> {
    let rails = [clocks::hat(PHASE), clocks::cup(PHASE)];
    let [a, b] = [rails[0].as_str(), rails[1].as_str()];
    let n = CYCLES;
    let body = |reltol: f64| {
        format!(
            ".options reltol={reltol:e}\n{}Vla {a} cla 0\nCla cla 0 {c_load:e}\nVlb {b} clb 0\nClb clb 0 {c_load:e}\n.nodeset v({a})=0 v({b})={}\n",
            net.text, t.vdd
        )
    };
    let tstop = n as f64 * t.cycle();
    let mut v = vectors(net, [a, b]);
    v.extend(["i(vla)", "i(vlb)"].map(String::from));
    let run = |reltol| {
        let title = "power-clock generator";
        ngspice::with_wall_limit(wall(t), || {
            transient(
                sim.tools,
                title,
                sim.temp,
                t.vdd,
                &body(reltol),
                tstop,
                GEN_TMAX,
                &v,
            )
        })
    };
    let tab = match run(GEN_RELTOL) {
        Err(e) if stalled(&e) => run(GEN_RELTOL_RETRY)?,
        r => r?,
    };
    let (t0, t1) = ((n - WINDOW) as f64 * t.cycle(), tstop);
    let mut r = measure(&tab, t, net, [a, b], t0, t1, ind)?;
    let time = col(&tab, "time")?;
    for (node, sense) in [(a, "i(vla)"), (b, "i(vlb)")] {
        let f = energy::integrate(
            time,
            col(&tab, &format!("v({node})"))?,
            col(&tab, sense)?,
            1.0,
            t0,
            t1,
        );
        r.circulated += f.delivered / WINDOW as f64;
        r.load_net += f.net() / WINDOW as f64;
    }
    Ok((r, tab))
}

/// Calibrate the transfer time of `g` on the load `c_load` (see the module
/// notes): the calibrated cell and its run. The probe keeps the transfer
/// gate on until two edges before the end of the tick; a zero after its
/// turn-off starts is the one that turn-off forces, so without an earlier
/// zero (an overdamped or much detuned loop) the on time is the ramp.
pub fn calibrate(
    sim: &Sim,
    t: &Timing,
    g: Inductor,
    c_load: f64,
    edge: f64,
) -> Result<(Inductor, GenRun), String> {
    let probe = Inductor {
        t_on: t.tick() - 2.0 * edge,
        ..g
    };
    let p = standalone(sim, t, &Generator::Inductor(probe), c_load, edge)?.run;
    // NaN (no zero) fails the comparison too
    let t_on = if p.i_zero < probe.t_on {
        p.i_zero - 0.5 * edge
    } else {
        t.ramp
    };
    let cal = Inductor { t_on, ..g };
    let r = standalone(sim, t, &Generator::Inductor(cal), c_load, edge)?.run;
    Ok((cal, r))
}

/// Replace the source line of `node` in `text` by `with`.
fn replace_source(text: &str, node: &str, with: &str) -> Result<String, String> {
    let head = format!("V{node} {node} 0 PWL(");
    let k = text.find(&head).ok_or(format!("no source {head}"))?;
    let e = k + text[k..].find('\n').ok_or("unterminated source")? + 1;
    Ok(format!("{}{with}{}", &text[..k], &text[e..]))
}

/// The cards that put the clock rail `ph` of the bench's cell on the
/// generator rail `g` through the sense source `V<ph>` and add `cells − 1`
/// replicas: `F<ph>` draws `cells − 1` times the cell's current from `g`
/// (the current into the cell flows `g → ph`, against `i(V<ph>)`, hence the
/// negative gain).
pub fn replica(ph: &str, g: &str, cells: f64) -> String {
    format!(
        "V{ph} {ph} {g} 0\nFr{ph} {g} 0 V{ph} {:e}\n",
        -(cells - 1.0)
    )
}

/// The buffer bench of `s` at `t` with its pair driven by `generator` loaded by
/// `cells` cells (one real, the rest replicas), the other clocks and the
/// data drivers from a standalone run's final state `st` (its recorded rail;
/// a stepwise driver's tanks start at its final voltages) (see the module
/// notes): the
/// cell's outcome and
/// the generator's measurement (`circulated`, `load_net` for all `cells`),
/// and the `reltol` it needed: the header's (`None`), or on "timestep too
/// small" or a stall past [`wall`], [`GEN_RELTOL`], then
/// [`GEN_RELTOL_RETRY`].
pub fn bench(
    tools: &Tools,
    s: &Setup,
    t: &Timing,
    generator: &Generator,
    cells: f64,
    st: &Start,
    edge: f64,
) -> Result<(Outcome, GenRun, Option<f64>), String> {
    let rec = &st.rec;
    let cell = Cell::Buffer;
    let cycles = 2 * crate::s2lal::pattern(cell, false).len();
    let knots = clockgen_wave::dense_knots(t, cycles);
    let mut d = s2lal_bench::deck_with(s, cell, t, false, false, &knots, &|i, x| rec.at(t, i, x));
    let rails = ["cga", "cgb"];
    for (ph, g) in [
        (clocks::hat(PHASE), rails[0]),
        (clocks::cup(PHASE), rails[1]),
    ] {
        d.text = replace_source(&d.text, &ph, &replica(&ph, g, cells))?;
    }
    let mut net = generator.net(&s.pair, t, PHASE, rails, cycles, edge);
    if !st.tanks.is_empty() {
        net.set_tank_ic(&st.tanks)?;
    }
    d.text += &net.text;
    d.text += &format!(".nodeset v(cga)=0 v(cgb)={}\n", t.vdd);
    let v = vectors(&net, rails);
    let mut tries = [None, Some(GEN_RELTOL), Some(GEN_RELTOL_RETRY)].into_iter();
    let (o, tab, reltol) = loop {
        let reltol = tries.next().ok_or("no tolerance left")?;
        let mut e = d.clone();
        if let Some(x) = reltol {
            e.text = format!(".options reltol={x:e}\n{}", e.text);
        }
        let r = ngspice::with_wall_limit(wall(t), || {
            s2lal_bench::run_deck_with(tools, s, cell, t, &e, &v)
        });
        match r {
            Err(err) if stalled(&err) && reltol != Some(GEN_RELTOL_RETRY) => continue,
            r => {
                let (o, tab) = r?;
                break (o, tab, reltol);
            }
        }
    };
    let (t0, t1) = (o.ops as f64 * t.cycle(), 2.0 * o.ops as f64 * t.cycle());
    let mut r = measure(&tab, t, &net, rails, t0, t1, inductor(generator))?;
    let (p1, p5) = (o.phases[PHASE], o.phases[PHASE + 4]);
    r.circulated = cells * (p1.delivered + p5.delivered) / o.ops as f64;
    r.load_net = cells * (p1.net() + p5.net()) / o.ops as f64;
    Ok((o, r, reltol))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        let text = "Va a 0 1\nVph1 ph1 0 PWL(0 0 1 1)\nVph2 ph2 0 PWL(0 0)\n";
        assert_eq!(
            replace_source(text, "ph1", "Vph1 ph1 cga 0\n").unwrap(),
            "Va a 0 1\nVph1 ph1 cga 0\nVph2 ph2 0 PWL(0 0)\n"
        );
        assert!(replace_source(text, "ph3", "").is_err());
        assert_eq!(
            replica("ph1", "cga", 101.0),
            "Vph1 ph1 cga 0\nFrph1 cga 0 Vph1 -1e2\n"
        );
    }
}
