//! Running a multi-stage 2LAL deck of [`crate::lal2_chain`] (issue #20):
//! the deck text (shared with the retention ring), the checks, the energy
//! account per unit and per cycle, and the runs through the cache.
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
//! ([`Outcome::loads`]); the per-cycle totals give the RF row's operation
//! energies.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::clocks::{self, TICKS, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Flow, Table};
use crate::lal2_chain::{Chain, Kind, Wiring, load_out, wire};
use crate::lal2_wire::{Quantile, RAIL_LAYER, WIRE_LIKE};
use crate::lal2_wire_report::{NETS, TAU};
use crate::s2lal_bench::{STEPS_PER_RAMP, SWING_TOL, TRACK_TOL};
use crate::s2lal_cache::Cache;
use crate::s2lal_checks::{self, TRACK_SAMPLES};
use crate::s2lal_tran::{col, source_flow, transient};
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::{Log, WORKERS};
use crate::vdd_flavor_wire as vfw;
use crate::wire::Rc;
use crate::{wire_nets, wire_preset};

/// The checks and energy of one unit (a stage, read or link).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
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
    /// The driven signals and the extras.
    pub extra: Flow,
    /// Net energy into the stage loads' taps, joules.
    pub loads: f64,
    /// Worst deviation of a signal at `t = 0`, fraction of `Vdd`.
    pub start: f64,
    /// Simulator time points.
    pub points: usize,
    /// Each unit, in chain order.
    pub units: Vec<(String, Unit)>,
    /// Net energy of every source per cycle, from cycle 1, joules.
    pub per_cycle: Vec<f64>,
}

impl Outcome {
    /// Net energy of every source over the window, joules.
    pub fn net(&self) -> f64 {
        (self.clocks + self.clamps + self.supply + self.extra).net()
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

    /// The numbers stored in the cache.
    pub fn to_numbers(&self) -> Vec<f64> {
        let mut v = vec![self.cycles as f64, self.units.len() as f64];
        for f in [self.clocks, self.clamps, self.supply, self.extra] {
            v.extend([f.delivered, f.returned]);
        }
        v.extend([self.loads, self.start, self.points as f64]);
        for (_, u) in &self.units {
            v.extend([u.track, u.swing, u.rule, u.energy]);
        }
        v.extend(&self.per_cycle);
        v
    }

    /// The outcome of the units `names` from cached numbers.
    pub fn from_numbers(v: &[f64], names: &[String]) -> Option<Outcome> {
        let (cycles, n) = (*v.first()? as usize, *v.get(1)? as usize);
        let head = 13;
        if n != names.len() || v.len() != head + 4 * n + cycles {
            return None;
        }
        let f = |k: usize| Flow {
            delivered: v[k],
            returned: v[k + 1],
        };
        let units = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let u = &v[head + 4 * i..];
                let unit = Unit {
                    track: u[0],
                    swing: u[1],
                    rule: u[2],
                    energy: u[3],
                };
                (name.clone(), unit)
            })
            .collect();
        Some(Outcome {
            cycles,
            clocks: f(2),
            clamps: f(4),
            supply: f(6),
            extra: f(8),
            loads: v[10],
            start: v[11],
            points: v[12] as usize,
            units,
            per_cycle: v[head + 4 * n..].to_vec(),
        })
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

/// The worst distance of `node` from the nearer rail while `φ_ph` ramps
/// (5, 50 and 95% of each ramp, from cycle 1), fraction of `Vdd`.
pub fn rule_at(
    tab: &Table,
    t: &Timing,
    node: &str,
    ph: usize,
    cycles: usize,
) -> Result<f64, String> {
    let time = col(tab, "time")?;
    let v = col(tab, &format!("v({node})"))?;
    let mut out = 0.0f64;
    for c in 1..cycles {
        for tick in [ph, ph + TICKS / 2] {
            for f in [0.05, 0.5, 0.95] {
                let x = c as f64 * t.cycle() + (tick % TICKS) as f64 * t.tick() + f * t.ramp;
                let y = energy::interp(time, v, x);
                out = out.max(y.abs().min((y - t.vdd).abs()) / t.vdd);
            }
        }
    }
    Ok(out)
}

fn vectors(chain: &Chain, t: &Timing, taps: &[(String, String, String)]) -> Vec<String> {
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

/// The plateau and rest centres of a wave of a signal of `level` (a read:
/// of its clock's pulse, 4 ticks long, not 6), seconds after its wave's
/// cycle start.
fn centres(t: &Timing, level: isize, read: bool) -> [f64; 2] {
    let k = level as f64 * t.tick();
    let fall = k + if read { 4.0 } else { 6.0 } * t.tick();
    [
        0.5 * (k + t.ramp + fall),
        0.5 * (fall + t.ramp + k + TICKS as f64 * t.tick()),
    ]
}

/// Run `body` (built by [`deck`], possibly edited) and check it against
/// `chain`.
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
    let tab = transient(
        tools,
        &title,
        temp,
        t.vdd,
        body,
        tstop,
        tmax(t),
        &vectors(chain, t, &built.taps),
    )?;
    s2lal_checks::rails(&tab, t, cycles)?;
    let time = col(&tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let (t0, t1) = (t.cycle(), tstop);
    let flow = |x: &str, a: f64, b: f64| source_flow(&tab, &format!("v{x}"), x, a, b);
    let sources: Vec<String> = chain.sources(t, 1).into_iter().map(|s| s.0).collect();
    let (mut clocks_f, mut clamps, mut extra) = (Flow::default(), Flow::default(), Flow::default());
    for i in 0..TICKS {
        clocks_f = clocks_f + flow(&clocks::hat(i), t0, t1)?;
    }
    for x in &sources {
        if x.starts_with("cl") {
            clamps = clamps + flow(x, t0, t1)?;
        } else {
            extra = extra + flow(x, t0, t1)?;
        }
    }
    let supply = source_flow(&tab, "vdd", "vdd", t0, t1)?;
    let mut per_cycle = Vec::new();
    for c in 1..cycles {
        let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
        let mut e = source_flow(&tab, "vdd", "vdd", a, b)?.net();
        for x in (0..TICKS).map(clocks::hat).chain(sources.iter().cloned()) {
            e += flow(&x, a, b)?.net();
        }
        per_cycle.push(e);
    }
    let tap_energy = |unit: &str| -> Result<f64, String> {
        let mut e = 0.0;
        for (_, rail, m) in built.taps.iter().filter(|x| x.0 == unit) {
            let (v, i) = (
                col(&tab, &format!("v({rail})"))?,
                col(&tab, &format!("i({m})"))?,
            );
            e += energy::integrate(time, v, i, 1.0, t0, t1).net();
        }
        Ok(e)
    };
    let mut loads = 0.0;
    for ld in &chain.loads {
        loads += tap_energy(&load_out(&ld.from))?;
    }
    let inputs = chain.gate_inputs();
    let mut start = 0.0f64;
    let mut units = Vec::new();
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let (k0, k1) = (TRACK_SAMPLES * TICKS, (end / dt).floor() as usize);
    for s in chain.signals.iter().filter(|s| s.kind != Kind::Driven) {
        let mut u = Unit {
            energy: tap_energy(&s.name)?,
            ..Unit::default()
        };
        let read = matches!(s.kind, Kind::Read { .. });
        for l in 0..2u8 {
            let v = col(&tab, &format!("v({})", wire(&s.name, l)))?;
            let want = |x: f64| chain.level_at(t, s, l, x);
            start = start.max((v[0] - want(0.0)).abs() / t.vdd);
            for c in 0..=cycles {
                for at in centres(t, s.level, read) {
                    let x = c as f64 * t.cycle() + at;
                    if x >= t.cycle() && x <= end {
                        let e = (energy::interp(time, v, x) - want(x)).abs() / t.vdd;
                        u.swing = u.swing.max(e);
                    }
                }
            }
            for n in k0..=k1 {
                let x = n as f64 * dt;
                u.track = u
                    .track
                    .max((energy::interp(time, v, x) - want(x)).abs() / t.vdd);
            }
        }
        for (_, node, ph) in inputs.iter().filter(|i| i.0 == s.name) {
            u.rule = u.rule.max(rule_at(&tab, t, node, *ph, cycles)?);
        }
        units.push((s.name.clone(), u));
    }
    Ok(Outcome {
        cycles: cycles - 1,
        clocks: clocks_f,
        clamps,
        supply,
        extra,
        loads,
        start,
        points: time.len(),
        units,
        per_cycle,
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

/// One chain run to do: its cache key, chain, condition, clocks and wires.
pub struct Job<'a> {
    /// The cache key.
    pub key: String,
    /// The chain.
    pub chain: &'a Chain,
    /// Corner and temperature.
    pub cond: Cond,
    /// The clocks.
    pub t: Timing,
    /// The wires.
    pub wiring: Option<Wiring>,
}

/// Run `jobs` of flavor `f` through the cache, [`WORKERS`] at a time; a
/// run that cannot finish is recorded with its reason and left out. The
/// outcomes come back with their job's index.
pub fn run_jobs(
    tools: &Path,
    cache: &mut Cache,
    f: Flavor,
    jobs: &[Job],
    log: Log,
) -> Result<Vec<(usize, Outcome)>, String> {
    let mut out = Vec::new();
    let mut todo = Vec::new();
    for (i, j) in jobs.iter().enumerate() {
        if cache.error(&j.key).is_some() {
            continue;
        }
        let names = unit_names(j.chain);
        match cache.numbers(&j.key, || Err(String::new())) {
            Ok(v) => out.extend(Outcome::from_numbers(&v, &names).map(|o| (i, o))),
            Err(_) if !cache.frozen() => todo.push((i, vf::bench(tools, cache, f, j.cond)?)),
            Err(_) => {}
        }
    }
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| -> Result<(), String> {
        for _ in 0..WORKERS {
            let (tx, next, todo) = (tx.clone(), &next, &todo);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    let Some((i, b)) = todo.get(n) else { break };
                    let j = &jobs[*i];
                    let r = run(
                        b.tools(),
                        &b.setup.pair,
                        j.cond.temp,
                        &j.t,
                        j.chain,
                        j.wiring.as_ref(),
                    );
                    if tx.send((*i, r)).is_err() {
                        break;
                    }
                }
            }));
        }
        drop(tx);
        for (i, r) in rx {
            let k = &jobs[i].key;
            match r {
                Ok(o) => {
                    log(&format!(
                        "{k}: own {:.3} aJ/cycle, used {:.3}, start {:.4}, {} points",
                        o.own() / o.cycles as f64 * 1e18,
                        o.used(),
                        o.start,
                        o.points
                    ));
                    cache.numbers(k, || Ok(o.to_numbers()))?;
                    out.push((i, o));
                }
                Err(e) => {
                    log(&format!("{k}: ERROR {}", e.lines().next().unwrap_or("")));
                    cache.put_error(k, &e)?;
                }
            }
        }
        Ok(())
    })?;
    out.sort_by_key(|x| x.0);
    Ok(out)
}

/// The #17 wires of a chain with quantile `q`: every output takes the
/// AND's stage wire (as the latch pair and the CSWAP do in #290's pick
/// rule) with the #94 in-cell C at its near end; every rail share runs its
/// unit's width.
pub fn wiring(q: Quantile) -> Result<Wiring, String> {
    let rows = wire_nets::parse(NETS)?;
    let row = wire_preset::tau_row(TAU)?;
    let rc = Rc::asap7();
    let l = vfw::load(WIRE_LIKE, vfw::WireOpt::of(q), &row, &rows, &rc)?;
    Ok(Wiring {
        out: l.out,
        cell_c: l.cell_c,
        layer: rc.layer(RAIL_LAYER)?.clone(),
        q,
    })
}
