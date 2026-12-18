//! Running the 2LAL retention ring of [`crate::lal2_ring`] (issue #274):
//! the deck, the checks and the energy account of one run, and the runs at
//! every corner and temperature through the cache.
//!
//! **Checks.** The run fails (an error, not a result) unless the waveform
//! reaches the stop time and the clocks and the supply are at their levels
//! ([`s2lal_checks::rails`]). The ring's state at `t = 0` is compared with
//! the old value it should hold ([`RingOutcome::start`]). The bit is
//! checked every cycle from the first cycle after the write, with no
//! warm-up left out, on every wire of every stage of both rings: at the
//! centre of each pulse's valid plateau and of its rest tick
//! ([`RingOutcome::swing`], against [`SWING_TOL`]), and against the
//! expected waveform every [`TRACK_SAMPLES`]th of a tick
//! ([`RingOutcome::track`], against [`TRACK_TOL`]).
//!
//! **Energy.** Every source's net energy over the cycles after the write:
//! the 8 clocks, the helper clamps, the supply and the write port (its
//! controls and drivers, idle after the write). Their sum is what the two
//! rings dissipate ([`RingOutcome::per_bit_cycle`]).

use std::sync::mpsc;

use crate::asap7::Flavor;
use crate::bank_card_key::model_text;
use crate::clocks::{self, TICKS, Timing};
use crate::deck::Tools;
use crate::devices::Pair;
use crate::energy::{self, Flow, Table};
use crate::lal2_chain_jobs;
use crate::lal2_chain_run;
use crate::lal2_ring::{self as ring, HOLD_CYCLES, VALUES};
use crate::s2lal_bench::{self, STEPS_PER_RAMP, SWING_TOL, TRACK_TOL};
use crate::s2lal_cache::Cache;
use crate::s2lal_checks::{self, TRACK_SAMPLES};
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::{col, source_flow, transient};
use crate::vdd_flavor::{self as vf, Cond};
use crate::vdd_flavor_runs::{Log, WORKERS};

/// One ring run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingOutcome {
    /// Cycles measured (after the write cycle).
    pub cycles: usize,
    /// The 8 clock sources.
    pub clocks: Flow,
    /// The helper clamp sources `č`.
    pub clamps: Flow,
    /// The constant supply (device bodies).
    pub supply: Flow,
    /// The write port: controls and drivers.
    pub write: Flow,
    /// Worst deviation of a wire at the sample times, per ring (written
    /// [`VALUES`]), fraction of `Vdd`.
    pub swing: [f64; 2],
    /// Worst deviation of a wire from its expected waveform, per ring,
    /// fraction of `Vdd`.
    pub track: [f64; 2],
    /// Worst distance of a buffer input wire from the nearer rail while
    /// the clock it gates ramps, per ring, fraction of `Vdd` (the
    /// adiabatic rule: a stage's input stands still while its clock moves).
    pub rule: [f64; 2],
    /// Worst deviation of a wire at `t = 0` from the old value, fraction
    /// of `Vdd`.
    pub start: f64,
    /// Simulator time points.
    pub points: usize,
}

impl RingOutcome {
    /// Net energy of every source, joules.
    pub fn net(&self) -> f64 {
        (self.clocks + self.clamps + self.supply + self.write).net()
    }

    /// Energy per held bit per cycle, joules.
    pub fn per_bit_cycle(&self) -> f64 {
        self.net() / (VALUES.len() * self.cycles) as f64
    }

    /// The fraction of the tolerances ring `k` used (1 or more: the bit
    /// was lost).
    pub fn used(&self, k: usize) -> f64 {
        (self.swing[k].max(self.rule[k]) / SWING_TOL).max(self.track[k] / TRACK_TOL)
    }

    /// Whether the operating point held the old value (so the write
    /// replaced it) and both rings held their bits within the tolerances.
    pub fn holds(&self) -> bool {
        self.start <= SWING_TOL && (0..VALUES.len()).all(|k| self.used(k) <= 1.0)
    }

    fn to_numbers(self) -> Vec<f64> {
        let mut v = vec![self.cycles as f64];
        for f in [self.clocks, self.clamps, self.supply, self.write] {
            v.extend([f.delivered, f.returned]);
        }
        v.extend(self.swing);
        v.extend(self.track);
        v.extend(self.rule);
        v.extend([self.start, self.points as f64]);
        v
    }

    fn from_numbers(v: &[f64]) -> Option<RingOutcome> {
        if v.len() != 17 {
            return None;
        }
        let f = |k: usize| Flow {
            delivered: v[k],
            returned: v[k + 1],
        };
        Some(RingOutcome {
            cycles: v[0] as usize,
            clocks: f(1),
            clamps: f(3),
            supply: f(5),
            write: f(7),
            swing: [v[9], v[10]],
            track: [v[11], v[12]],
            rule: [v[13], v[14]],
            start: v[15],
            points: v[16] as usize,
        })
    }
}

/// The largest step of a ring run, seconds: the cell bench's
/// [`STEPS_PER_RAMP`] per ramp, the flats with the same step.
pub fn tmax(t: &Timing) -> f64 {
    t.ramp / STEPS_PER_RAMP
}

/// The ring deck body over `cycles` cycles: sources, the rings of
/// `stages` stages and the `.nodeset`; with `settle`, the cell bench's
/// corner-settling source too ([`clocks::settle_source`]).
pub fn deck(pair: &Pair, t: &Timing, stages: usize, cycles: usize, settle: bool) -> String {
    let ns = ring::nodeset(t, stages, cycles);
    let src = ring::sources(t, stages, cycles);
    lal2_chain_run::deck_text(
        t,
        cycles,
        settle,
        src,
        ring::netlist(pair, stages).text(),
        &ns,
    )
}

fn vectors(t: &Timing, stages: usize) -> Vec<String> {
    let mut v = vec!["v(vdd)".to_string(), "i(vdd)".to_string()];
    let mut src: Vec<String> = (0..TICKS).map(clocks::hat).collect();
    src.extend(ring::sources(t, stages, 1).into_iter().map(|s| s.0));
    for x in src {
        v.extend([format!("v({x})"), format!("i(v{x})")]);
    }
    let wires = ring::signal_wires(stages).into_iter().map(|w| w.3);
    for x in wires.chain(ring::inputs(stages).into_iter().map(|w| w.1)) {
        let name = format!("v({x})");
        if !v.contains(&name) {
            v.push(name);
        }
    }
    v
}

/// The worst [`RingOutcome::rule`] of a finished run, per ring.
fn rule(tab: &Table, t: &Timing, stages: usize, cycles: usize) -> Result<[f64; 2], String> {
    let mut out = [0.0f64; 2];
    for (k, node, ph) in ring::inputs(stages) {
        out[k] = out[k].max(lal2_chain_run::rule_at(
            tab,
            t,
            (&node, &clocks::hat(ph)),
            ph,
            cycles,
        )?);
    }
    Ok(out)
}

/// The bit checks of a finished run (see the module notes): `(swing,
/// track, start)`.
fn checks(
    tab: &Table,
    t: &Timing,
    stages: usize,
    cycles: usize,
) -> Result<([f64; 2], [f64; 2], f64), String> {
    let time = col(tab, "time")?;
    let end = *time.last().unwrap_or(&0.0);
    let (mut swing, mut track, mut start) = ([0.0f64; 2], [0.0f64; 2], 0.0f64);
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let (k0, k1) = (TRACK_SAMPLES * TICKS, (end / dt).floor() as usize);
    for (k, j, l, node) in ring::signal_wires(stages) {
        let v = col(tab, &format!("v({node})"))?;
        let want = |x: f64| ring::expected(t, j, VALUES[k], l, cycles, x);
        start = start.max((v[0] - want(0.0)).abs() / t.vdd);
        let on = (l == 1) == VALUES[k];
        let rise_end = j as f64 * t.tick() + t.ramp;
        let valid = 0.5 * (rise_end + (j + 6) as f64 * t.tick());
        let rest = 0.5 * ((j + 6) as f64 * t.tick() + t.ramp + (j + 8) as f64 * t.tick());
        // every pulse sampled from the first cycle after the write on,
        // including the write cycle's pulses whose samples fall there
        for c in 0..cycles {
            for (s, high) in [(valid, on), (rest, false)] {
                let x = c as f64 * t.cycle() + s;
                if x >= t.cycle() && x <= end {
                    let level = if high { t.vdd } else { 0.0 };
                    let e = (energy::interp(time, v, x) - level).abs() / t.vdd;
                    swing[k] = swing[k].max(e);
                }
            }
        }
        for n in k0..=k1 {
            let x = n as f64 * dt;
            let e = (energy::interp(time, v, x) - want(x)).abs() / t.vdd;
            track[k] = track[k].max(e);
        }
    }
    Ok((swing, track, start))
}

/// Run the rings of `stages` stages at `t` for the write cycle and `hold`
/// cycles (see the module notes).
pub fn run(
    tools: &Tools,
    pair: &Pair,
    temp: f64,
    t: &Timing,
    stages: usize,
    hold: usize,
    settle: bool,
) -> Result<RingOutcome, String> {
    let body = deck(pair, t, stages, 1 + hold, settle);
    run_deck(tools, temp, t, stages, hold, &body)
}

/// [`run`] with the deck body `body` built by [`deck`] (possibly edited,
/// e.g. to check that the checks catch a broken ring).
pub fn run_deck(
    tools: &Tools,
    temp: f64,
    t: &Timing,
    stages: usize,
    hold: usize,
    body: &str,
) -> Result<RingOutcome, String> {
    let cycles = 1 + hold;
    let tstop = cycles as f64 * t.cycle();
    let title = format!("2LAL ring of {stages} at {} V, ramp {:e} s", t.vdd, t.ramp);
    let tab = transient(
        tools,
        &title,
        temp,
        t.vdd,
        body,
        tstop,
        tmax(t),
        &vectors(t, stages),
    )?;
    s2lal_checks::rails(&tab, t, cycles)?;
    let (t0, t1) = (t.cycle(), tstop);
    let flow = |x: &str| source_flow(&tab, &format!("v{x}"), x, t0, t1);
    let mut clocks = Flow::default();
    for i in 0..TICKS {
        clocks = clocks + flow(&clocks::hat(i))?;
    }
    let (mut clamps, mut write) = (Flow::default(), Flow::default());
    for (x, _) in ring::sources(t, stages, 1) {
        if x.starts_with("cl") {
            clamps = clamps + flow(&x)?;
        } else {
            write = write + flow(&x)?;
        }
    }
    let supply = source_flow(&tab, "vdd", "vdd", t0, t1)?;
    let (swing, track, start) = checks(&tab, t, stages, cycles)?;
    let rule = rule(&tab, t, stages, cycles)?;
    Ok(RingOutcome {
        cycles: hold,
        clocks,
        clamps,
        supply,
        write,
        swing,
        track,
        rule,
        start,
        points: col(&tab, "time")?.len(),
    })
}

/// The base cache key of a ring run (before appending the deck and calibrated
/// model fingerprints via [`job_key`]).
pub fn key(f: Flavor, c: Cond, t: &Timing, stages: usize, hold: usize, settle: bool) -> String {
    let s = if settle { " settle" } else { "" };
    let flat = s2lal_bench::flat_suffix(t);
    format!(
        "ring {} {} {} {} {:e}{flat} {stages} {hold}{s}",
        f.lib(),
        c.corner,
        c.temp,
        t.vdd,
        t.ramp
    )
}

/// One ring run to do: condition, clocks, stages, hold cycles, settle.
pub type Job = (Cond, Timing, usize, usize, bool);

/// The cache key of ring job `j` of flavor `f` on bench `b`, fingerprinting
/// the ring deck body and calibrated model text.
pub fn job_key(b: &Bench, f: Flavor, j: &Job) -> Result<String, String> {
    let (c, t, stages, hold, settle) = *j;
    let base = key(f, c, &t, stages, hold, settle);
    let body = deck(&b.setup.pair, &t, stages, 1 + hold, settle);
    let model = model_text(b.tools())?;
    Ok(lal2_chain_jobs::run_key(&base, &body, &model))
}

/// Run `jobs` of flavor `f` through the cache, [`WORKERS`] at a time; a
/// run that cannot finish is recorded with its reason and left out. Each
/// job's cache key carries the deck and calibrated model fingerprints
/// ([`job_key`]).
pub fn run_jobs(
    tools: &std::path::Path,
    cache: &mut Cache,
    f: Flavor,
    jobs: &[Job],
    log: Log,
) -> Result<Vec<(Job, RingOutcome)>, String> {
    let mut out = Vec::new();
    let mut todo = Vec::new();
    let mut benches: Vec<(Cond, Bench, String)> = Vec::new();
    for &j in jobs {
        let bi = match benches.iter().position(|x| x.0 == j.0) {
            Some(i) => i,
            None => {
                let b = vf::bench(tools, cache, f, j.0)?;
                let m = model_text(b.tools())?;
                benches.push((j.0, b, m));
                benches.len() - 1
            }
        };
        let (_, b, model) = &benches[bi];
        let body = deck(&b.setup.pair, &j.1, j.2, 1 + j.3, j.4);
        let k = lal2_chain_jobs::run_key(&key(f, j.0, &j.1, j.2, j.3, j.4), &body, model);
        if cache.error(&k).is_some() {
            continue;
        }
        match cache.numbers(&k, || Err(String::new())) {
            Ok(v) => out.extend(RingOutcome::from_numbers(&v).map(|o| (j, o))),
            Err(_) if !cache.frozen() => todo.push((j, k, bi, body)),
            Err(_) => {}
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| -> Result<(), String> {
        for _ in 0..WORKERS {
            let (tx, next, todo, benches) = (tx.clone(), &next, &todo, &benches);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((j, _, bi, body)) = todo.get(n) else {
                        break;
                    };
                    let (c, t, stages, hold, _) = *j;
                    let r = run_deck(benches[*bi].1.tools(), c.temp, &t, stages, hold, body);
                    if tx.send((n, r)).is_err() {
                        break;
                    }
                }
            }));
        }
        drop(tx);
        for (n, r) in rx {
            let (j, k, _, _) = &todo[n];
            match r {
                Ok(o) => {
                    log(&format!(
                        "{k}: {:.3} aJ/bit/cycle, used {:.3} / {:.3}, start {:.4}, {} points",
                        o.per_bit_cycle() * 1e18,
                        o.used(0),
                        o.used(1),
                        o.start,
                        o.points
                    ));
                    cache.numbers(k, || Ok(o.to_numbers()))?;
                    out.push((*j, o));
                }
                Err(e) => {
                    log(&format!("{k}: ERROR {}", e.lines().next().unwrap_or("")));
                    cache.put_error(k, &e)?;
                }
            }
        }
        Ok(())
    })?;
    Ok(out)
}

/// The pairs of the settling check: the coldest weak corner, typical and
/// the hottest fast corner.
pub const SETTLE_CONDS: [Cond; 3] = [
    Cond {
        corner: "SS",
        temp: -40.0,
    },
    Cond::TYPICAL,
    Cond {
        corner: "FF",
        temp: 125.0,
    },
];

/// The jobs of the retention check at the point (`vdd`, `ramp`): the full
/// ring at every corner and temperature for [`HOLD_CYCLES`], and at each
/// pair of [`SETTLE_CONDS`] a short run with and without the settling
/// source.
pub fn jobs(vdd: f64, ramp: f64, settle_cycles: usize) -> Vec<Job> {
    let t = Timing::new(vdd, ramp);
    let mut v: Vec<Job> = Cond::all()
        .into_iter()
        .map(|c| (c, t, ring::STAGES, HOLD_CYCLES, false))
        .collect();
    for c in SETTLE_CONDS {
        for settle in [false, true] {
            v.push((c, t, ring::STAGES, settle_cycles, settle));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip_and_rule() {
        let o = RingOutcome {
            cycles: 100,
            clocks: Flow {
                delivered: 5e-15,
                returned: 4e-15,
            },
            clamps: Flow {
                delivered: 2e-16,
                returned: 1e-16,
            },
            supply: Flow::default(),
            write: Flow {
                delivered: 1e-20,
                returned: 0.0,
            },
            swing: [0.01, 0.001],
            track: [0.02, 0.11],
            rule: [0.001, 0.0],
            start: 0.001,
            points: 1234,
        };
        assert_eq!(RingOutcome::from_numbers(&o.to_numbers()), Some(o));
        assert!(RingOutcome::from_numbers(&[1.0]).is_none());
        // every source counts, the write port included
        let e = (1e-15 + 1e-16 + 1e-20) / 200.0;
        assert!((o.per_bit_cycle() - e).abs() < 1e-30);
        // ring 1 lost its bit beyond the tracking tolerance
        assert!((o.used(0) - 1.0 / 3.0).abs() < 1e-12 && o.used(1) > 1.0 && !o.holds());
        let t = Timing::new(0.55, 1e-7);
        assert_eq!(
            key(Flavor::Sram, Cond::TYPICAL, &t, 8, 100, false),
            "ring SRAM TT 25 0.55 1e-7 8 100"
        );
        let j = jobs(0.55, 1e-7, 6);
        assert_eq!(j.len(), Cond::all().len() + 2 * SETTLE_CONDS.len());
        assert!(j.iter().all(|x| x.2 == ring::STAGES));
    }

    #[test]
    fn checks_catch_a_lost_bit_at_cycle_1_stage_5() {
        // the expected waveforms of both rings over the write cycle and two
        // more, then ring 0's bit dropped at stage 5 for cycle 1 only
        let t = Timing::new(0.55, 1e-7);
        let cycles = 3;
        let end = cycles as f64 * t.cycle();
        let n = cycles * TICKS * 40;
        let time: Vec<f64> = (0..=n).map(|k| k as f64 * end / n as f64).collect();
        let mut tab = Table::new();
        for (k, j, l, node) in ring::signal_wires(ring::STAGES) {
            let v: Vec<f64> = time
                .iter()
                .map(|&x| {
                    let lost = k == 0 && j == 5 && (l == 1) == VALUES[0];
                    let in_cycle_1 = (t.cycle()..2.0 * t.cycle()).contains(&x);
                    if lost && in_cycle_1 {
                        0.0
                    } else {
                        ring::expected(&t, j, VALUES[k], l, cycles, x)
                    }
                })
                .collect();
            tab.insert(format!("v({node})"), v);
        }
        tab.insert("time".into(), time);
        let (swing, track, start) = checks(&tab, &t, ring::STAGES, cycles).unwrap();
        assert!(swing[0] > 0.9 && track[0] > 0.9, "{swing:?} {track:?}");
        assert!(swing[1] < 1e-9 && track[1] < 1e-9 && start < 1e-9);
        // the operating point must hold the old value
        let o = RingOutcome {
            cycles: 2,
            clocks: Flow::default(),
            clamps: Flow::default(),
            supply: Flow::default(),
            write: Flow::default(),
            swing: [0.0; 2],
            track: [0.0; 2],
            rule: [0.0; 2],
            start: 0.5,
            points: 1,
        };
        assert!(!o.holds() && RingOutcome { start: 0.0, ..o }.holds());
        // an input moving while its clock ramps fails the ring
        let late = RingOutcome {
            start: 0.0,
            rule: [0.0, 0.5],
            ..o
        };
        assert!(!late.holds() && late.used(1) > 1.0);
    }
}
