//! Transient test bench and energy harness for the S2LAL cells (issue #88).
//!
//! **Bench.** One cell ([`Cell`]) with every output rail loaded by the
//! [`crate::s2lal_load`] model ([`Setup::fanout`]), the 8 clock sources of
//! [`crate::clocks`], one adiabatic driver per input rail
//! ([`Timing::data_hat`]; the active-low rail is its complement), and the
//! constant supply `Vdd`. The run applies the input pattern
//! ([`s2lal::pattern`]: every combination, optionally each followed by a
//! null cycle) once per cycle, twice: the first pass is the warm-up, the
//! second the measurement window (whole cycles, so every source and node
//! returns to the same state at both ends).
//!
//! **Energy.** For each source the energy it delivered and the energy
//! returned to it over the window ([`energy::integrate`]): each clock phase
//! ([`Outcome::phases`]), the data drivers and the supply. Their net sum is
//! the energy the cell dissipated (the loads are ideal capacitors); per
//! operation it is divided by the number of cycles in the window. With
//! metering on, the power into every transistor terminal and every load is
//! also integrated and must equal the sources' net (the conservation check).
//!
//! **Families** (issue #269): [`Setup::family`] selects S2LAL or 2LAL
//! ([`crate::lal2`]); a 2LAL bench drives only the active-high wires, adds
//! the helper clamp sources `č` ([`lal2::clamp_at`], metered as
//! [`Outcome::clamps`]) and runs no null cycles.
//!
//! **Checks.** Before simulating, [`run_deck`] checks the netlist's fully
//! static rules on the switch graph ([`crate::s2lal_static`]; trapezoidal
//! clocks). ngspice can end a run early or fail without an error, so it
//! fails unless the waveform reaches the stop time and the clock rails and
//! the supply are at their levels ([`s2lal_checks::rails`]). The logic
//! checks are reported, not enforced (short ramps do not settle): the
//! worst deviation at the sample times ([`Outcome::swing_error`],
//! [`SWING_TOL`]) and over the whole run ([`Outcome::track`],
//! [`TRACK_TOL`]).

use std::collections::BTreeMap;

use crate::clocks::{self, Shape, TICKS, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Flow, Table};
use crate::lal2::{self, Family};
use crate::s2lal::{self, Cell, Inputs};
use crate::s2lal_checks;
use crate::s2lal_gates::{Netlist, TERMINALS};
use crate::s2lal_load::{self, Fanout};
use crate::s2lal_tran::{col, source_flow};

/// Largest deviation of an output rail from its logic level, as a fraction
/// of `Vdd`, for a functional pass.
pub const SWING_TOL: f64 = 0.03;

/// Largest deviation of an output rail from its expected waveform over the
/// whole run ([`s2lal_checks::track`]), as a fraction of `Vdd`: above the
/// ramp lag of a settled stage (`τ/T`, under 1% at 1 ns), below any glitch
/// that matters.
pub const TRACK_TOL: f64 = 0.1;

/// Simulator steps per ramp (the transient's largest step is
/// `ramp / STEPS_PER_RAMP`; a tick of the sinusoid counts as the ramp). The
/// trapezoid's corners also get [`clocks::settle_source`].
pub const STEPS_PER_RAMP: f64 = 40.0;

/// Largest step with the sinusoidal clocks, seconds: their PWL samples are
/// small corners, so the step stays at [`clocks::SETTLE_STEP`] scale
/// throughout instead of [`clocks::settle_source`].
pub const SINE_TMAX: f64 = 2e-12;

/// Simulator steps per tick with the harmonic clocks (issue #269). Unlike
/// the trapezoid, whose `v·i` is linear on each ramp and zero on the flats,
/// the smooth harmonic wave makes the step-mean integration of `v·i` err by
/// the step squared; the net (a small difference of the delivered and
/// returned energies) needs about this many steps per tick to stay within
/// 5e-4 of the circulated energy over the swept ramps (checked against the
/// closed form of an RC driven by the bank, [`crate::harmonic::rc_loss`]).
pub const HARMONIC_STEPS_PER_TICK: f64 = 400.0;

/// Devices, temperature and load of a bench.
#[derive(Debug, Clone, PartialEq)]
pub struct Setup {
    /// The T-gate devices (1 fin).
    pub pair: Pair,
    /// Temperature, °C.
    pub temp: f64,
    /// Capacitance of one 1-fin gate, farads ([`s2lal_load::gate_cap`]).
    pub gate_cap: f64,
    /// The output load.
    pub fanout: Fanout,
    /// The logic family.
    pub family: Family,
}

impl Setup {
    /// The same setup with another fan-out.
    pub fn with_fanout(&self, fanout: Fanout) -> Setup {
        Setup {
            fanout,
            ..self.clone()
        }
    }

    /// The load of every output rail of `cell`, farads.
    pub fn loads(&self, cell: Cell) -> BTreeMap<String, f64> {
        s2lal_load::rail_loads(self.family, cell, &self.pair, self.gate_cap, self.fanout)
    }
}

/// The result of one cell run.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Operations (cycles) in the measurement window.
    pub ops: usize,
    /// Each clock source `φ̂_0 … φ̂_7` over the window.
    pub phases: Vec<Flow>,
    /// The input drivers.
    pub data: Flow,
    /// The constant supply.
    pub supply: Flow,
    /// The 2LAL helper clamp sources (zero for S2LAL).
    pub clamps: Flow,
    /// Worst output deviation from its logic level, fraction of `Vdd`.
    pub swing_error: f64,
    /// Where the worst deviation was.
    pub worst: String,
    /// Worst deviation from the expected waveform over the whole run, and
    /// where (trapezoidal clocks only).
    pub track: Option<(f64, String)>,
    /// With metering: the energy into all transistors over the window.
    pub devices: Option<f64>,
    /// Energy gained by the load capacitors over the window: with metering,
    /// their metered power by the same rule as the devices; else
    /// `½ C Δ(v²)`.
    pub loads: f64,
    /// Transistors in the bench.
    pub transistors: usize,
    /// Simulator time points.
    pub points: usize,
}

impl Outcome {
    /// The 8 clock sources together.
    pub fn clocks(&self) -> Flow {
        self.phases.iter().fold(Flow::default(), |a, &b| a + b)
    }

    /// The power-clock sources: the 8 phases and the 2LAL helper clamps
    /// (clock-derived, data-independent waveforms).
    pub fn power_clock(&self) -> Flow {
        self.clocks() + self.clamps
    }

    /// Net energy from all sources over the window, joules.
    pub fn net(&self) -> f64 {
        self.power_clock().net() + self.data.net() + self.supply.net()
    }

    /// Net energy per operation, joules.
    pub fn per_op(&self) -> f64 {
        self.net() / self.ops as f64
    }

    /// Whether the outputs met [`SWING_TOL`] at the sample times.
    pub fn functional(&self) -> bool {
        self.swing_error <= SWING_TOL
    }

    /// Whether the outputs also met [`TRACK_TOL`] over the whole run (true
    /// without a tracking check).
    pub fn tracks(&self) -> bool {
        self.track.as_ref().is_none_or(|t| t.0 <= TRACK_TOL)
    }
}

/// The largest step of all pre-#586 rows in `margin.tsv`, `split.tsv`, and
/// the `vf` cache: `ramp / 40`, `min(tick / 40, 2 ps)` on `FlatTopSine`, and
/// `tick / 400` on the harmonic waves.
pub fn stored_tmax(t: &Timing) -> f64 {
    match t.shape {
        Shape::Trapezoid => t.ramp / 40.0,
        Shape::FlatTopSine => (t.tick() / 40.0).min(2e-12),
        Shape::Harmonic(_) | Shape::Even(..) | Shape::Evens(..) => t.tick() / 400.0,
    }
}

/// A store-key suffix for `tmax` against `stored` (seconds): empty when both
/// are finite, positive, and within `1e-15` relative (key version 1), else
/// `" tmax {:e}"`.
pub fn tmax_suffix(stored: f64, tmax: f64) -> String {
    if stored.is_finite()
        && tmax > 0.0
        && (tmax - stored).abs() <= 1e-15 * stored.abs().max(f64::MIN_POSITIVE)
    {
        String::new()
    } else {
        format!(" tmax {tmax:e}")
    }
}

/// The pre-#586 `Timing::new` flat fraction (`0.25 * ramp`) of version-1 keys.
pub const STORED_FLAT_FRACTION: f64 = 0.25;

/// A store-key suffix for `t.flat` when it differs from
/// [`STORED_FLAT_FRACTION`] of `t.ramp` (empty at [`Timing::new`]'s default,
/// rejecting non-finite `flat` or `ramp`; issues #586, #606).
pub fn flat_suffix(t: &Timing) -> String {
    if t.ramp.is_finite()
        && (t.flat - STORED_FLAT_FRACTION * t.ramp).abs()
            <= 1e-9 * t.ramp.abs().max(f64::MIN_POSITIVE)
    {
        String::new()
    } else {
        format!(" flat {:e}", t.flat)
    }
}

/// The transient's largest step for the clocks `t`, seconds.
pub fn tmax(t: &Timing) -> f64 {
    match t.shape {
        Shape::Trapezoid => t.ramp / STEPS_PER_RAMP,
        Shape::FlatTopSine => (t.tick() / STEPS_PER_RAMP).min(SINE_TMAX),
        Shape::Harmonic(_) | Shape::Even(..) | Shape::Evens(..) => {
            t.tick() / HARMONIC_STEPS_PER_TICK
        }
    }
}

/// A bench deck: its text, netlist, input pattern and rail loads.
#[derive(Debug, Clone)]
pub struct Deck {
    /// The deck body (sources, cell, loads, `.nodeset`).
    pub text: String,
    /// The cell's netlist.
    pub netlist: Netlist,
    /// The input pattern, one entry per cycle of a pass.
    pub pattern: Vec<Inputs>,
    /// The load of every output rail, farads.
    pub loads: BTreeMap<String, f64>,
    /// Whether [`run_deck`] checks the clock rails at the ideal levels at
    /// their peaks and troughs ([`s2lal_checks::rails`]): true for this
    /// timing's ideal sources ([`deck`]); [`deck_with`] leaves it false, and
    /// a caller sets it for clocks that keep those levels (e.g. half-cosine
    /// ramps; issue #105).
    pub ideal_clocks: bool,
    /// The cycles the run lasts: two passes of the pattern (the second one
    /// is measured), plus any cycles after the measured window (issue #514:
    /// a source built from a finite list of pulses is not steady in the
    /// run's last cycle, [`deck_with_run`]).
    pub cycles: usize,
}

/// The bench deck for `cell` (see the module notes); `null` adds a null
/// cycle after each combination (S2LAL only: ignored for 2LAL).
pub fn deck(s: &Setup, cell: Cell, t: &Timing, meter: bool, null: bool) -> Deck {
    let cycles = 2 * s2lal::pattern(cell, null && s.family.has_null()).len();
    let mut d = deck_with(s, cell, t, meter, null, &t.knots(cycles), &|i, x| {
        t.hat_at(i, x)
    });
    d.ideal_clocks = true;
    d
}

/// [`deck`] with the clocks `wave(i, t)` (`φ̂_i` at `t`, volts) written at
/// the PWL times `knots` in place of the ideal ones, and the data drivers
/// built from them ([`Timing::data_with`]); the settle points stay at the
/// corners of `t` (issue #105). [`Deck::ideal_clocks`] is false.
pub fn deck_with(
    s: &Setup,
    cell: Cell,
    t: &Timing,
    meter: bool,
    null: bool,
    knots: &[f64],
    wave: &dyn Fn(usize, f64) -> f64,
) -> Deck {
    let cycles = 2 * s2lal::pattern(cell, null && s.family.has_null()).len();
    deck_with_run(s, (cell, t), (meter, null), (knots, wave), cycles)
}

/// [`deck_with`] over `cycles` cycles (at least the two passes of the
/// pattern): the data drivers and the helper clamps are built for the
/// whole run, so with cycles after the measured window that window ends in
/// a steady cycle (issue #514: [`Timing::data_with`] takes its pulses from
/// a finite list, and the harmonic wave is not 0 outside a pulse).
pub fn deck_with_run(
    s: &Setup,
    (cell, t): (Cell, &Timing),
    (meter, null): (bool, bool),
    (knots, wave): (&[f64], &dyn Fn(usize, f64) -> f64),
    cycles: usize,
) -> Deck {
    let fam = s.family;
    let pat = s2lal::pattern(cell, null && fam.has_null());
    let mut out = clocks::sources(knots, wave);
    if t.shape == Shape::Trapezoid {
        out += &clocks::settle_source(&t.knots(cycles));
    }
    for inp in cell.inputs() {
        for l in 0..2u8 {
            let active: Vec<bool> = (0..cycles)
                .map(|c| s2lal::input_active(&pat[c % pat.len()], inp.value, l))
                .collect();
            let hat = |x: f64| t.data_with(inp.phase, &active, x, wave);
            for (w, is_hat) in fam.wires(inp.name, l) {
                let v = clocks::pwl(knots, |x| if is_hat { hat(x) } else { t.vdd - hat(x) });
                out += &format!("V{w} {w} 0 {v}\n");
            }
        }
    }
    for &a in clamp_stages(fam, cell) {
        let cl = lal2::clamp(a);
        let v = clocks::pwl(knots, |x| lal2::clamp_at(t, a, cycles, x, wave));
        out += &format!("V{cl} {cl} 0 {v}\n");
    }
    let mut n = Netlist::new(&s.pair, meter).of_family(fam);
    cell.build(&mut n);
    out += n.text();
    let loads = s.loads(cell);
    for (x, c) in &loads {
        if meter {
            // metered like the devices: Vml<x> carries the load current
            out += &format!("Vml{x} {x} ml{x} 0\nC{x} ml{x} 0 {c:e}\n");
        } else {
            out += &format!("C{x} {x} 0 {c:e}\n");
        }
    }
    let nodeset: Vec<String> = s2lal_checks::expected_outputs(fam, cell, t, &pat, cycles, 0.0)
        .iter()
        .map(|(x, v)| format!("v({x})={v}"))
        .collect();
    out += &format!(".nodeset {}\n", nodeset.join(" "));
    Deck {
        text: out,
        netlist: n,
        pattern: pat,
        loads,
        ideal_clocks: false,
        cycles,
    }
}

/// The stages whose 2LAL helper clamps a bench of `cell` drives (none for
/// S2LAL).
fn clamp_stages(fam: Family, cell: Cell) -> &'static [usize] {
    if fam.quad() { &[] } else { cell.stages() }
}

/// The driven input wires of `cell` in `fam`.
fn input_wires(fam: Family, cell: Cell) -> Vec<String> {
    let mut out = Vec::new();
    for inp in cell.inputs() {
        for l in 0..2 {
            out.extend(fam.wires(inp.name, l).into_iter().map(|w| w.0));
        }
    }
    out
}

fn vectors(cell: Cell, n: &Netlist) -> Vec<String> {
    let fam = n.family();
    let mut v = vec!["v(vdd)".to_string(), "i(vdd)".to_string()];
    for i in 0..TICKS {
        let ph = clocks::hat(i);
        v.extend([format!("v({ph})"), format!("i(v{ph})")]);
    }
    let clamps = clamp_stages(fam, cell).iter().map(|&a| lal2::clamp(a));
    for x in input_wires(fam, cell).into_iter().chain(clamps) {
        v.extend([format!("v({x})"), format!("i(v{x})")]);
    }
    for o in cell.outputs() {
        for l in 0..2 {
            for (x, _) in fam.wires(o, l) {
                v.push(format!("v({x})"));
                if n.metered() {
                    v.push(format!("i(vml{x})"));
                }
            }
        }
    }
    let mut nodes: Vec<&String> = n.devices().iter().flatten().filter(|x| *x != "0").collect();
    nodes.sort();
    nodes.dedup();
    for x in nodes {
        let name = format!("v({x})");
        if !v.contains(&name) {
            v.push(name);
        }
    }
    if n.metered() {
        for k in 0..n.transistors() {
            v.extend(TERMINALS.iter().map(|x| format!("i(vm{k}{x})")));
        }
    }
    v
}

/// Run `cell` at `t` with the combinations pattern (see the module notes);
/// `meter` adds the per-device energy for the conservation check.
pub fn run(
    tools: &Tools,
    s: &Setup,
    cell: Cell,
    t: &Timing,
    meter: bool,
) -> Result<Outcome, String> {
    run_deck(tools, s, cell, t, &deck(s, cell, t, meter, false))
}

/// Run a deck built by [`deck`] (possibly edited, e.g. to check that the
/// checks reject a broken deck).
pub fn run_deck(
    tools: &Tools,
    s: &Setup,
    cell: Cell,
    t: &Timing,
    d: &Deck,
) -> Result<Outcome, String> {
    run_deck_with(tools, s, cell, t, d, &[]).map(|r| r.0)
}

/// [`run_deck`] that also writes the vectors `extra` (e.g. of a clock
/// generator added to the deck, issue #105) and returns the waveforms.
pub fn run_deck_with(
    tools: &Tools,
    s: &Setup,
    cell: Cell,
    t: &Timing,
    d: &Deck,
    extra: &[String],
) -> Result<(Outcome, Table), String> {
    run_deck_at(tools, s, cell, t, d, extra, tmax(t))
}

/// [`run_deck_with`] with the largest step `step`, seconds (issue #514: the
/// step convergence of the harmonic decks).
pub fn run_deck_at(
    tools: &Tools,
    s: &Setup,
    cell: Cell,
    t: &Timing,
    d: &Deck,
    extra: &[String],
    step: f64,
) -> Result<(Outcome, Table), String> {
    let threads = crate::s2lal_tran::NGSPICE_THREADS;
    run_deck_on(tools, (s, cell, t), d, extra, (step, threads))
}

/// [`run_deck_at`] at `threads` OpenMP threads (issue #517: on a loaded
/// host a 4-thread cell run took 272 s against 18 s single-threaded, the
/// output file byte for byte the same).
pub fn run_deck_on(
    tools: &Tools,
    (s, cell, t): (&Setup, Cell, &Timing),
    d: &Deck,
    extra: &[String],
    (step, threads): (f64, usize),
) -> Result<(Outcome, Table), String> {
    let n = &d.netlist;
    let fam = n.family();
    if t.shape == Shape::Trapezoid {
        crate::s2lal_static::check(fam, cell, t, n.devices())?;
    }
    let ops = d.pattern.len();
    let tstop = d.cycles as f64 * t.cycle();
    let title = format!("S2LAL {} at {} V, ramp {:e} s", cell.name(), t.vdd, t.ramp);
    let tab = crate::s2lal_tran::transient_on(
        tools,
        (&title, s.temp, t.vdd),
        &d.text,
        (tstop, step, threads),
        &[vectors(cell, n), extra.to_vec()].concat(),
    )?;
    if d.ideal_clocks {
        s2lal_checks::rails(&tab, t, d.cycles)?;
    }
    let w = (ops as f64 * t.cycle(), 2.0 * ops as f64 * t.cycle());
    let o = outcome_over(&tab, (cell, t), d, w)?;
    Ok((o, tab))
}

/// The outcome of deck `d`'s run `tab` over the window `[t0, t1]` (the
/// sources' and loads' energy, the devices' when metered; the logic checks
/// over the whole run). [`run_deck_at`] takes the second pass.
pub fn outcome_over(
    tab: &Table,
    (cell, t): (Cell, &Timing),
    d: &Deck,
    (t0, t1): (f64, f64),
) -> Result<Outcome, String> {
    let n = &d.netlist;
    let (meter, fam, ops, cycles) = (n.metered(), n.family(), d.pattern.len(), d.cycles);
    let phases = (0..TICKS)
        .map(|i| {
            let ph = clocks::hat(i);
            source_flow(tab, &format!("v{ph}"), &ph, t0, t1)
        })
        .collect::<Result<Vec<Flow>, String>>()?;
    let mut data = Flow::default();
    for x in input_wires(fam, cell) {
        data = data + source_flow(tab, &format!("v{x}"), &x, t0, t1)?;
    }
    let mut clamps = Flow::default();
    for &a in clamp_stages(fam, cell) {
        let x = lal2::clamp(a);
        clamps = clamps + source_flow(tab, &format!("v{x}"), &x, t0, t1)?;
    }
    let supply = source_flow(tab, "vdd", "vdd", t0, t1)?;
    let time = col(tab, "time")?;
    let mut loads = 0.0;
    for (x, c) in &d.loads {
        let v = col(tab, &format!("v({x})"))?;
        loads += if meter {
            let i = col(tab, &format!("i(vml{x})"))?;
            energy::integrate(time, v, i, 1.0, t0, t1).net()
        } else {
            let (a, b) = (energy::interp(time, v, t0), energy::interp(time, v, t1));
            0.5 * c * (b * b - a * a)
        };
    }
    let devices = if meter {
        let mut sum = 0.0;
        for (k, nodes) in n.devices().iter().enumerate() {
            for (x, node) in TERMINALS.iter().zip(nodes) {
                if node == "0" {
                    continue;
                }
                let i = col(tab, &format!("i(vm{k}{x})"))?;
                let v = col(tab, &format!("v({node})"))?;
                sum += energy::integrate(time, v, i, 1.0, t0, t1).net();
            }
        }
        Some(sum)
    } else {
        None
    };
    let (swing_error, worst) = s2lal_checks::swing(tab, fam, cell, t, &d.pattern, cycles)?;
    let track = s2lal_checks::track(tab, fam, cell, t, &d.pattern, cycles)?;
    let points = time.len();
    Ok(Outcome {
        ops,
        phases,
        data,
        supply,
        clamps,
        swing_error,
        worst,
        track,
        devices,
        loads,
        transistors: n.transistors(),
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::Device;

    #[test]
    fn bench_body() {
        let d = |m: &str| Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let s = Setup {
            pair: Pair {
                nmos: d("nmos_lvt"),
                pmos: d("pmos_lvt"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: Family::S2lal,
        };
        let t = Timing::new(0.7, 1e-10);
        let d = deck(&s, Cell::And, &t, false, false);
        let (b, n) = (&d.text, &d.netlist);
        assert_eq!(n.transistors(), 30);
        for line in [
            "Vph7 ph7 0 PWL(",
            "Va1h a1h 0 PWL(",
            "Vb0c b0c 0 PWL(",
            "Cq1h q1h 0 3",
        ] {
            assert!(b.contains(line), "{line}");
        }
        assert!(b.contains(".nodeset v(q0h)=0 v(q0c)=0.7 v(q1h)=0 v(q1c)=0.7\n"));
        let v = vectors(Cell::And, n);
        assert!(v.contains(&"i(vph3)".to_string()) && v.contains(&"v(q1h_x)".to_string()));
        let m = deck(&s, Cell::Buffer, &t, true, false).netlist;
        let vm = vectors(Cell::Buffer, &m);
        let own = deck(&s.with_fanout(Fanout::Own), Cell::And, &t, false, true);
        assert!(own.text.contains("Cq1h q1h 0 4") && own.pattern.len() == 8);
        assert!(vm.contains(&"i(vm11b)".to_string()));
        assert!((tmax(&t) - 2.5e-12).abs() < 1e-24);
        let sine = t.with_shape(Shape::FlatTopSine);
        assert!((tmax(&sine) - SINE_TMAX).abs() < 1e-24);
        let harm = t.with_shape(Shape::Harmonic(crate::harmonic::Bank::ideal(9)));
        for w in [&t, &sine, &harm] {
            assert_eq!(tmax_suffix(stored_tmax(w), tmax(w)), "");
            assert_ne!(tmax_suffix(stored_tmax(w), 0.5 * tmax(w)), "");
        }
        assert_ne!(tmax_suffix(0.0, 0.0), "");
        assert_ne!(tmax_suffix(f64::INFINITY, 1e-12), "");
        assert_ne!(tmax_suffix(stored_tmax(&t), f64::NAN), "");
        assert_eq!(flat_suffix(&t), "");
        assert_eq!(
            flat_suffix(&Timing {
                flat: 0.5 * t.ramp,
                ..t
            }),
            " flat 5e-11"
        );
    }
}
