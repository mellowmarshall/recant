//! Running a multi-stage 2LAL deck of [`crate::lal2_chain`] (issue #20):
//! the deck text and the rule check (both shared with the retention ring of
//! [`crate::lal2_ring_run`]), the checks, and the energy account per unit
//! and per cycle; the runs through the cache are
//! [`crate::lal2_chain_jobs`].
//!
//! **Checks.** The run fails (an error, not a result) unless the waveform
//! reaches the stop time and the clocks and the supply are at their levels
//! ([`s2lal_checks::rails`]). Every signal that is not an ideal source is
//! compared with its expected waveform: at `t = 0` ([`Outcome::start`]: the
//! operating point took the nodeset), at the centre of each valid plateau
//! and rest ([`Unit::swing`], against [`SWING_TOL`]) and every
//! [`TRACK_SAMPLES`]th of a tick ([`Unit::track`], against [`TRACK_TOL`]),
//! from cycle 1 on (cycle 0 settles the start). The adiabatic rule
//! ([`Unit::rule`]): every gate input's distance from the nearer rail while
//! the clock it gates ramps, against [`SWING_TOL`].
//!
//! **Energy.** Every source's net energy over cycles `1 …` (clocks, helper
//! clamps, supply, the other ideal sources), and each unit's: the power
//! into its rail taps ([`crate::lal2_chain::Built::taps`]), its rail
//! wires included. The stage loads' own energy is metered apart
//! ([`Outcome::loads`]). The taps must account for the rail sources (the
//! clocks, the clamps and the gated clocks) within [`TAP_TOL`] of what
//! those deliver, or the run fails: a device left on a rail directly would
//! escape the per-unit account. Each unit's tracking and energy, and each
//! source group's energy, are kept per cycle ([`Unit::by_cycle`],
//! [`Outcome::by_cycle`]).

use crate::clocks::{self, TICKS, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Flow, Table};
use crate::lal2_chain::{Built, Chain, Kind, Wiring, load_out, wire};
use crate::ngspice;
use crate::s2lal_bench::{STEPS_PER_RAMP, SWING_TOL, TRACK_TOL};
use crate::s2lal_checks::{self, TRACK_SAMPLES};
use crate::s2lal_tran::{col, source_flow, transient};

/// How far the rail taps' net energy may be from the rail sources' net
/// energy, as a fraction of the energy those deliver (the same samples and
/// nodes on both sides: only the solver's current tolerance differs).
pub const TAP_TOL: f64 = 1e-4;

/// The checks and energy of one unit (a stage or link).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Unit {
    /// Worst deviation of its output from the expected waveform, fraction
    /// of `Vdd`.
    pub track: f64,
    /// Worst deviation at the plateau and rest centres, fraction of `Vdd`.
    pub swing: f64,
    /// Worst distance of a gate input from the nearer rail while its clock
    /// ramps, fraction of `Vdd`.
    pub rule: f64,
    /// Net energy into its rail taps, joules.
    pub energy: f64,
    /// Per cycle from cycle 1: `[track, energy]`.
    pub by_cycle: Vec<[f64; 2]>,
}

impl Unit {
    /// The fraction of the tolerances used (over 1: a failure).
    pub fn used(&self) -> f64 {
        (self.swing.max(self.rule) / SWING_TOL).max(self.track / TRACK_TOL)
    }
}

/// One chain run.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// Cycles measured (from cycle 1).
    pub cycles: usize,
    /// The 8 clock sources.
    pub clocks: Flow,
    /// The helper clamp sources.
    pub clamps: Flow,
    /// The constant supply.
    pub supply: Flow,
    /// The other rails a unit draws from: the gated clocks, a stopped
    /// domain's clocks (issue #301; a stopped domain's helpers, `cl…`, are
    /// clamps).
    pub gated: Flow,
    /// The driven signals and the other extras (the write port).
    pub extra: Flow,
    /// Net energy into the stage loads' taps, joules.
    pub loads: f64,
    /// Worst deviation of a signal at `t = 0`, fraction of `Vdd`.
    pub start: f64,
    /// Simulator time points.
    pub points: usize,
    /// Each unit, in chain order.
    pub units: Vec<(String, Unit)>,
    /// Net energy per cycle from cycle 1, joules.
    pub by_cycle: Vec<CycleEnergy>,
}

/// The net energy of each source group, and of the stage loads' taps, in
/// one cycle, joules.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CycleEnergy {
    /// The 8 clocks.
    pub clocks: f64,
    /// The helper clamps.
    pub clamps: f64,
    /// The gated clocks.
    pub gated: f64,
    /// The driven signals and the other extras.
    pub extra: f64,
    /// The supply.
    pub supply: f64,
    /// The stage loads' taps (part of the rail sources).
    pub loads: f64,
}

impl CycleEnergy {
    /// Every source.
    pub fn total(&self) -> f64 {
        self.clocks + self.clamps + self.gated + self.extra + self.supply
    }
}

impl Outcome {
    /// Net energy of every source over the window, joules.
    pub fn net(&self) -> f64 {
        (self.clocks + self.clamps + self.gated + self.supply + self.extra).net()
    }

    /// Net energy of every source per cycle, from cycle 1, joules.
    pub fn per_cycle(&self) -> Vec<f64> {
        self.by_cycle.iter().map(CycleEnergy::total).collect()
    }

    /// The chain's own energy: its units' taps and the supply, joules
    /// (the ideal sources' and the loads' energy left out).
    pub fn own(&self) -> f64 {
        self.units.iter().map(|u| u.1.energy).sum::<f64>() + self.supply.net()
    }

    /// The worst unit's fraction of the tolerances used.
    pub fn used(&self) -> f64 {
        self.units.iter().map(|u| u.1.used()).fold(0.0, f64::max)
    }

    /// Whether the start held and every unit is within the tolerances.
    pub fn functional(&self) -> bool {
        self.start <= SWING_TOL && self.used() <= 1.0
    }

    /// The unit named `n`.
    pub fn unit(&self, n: &str) -> Option<&Unit> {
        self.units.iter().find(|u| u.0 == n).map(|u| &u.1)
    }
}

/// The units of `chain` that are checked: every signal but the ideal ones.
pub fn unit_names(chain: &Chain) -> Vec<String> {
    let s = chain.signals.iter().filter(|s| s.kind != Kind::Driven);
    s.map(|s| s.name.clone()).collect()
}

/// The largest step, seconds: the cell bench's [`STEPS_PER_RAMP`] per ramp.
pub fn tmax(t: &Timing) -> f64 {
    t.ramp / STEPS_PER_RAMP
}

/// A deck body over `cycles` cycles: the 8 clocks (and with `settle` the
/// cell bench's corner-settling source, [`clocks::settle_source`]), the
/// other sources as PWL, the `netlist` and the `.nodeset`.
#[allow(clippy::type_complexity)]
pub fn deck_text(
    t: &Timing,
    cycles: usize,
    settle: bool,
    sources: Vec<(String, Box<dyn Fn(f64) -> f64 + '_>)>,
    netlist: &str,
    nodeset: &[(String, f64)],
) -> String {
    let knots = t.knots(cycles);
    let mut out = clocks::sources(&knots, &|i, x| t.hat_at(i, x));
    if settle {
        out += &clocks::settle_source(&knots);
    }
    for (name, f) in sources {
        out += &format!("V{name} {name} 0 {}\n", clocks::pwl(&knots, f));
    }
    out += netlist;
    for chunk in nodeset.chunks(16) {
        let v: Vec<String> = chunk.iter().map(|(n, x)| format!("v({n})={x}")).collect();
        out += &format!(".nodeset {}\n", v.join(" "));
    }
    out
}

/// The deck body of `chain` with `pair` and `wiring` over its waves.
pub fn deck(chain: &Chain, pair: &Pair, t: &Timing, wiring: Option<&Wiring>) -> String {
    let b = chain.build(pair, wiring);
    let text = format!("{}{}", b.netlist.text(), b.wires);
    let ns = chain.nodeset(t, &b);
    deck_text(
        t,
        chain.waves(),
        false,
        chain.sources(t, chain.waves()),
        &text,
        &ns,
    )
}

/// The rail that carries `φ_ph` to the units of `chain` (a stopped
/// domain's own gated copy, [`Chain::domain`]).
pub fn clock_rail(chain: &Chain, ph: usize) -> String {
    format!("{}{}", clocks::hat(ph), chain.domain)
}

/// The worst distance of `node` from the nearer rail while `φ_ph` ramps
/// (5, 50 and 95% of each ramp, from cycle 1), fraction of `Vdd`: only
/// the ramps over which the rail `clock` that carries `φ_ph` to the gate
/// moves by more than [`STOPPED`] (a stopped domain's clock does not ramp;
/// issue #301). The samples are at the phase's own ramp times of `t`
/// (ticks `ph` and `ph + 4`): a ramp at another time, such as a clock
/// switched on inside its pulse, is not sampled.
pub fn rule_at(
    tab: &Table,
    t: &Timing,
    (node, clock): (&str, &str),
    ph: usize,
    cycles: usize,
) -> Result<f64, String> {
    let time = col(tab, "time")?;
    let v = col(tab, &format!("v({node})"))?;
    let k = col(tab, &format!("v({clock})"))?;
    let mut out = 0.0f64;
    for c in 1..cycles {
        for tick in [ph, ph + TICKS / 2] {
            let at = |f: f64| c as f64 * t.cycle() + (tick % TICKS) as f64 * t.tick() + f * t.ramp;
            let moves = energy::interp(time, k, at(0.95)) - energy::interp(time, k, at(0.05));
            if moves.abs() <= STOPPED * t.vdd {
                continue;
            }
            for f in [0.05, 0.5, 0.95] {
                let y = energy::interp(time, v, at(f));
                out = out.max(y.abs().min((y - t.vdd).abs()) / t.vdd);
            }
        }
    }
    Ok(out)
}

/// A clock that moves by at most this fraction of `Vdd` over a ramp is
/// stopped there ([`rule_at`]).
pub const STOPPED: f64 = 0.01;

/// The vectors the checks of [`check`] read.
pub fn vectors(chain: &Chain, t: &Timing, taps: &[(String, String, String)]) -> Vec<String> {
    let mut v = vec!["v(vdd)".to_string(), "i(vdd)".to_string()];
    let mut src: Vec<String> = (0..TICKS).map(clocks::hat).collect();
    src.extend(chain.sources(t, 1).into_iter().map(|s| s.0));
    for x in src {
        v.extend([format!("v({x})"), format!("i(v{x})")]);
    }
    for s in &chain.signals {
        for l in 0..2u8 {
            v.push(format!("v({})", wire(&s.name, l)));
        }
    }
    v.extend(taps.iter().map(|m| format!("i({})", m.2)));
    v.dedup();
    v
}

/// The plateau and rest centres of a wave of a signal of `level`, seconds
/// after its wave's cycle start.
fn centres(t: &Timing, level: isize) -> [f64; 2] {
    let k = level as f64 * t.tick();
    let fall = k + 6.0 * t.tick();
    [
        0.5 * (k + t.ramp + fall),
        0.5 * (fall + t.ramp + k + TICKS as f64 * t.tick()),
    ]
}

/// A chain run's peak memory per simulated cycle, bytes, for a caller
/// that gives no estimate of its own: ngspice keeps every node's vector.
/// The bank's block deck, this deck on the prefix slice, peaked at
/// 253–254 MiB over 17 cycles (15.0 MiB per cycle; MSIGaming, issue #326);
/// 17 MiB is 13% over. It is an upper bound, not a fit: a run's peak per
/// cycle depends on its chain and its time points (#342, MSIGaming,
/// 2026-11-08: the 74-wave prefix slice 4.2 MiB, the 14-wave register file
/// row 12.7 MiB), so the tests that measured their runs give their own
/// estimates ([`crate::ngspice::sized`]).
pub const CHAIN_CYCLE: u64 = 17 << 20;

/// Run `body` (built by [`deck`], possibly edited) and check it against
/// `chain`, admitted by its caller's estimate if it gave one
/// ([`crate::ngspice::sized`]), else by the larger of
/// [`crate::ngspice::RUN`] and [`CHAIN_CYCLE`] per cycle.
pub fn run_deck(
    tools: &Tools,
    pair: &Pair,
    temp: f64,
    t: &Timing,
    (chain, wiring): (&Chain, Option<&Wiring>),
    body: &str,
) -> Result<Outcome, String> {
    let cycles = chain.waves();
    let tstop = cycles as f64 * t.cycle();
    let built = chain.build(pair, wiring);
    let title = format!("2LAL chain at {} V, ramp {:e} s", t.vdd, t.ramp);
    let v = vectors(chain, t, &built.taps);
    let bytes = ngspice::RUN.max(cycles as u64 * CHAIN_CYCLE);
    let tab = ngspice::sized_by_default(bytes, || {
        transient(tools, &title, temp, t.vdd, body, tstop, tmax(t), &v)
    })?;
    s2lal_checks::rails(&tab, t, cycles)?;
    check(&tab, t, chain, &built)
}

/// The checks and the energy account of `chain` (built as `built`) on its
/// waveform `tab` (the rails already checked).
pub fn check(tab: &Table, t: &Timing, chain: &Chain, built: &Built) -> Result<Outcome, String> {
    let cycles = chain.waves();
    let tstop = cycles as f64 * t.cycle();
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let (t0, t1) = (t.cycle(), tstop);
    let flow = |x: &str, a: f64, b: f64| source_flow(tab, &format!("v{x}"), x, a, b);
    let rail = |x: &String| built.taps.iter().any(|tp| tp.1 == *x);
    let others: Vec<String> = chain.sources(t, 1).into_iter().map(|s| s.0).collect();
    let group = |a: f64, b: f64| -> Result<[Flow; 5], String> {
        let mut g = [Flow::default(); 5];
        for i in 0..TICKS {
            g[0] = g[0] + flow(&clocks::hat(i), a, b)?;
        }
        for x in &others {
            let k = if x.starts_with("cl") {
                1
            } else if rail(x) {
                2
            } else {
                3
            };
            g[k] = g[k] + flow(x, a, b)?;
        }
        g[4] = source_flow(tab, "vdd", "vdd", a, b)?;
        Ok(g)
    };
    let [clocks_f, clamps, gated_f, extra, supply] = group(t0, t1)?;
    let tap_energy = |unit: &str, a: f64, b: f64| -> Result<f64, String> {
        let mut e = 0.0;
        for (_, rail, m) in built.taps.iter().filter(|x| x.0 == unit) {
            let (v, i) = (
                col(tab, &format!("v({rail})"))?,
                col(tab, &format!("i({m})"))?,
            );
            e += energy::integrate(time, v, i, 1.0, a, b).net();
        }
        Ok(e)
    };
    let window = |c: usize| (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
    let loads_in = |a: f64, b: f64| -> Result<f64, String> {
        let mut e = 0.0;
        for ld in &chain.loads {
            e += tap_energy(&load_out(&ld.from), a, b)?;
        }
        Ok(e)
    };
    let loads = loads_in(t0, t1)?;
    let mut by_cycle = Vec::new();
    for c in 1..cycles {
        let (a, b) = window(c);
        let g = group(a, b)?;
        by_cycle.push(CycleEnergy {
            clocks: g[0].net(),
            clamps: g[1].net(),
            gated: g[2].net(),
            extra: g[3].net(),
            supply: g[4].net(),
            loads: loads_in(a, b)?,
        });
    }
    let inputs = chain.gate_inputs();
    let mut start = 0.0f64;
    let mut units = Vec::new();
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let (k0, k1) = (TRACK_SAMPLES * TICKS, (end / dt).floor() as usize);
    for s in chain.signals.iter().filter(|s| s.kind != Kind::Driven) {
        let mut u = Unit {
            energy: tap_energy(&s.name, t0, t1)?,
            by_cycle: vec![[0.0; 2]; cycles - 1],
            ..Unit::default()
        };
        for c in 1..cycles {
            let (a, b) = window(c);
            u.by_cycle[c - 1][1] = tap_energy(&s.name, a, b)?;
        }
        for l in 0..2u8 {
            let v = col(tab, &format!("v({})", wire(&s.name, l)))?;
            let active = chain.active(s, l);
            let want = |x: f64| crate::lal2_chain::expected(t, s.level, &active, x);
            start = start.max((v[0] - want(0.0)).abs() / t.vdd);
            for c in 0..=cycles {
                for at in centres(t, s.level) {
                    let x = c as f64 * t.cycle() + at;
                    if x >= t.cycle() && x <= end {
                        let e = (energy::interp(time, v, x) - want(x)).abs() / t.vdd;
                        u.swing = u.swing.max(e);
                    }
                }
            }
            for n in k0..=k1 {
                let x = n as f64 * dt;
                let e = (energy::interp(time, v, x) - want(x)).abs() / t.vdd;
                u.track = u.track.max(e);
                let c = ((x / t.cycle()) as usize).clamp(1, cycles - 1);
                u.by_cycle[c - 1][0] = u.by_cycle[c - 1][0].max(e);
            }
        }
        for (_, node, ph) in inputs.iter().filter(|i| i.0 == s.name) {
            let clock = clock_rail(chain, *ph);
            u.rule = u.rule.max(rule_at(tab, t, (node, &clock), *ph, cycles)?);
        }
        units.push((s.name.clone(), u));
    }
    let taps = units.iter().map(|u| u.1.energy).sum::<f64>() + loads;
    let rails = clocks_f + clamps + gated_f;
    if (taps - rails.net()).abs() > TAP_TOL * rails.delivered {
        return Err(format!(
            "the rail taps take {taps:e} J, the rail sources give {:e} J: a device is not on a tap",
            rails.net()
        ));
    }
    Ok(Outcome {
        cycles: cycles - 1,
        clocks: clocks_f,
        clamps,
        gated: gated_f,
        supply,
        extra,
        loads,
        start,
        points: time.len(),
        units,
        by_cycle,
    })
}

/// Build the deck of `chain` and run it.
pub fn run(
    tools: &Tools,
    pair: &Pair,
    temp: f64,
    t: &Timing,
    chain: &Chain,
    wiring: Option<&Wiring>,
) -> Result<Outcome, String> {
    run_deck(
        tools,
        pair,
        temp,
        t,
        (chain, wiring),
        &deck(chain, pair, t, wiring),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_samples_only_ramps_of_the_gates_own_rail() {
        let t = Timing::new(0.6, 1e-9);
        let n = 3;
        let time: Vec<f64> = (0..=n * 800)
            .map(|k| k as f64 * t.cycle() / 800.0)
            .collect();
        let mut tab = Table::new();
        let col = |f: &dyn Fn(f64) -> f64| time.iter().map(|&x| f(x)).collect::<Vec<f64>>();
        tab.insert("v(in)".into(), col(&|_| 0.3));
        tab.insert("v(ph1)".into(), col(&|x| t.hat_at(1, x)));
        tab.insert("v(ph1d)".into(), col(&|_| 0.0));
        tab.insert("time".into(), time.clone());
        // an input at mid-rail while its clock ramps breaks the rule ...
        let moving = rule_at(&tab, &t, ("in", "ph1"), 1, n).unwrap();
        assert!((moving - 0.5).abs() < 1e-9, "{moving}");
        // ... while a stopped clock does not ramp
        assert_eq!(rule_at(&tab, &t, ("in", "ph1d"), 1, n).unwrap(), 0.0);
        // the rule reads the domain's own rail
        let mut c = Chain::default();
        assert_eq!(clock_rail(&c, 9), "ph1");
        c.domain = "d".into();
        assert_eq!(clock_rail(&c, 1), "ph1d");
    }
}
