//! The logic checks of [`crate::lal2_chain_run::check`] over a window of
//! cycles of any waveform that holds a chain's stage outputs (issue #754,
//! Criterion 3 Gate 2): the coupled 8-phase deck of
//! [`crate::bank_slow_block_seg`], whose clocks are the banks' rails
//! (`bk<ph>`) and whose segments start from a `.ic` restart.
//!
//! Per stage signal (a unit; the stage loads are not units, as in
//! [`crate::lal2_chain_run::check`]): [`UnitLogic::start`] at `t = 0`,
//! [`UnitLogic::swing`] at the plateau and rest centres, and
//! [`UnitLogic::track`] every [`TRACK_SAMPLES`]th of a tick, inside the
//! window's cycles, against the expected waveform on the clocks' timing;
//! [`UnitLogic::rule`]: every gate input's distance from the nearer rail
//! while the clock it gates ramps (only the ramps over which that clock
//! moves by more than [`STOPPED`] of `Vdd`). A stage output is read from
//! the waveform; a driven input is its ideal source, evaluated on the gate
//! drives' timing (the deck's own PWL).
//!
//! Over the cycles `1 ..` of a whole chain run this is
//! [`crate::lal2_chain_run::check`]'s logic, number for number (the unit
//! tests compare them).

use crate::clocks::{TICKS, Timing};
use crate::energy::{self, Table};
use crate::lal2_chain::{Chain, Kind, Signal, wire};
use crate::lal2_chain_run::STOPPED;
use crate::s2lal_bench::{SWING_TOL, TRACK_TOL};
use crate::s2lal_checks::TRACK_SAMPLES;
use crate::s2lal_tran::col;
use std::ops::Range;

/// The logic of one unit (a stage signal), fractions of `Vdd`.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitLogic {
    /// The signal.
    pub name: String,
    /// Worst deviation of either wire at `t = 0`.
    pub start: f64,
    /// Worst deviation at the plateau and rest centres.
    pub swing: f64,
    /// Worst deviation from the expected waveform.
    pub track: f64,
    /// Worst distance of a gate input from the nearer rail while its clock
    /// ramps.
    pub rule: f64,
}

impl UnitLogic {
    /// Whether every check holds.
    pub fn functional(&self) -> bool {
        self.start <= SWING_TOL
            && self.swing <= SWING_TOL
            && self.track <= TRACK_TOL
            && self.rule <= SWING_TOL
    }

    /// The fraction of the tolerances used (over 1: a failure).
    pub fn used(&self) -> f64 {
        (self.start / SWING_TOL)
            .max(self.swing / SWING_TOL)
            .max(self.track / TRACK_TOL)
            .max(self.rule / SWING_TOL)
    }
}

/// The logic of every unit of a chain over a window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Logic {
    /// Per stage signal, in chain order.
    pub units: Vec<UnitLogic>,
}

impl Logic {
    /// The worst `(start, swing, track, rule)` over the units.
    pub fn worst(&self) -> (f64, f64, f64, f64) {
        self.units.iter().fold((0.0, 0.0, 0.0, 0.0), |w, u| {
            (
                w.0.max(u.start),
                w.1.max(u.swing),
                w.2.max(u.track),
                w.3.max(u.rule),
            )
        })
    }

    /// Whether there are units and every one is functional.
    pub fn functional(&self) -> bool {
        !self.units.is_empty() && self.units.iter().all(UnitLogic::functional)
    }

    /// The worst unit's fraction of the tolerances used.
    pub fn used(&self) -> f64 {
        self.units.iter().map(UnitLogic::used).fold(0.0, f64::max)
    }

    /// The worst unit (by [`UnitLogic::used`]).
    pub fn worst_unit(&self) -> Option<&UnitLogic> {
        self.units
            .iter()
            .max_by(|a, b| a.used().total_cmp(&b.used()))
    }
}

/// The plateau and rest centres of a wave of a signal of `level`, seconds
/// after its wave's cycle start (as [`crate::lal2_chain_run::check`]).
fn centres(t: &Timing, level: isize) -> [f64; 2] {
    let k = level as f64 * t.tick();
    let fall = k + 6.0 * t.tick();
    [
        0.5 * (k + t.ramp + fall),
        0.5 * (fall + t.ramp + k + TICKS as f64 * t.tick()),
    ]
}

/// Where a gate input's level comes from.
enum Src<'a> {
    /// A stage output: the waveform.
    Tab(&'a [f64]),
    /// A driven input: its ideal source on the gate drives' timing.
    Ideal(&'a Signal, u8),
}

/// [`Logic`] of `chain` on its waveform `tab` (time `0` at the chain's
/// time `0`) over the cycles `cycles`: the stage outputs on the clocks'
/// timing `t`, the driven inputs on the gate drives' timing `gates`, the
/// rule against the clock rails `clocks` (`clocks[ph]` carries `φ_ph`).
pub fn check_logic(
    tab: &Table,
    t: &Timing,
    gates: &Timing,
    chain: &Chain,
    clocks: &[&str; TICKS],
    cycles: Range<usize>,
) -> Result<Logic, String> {
    if cycles.is_empty() {
        return Err(format!("no cycles in {cycles:?}"));
    }
    let time = col(tab, "time")?;
    let kv: Vec<&[f64]> = clocks
        .iter()
        .map(|c| col(tab, &format!("v({c})")))
        .collect::<Result<_, _>>()?;
    let end = *time.last().ok_or("an empty waveform")?;
    let (w0, w_end) = (
        cycles.start as f64 * t.cycle(),
        cycles.end as f64 * t.cycle(),
    );
    if end < w_end * (1.0 - 1e-9) {
        return Err(format!(
            "the waveform ends at {end:e} s, before {w_end:e} s"
        ));
    }
    let w1 = w_end.min(end);
    let mut src = std::collections::HashMap::new();
    for s in &chain.signals {
        for l in 0..2u8 {
            let s2 = match s.kind {
                Kind::Stage { .. } => Src::Tab(col(tab, &format!("v({})", wire(&s.name, l)))?),
                Kind::Driven => Src::Ideal(s, l),
                _ => return Err(format!("{}: only stage and driven signals", s.name)),
            };
            src.insert(wire(&s.name, l), s2);
        }
    }
    let level = |node: &str, x: f64| -> Result<f64, String> {
        match src.get(node) {
            Some(Src::Tab(v)) => Ok(energy::interp(time, v, x)),
            Some(Src::Ideal(s, l)) => Ok(chain.level_at(gates, s, *l, x)),
            None => Err(format!("no signal drives the gate input {node}")),
        }
    };
    let inputs = chain.gate_inputs();
    let dt = t.tick() / TRACK_SAMPLES as f64;
    let k0 = cycles.start * TICKS * TRACK_SAMPLES;
    let k1 = if w_end >= end {
        (end / dt).floor() as usize
    } else {
        (w1 / dt + 1e-9).floor() as usize
    };
    let mut units = Vec::new();
    for s in chain
        .signals
        .iter()
        .filter(|s| matches!(s.kind, Kind::Stage { .. }))
    {
        let mut u = UnitLogic {
            name: s.name.clone(),
            start: 0.0,
            swing: 0.0,
            track: 0.0,
            rule: 0.0,
        };
        for l in 0..2u8 {
            let Some(Src::Tab(v)) = src.get(&wire(&s.name, l)) else {
                unreachable!("a stage wire is read from the waveform")
            };
            let want = |x: f64| chain.level_at(t, s, l, x);
            u.start = u.start.max((v[0] - want(0.0)).abs() / t.vdd);
            for at in centres(t, s.level) {
                let lo = ((w0 - at) / t.cycle()).floor() as i64 - 1;
                let hi = ((w1 - at) / t.cycle()).ceil() as i64 + 1;
                for c in lo..=hi {
                    let x = c as f64 * t.cycle() + at;
                    if x >= w0 && x <= w1 {
                        let e = (energy::interp(time, v, x) - want(x)).abs() / t.vdd;
                        u.swing = u.swing.max(e);
                    }
                }
            }
            for n in k0..=k1 {
                let x = n as f64 * dt;
                let e = (energy::interp(time, v, x) - want(x)).abs() / t.vdd;
                u.track = u.track.max(e);
            }
        }
        for (_, node, ph) in inputs.iter().filter(|i| i.0 == s.name) {
            let k = kv[*ph];
            for c in cycles.clone() {
                for tick in [*ph, *ph + TICKS / 2] {
                    let at = |f: f64| {
                        c as f64 * t.cycle() + (tick % TICKS) as f64 * t.tick() + f * t.ramp
                    };
                    let moves =
                        energy::interp(time, k, at(0.95)) - energy::interp(time, k, at(0.05));
                    if moves.abs() <= STOPPED * t.vdd {
                        continue;
                    }
                    for f in [0.05, 0.5, 0.95] {
                        let y = level(node, at(f))?;
                        u.rule = u.rule.max(y.abs().min((y - t.vdd).abs()) / t.vdd);
                    }
                }
            }
        }
        units.push(u);
    }
    Ok(Logic { units })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_cosim::{self as bc, Pattern};
    use crate::clocks;
    use crate::lal2_chain::Built;
    use crate::lal2_chain_run as cr;
    use crate::lal2_prefix as px;

    const PH: [&str; TICKS] = ["ph0", "ph1", "ph2", "ph3", "ph4", "ph5", "ph6", "ph7"];
    const BK: [&str; TICKS] = ["bk0", "bk1", "bk2", "bk3", "bk4", "bk5", "bk6", "bk7"];

    fn pair() -> crate::devices::Pair {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        crate::devices::Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    /// The 10 MHz pick's prefix slice over 16 random waves, its ideal
    /// waveform (the clocks also as `bk<ph>`, every current 0) with a
    /// smooth error of `err` V on every stage wire.
    fn setup(err: f64) -> (Chain, Timing, Built, Table) {
        let t = bc::timing(&px::PICKS[0]);
        let chain = px::chain(&Pattern::Random.waves(16));
        let built = chain.build(&pair(), None);
        let per = 400;
        let n = chain.waves() * per;
        let time: Vec<f64> = (0..=n).map(|k| k as f64 * t.cycle() / per as f64).collect();
        let mut tab = Table::new();
        for name in cr::vectors(&chain, &t, &built.taps) {
            tab.insert(name, vec![0.0; time.len()]);
        }
        for (_, rail, _) in &built.taps {
            tab.entry(format!("v({rail})"))
                .or_insert_with(|| vec![0.0; time.len()]);
        }
        let f = |g: &dyn Fn(f64) -> f64| time.iter().map(|&x| g(x)).collect::<Vec<f64>>();
        tab.insert("v(vdd)".into(), f(&|_| t.vdd));
        for ph in 0..TICKS {
            tab.insert(format!("v({})", clocks::hat(ph)), f(&|x| t.hat_at(ph, x)));
            tab.insert(format!("v(bk{ph})"), f(&|x| t.hat_at(ph, x)));
        }
        for (i, s) in chain.signals.iter().enumerate() {
            let e = if s.kind == Kind::Driven { 0.0 } else { err };
            for l in 0..2u8 {
                let p = t.cycle() * (1.3 + 0.17 * i as f64 + 0.05 * f64::from(l));
                let v = f(&|x| {
                    chain.level_at(&t, s, l, x) + e * (std::f64::consts::TAU * x / p + 0.7).sin()
                });
                tab.insert(format!("v({})", wire(&s.name, l)), v);
            }
        }
        tab.insert("time".into(), time);
        (chain, t, built, tab)
    }

    /// Over cycles `1 ..` of the whole run, `check_logic` is
    /// `lal2_chain_run::check`'s logic, unit for unit.
    #[test]
    fn check_logic_is_the_chain_runs_check() {
        let (chain, t, built, tab) = setup(0.004);
        let o = cr::check(&tab, &t, &chain, &built).unwrap();
        let g = check_logic(&tab, &t, &t, &chain, &PH, 1..chain.waves()).unwrap();
        let names: Vec<&String> = g.units.iter().map(|u| &u.name).collect();
        assert_eq!(names.len(), 9);
        assert_eq!(names, cr::unit_names(&chain).iter().collect::<Vec<_>>());
        for u in &g.units {
            let c = o.unit(&u.name).unwrap();
            for (a, b) in [(u.track, c.track), (u.swing, c.swing), (u.rule, c.rule)] {
                assert!((a - b).abs() <= 1e-12, "{}: {a} vs {b}", u.name);
            }
        }
        let (start, swing, track, rule) = g.worst();
        assert!((start - o.start).abs() <= 1e-12);
        // the error reaches every check
        assert!(start > 1e-4 && swing > 1e-3 && track > 1e-3 && rule > 1e-3);
        assert!(g.functional() && o.functional());
        assert!((g.used() - o.used().max(o.start / SWING_TOL)).abs() <= 1e-12);
        // the clocks by another name: the same logic
        assert_eq!(
            check_logic(&tab, &t, &t, &chain, &BK, 1..chain.waves()).unwrap(),
            g
        );
    }

    /// One wire stuck at mid-rail from cycle 6 is caught on its unit (and
    /// on the rule of the units that read it), by both checks; a window
    /// before it is clean.
    #[test]
    fn check_logic_catches_one_stuck_wire() {
        let (chain, t, built, mut tab) = setup(0.002);
        let time = tab["time"].clone();
        let bad = "pp_";
        let w = tab.get_mut(&format!("v({})", wire(bad, 1))).unwrap();
        for (v, x) in w.iter_mut().zip(&time) {
            if *x >= 6.0 * t.cycle() {
                *v = 0.5 * t.vdd;
            }
        }
        let o = cr::check(&tab, &t, &chain, &built).unwrap();
        let g = check_logic(&tab, &t, &t, &chain, &BK, 1..chain.waves()).unwrap();
        assert!(!g.functional() && !o.functional());
        let readers: Vec<&str> = chain
            .gate_inputs()
            .into_iter()
            .filter(|i| i.1 == wire(bad, 1) && chain.get(&i.0).is_some())
            .map(|i| chain.get(&i.0).unwrap().name.as_str())
            .collect();
        assert!(!readers.is_empty());
        for u in &g.units {
            let c = o.unit(&u.name).unwrap();
            assert!((u.track - c.track).abs() <= 1e-12 && (u.rule - c.rule).abs() <= 1e-12);
            let hit = u.name == bad || readers.contains(&u.name.as_str());
            assert_eq!(!u.functional(), hit, "{}: {u:?}", u.name);
        }
        let own = g.units.iter().find(|u| u.name == bad).unwrap();
        assert!(own.track >= 0.49 && own.swing >= 0.49, "{own:?}");
        // a reader's rule (mid-rail input, against the tighter tolerance)
        let worst = g.worst_unit().unwrap();
        assert!(
            readers.contains(&worst.name.as_str()) && worst.rule >= 0.49,
            "{worst:?}"
        );
        // before the fault: clean (the window ends at cycle 5)
        let early = check_logic(&tab, &t, &t, &chain, &BK, 1..5).unwrap();
        assert!(early.functional(), "{early:?}");
        // a restart's window from cycle 0 reads the start too
        assert!(
            check_logic(&tab, &t, &t, &chain, &BK, 0..5)
                .unwrap()
                .functional()
        );
    }

    #[test]
    fn check_logic_refuses_a_missing_clock_or_window() {
        let (chain, t, _, mut tab) = setup(0.0);
        assert!(check_logic(&tab, &t, &t, &chain, &BK, 3..3).is_err());
        let past = chain.waves() + 1;
        assert!(check_logic(&tab, &t, &t, &chain, &BK, 1..past).is_err());
        tab.remove("v(bk5)");
        let e = check_logic(&tab, &t, &t, &chain, &BK, 1..4).unwrap_err();
        assert!(e.contains("v(bk5)"), "{e}");
    }

    #[test]
    fn a_unit_fails_on_any_one_check() {
        let ok = UnitLogic {
            name: "g_".into(),
            start: 0.0,
            swing: 0.0,
            track: 0.0,
            rule: 0.0,
        };
        assert!(ok.functional() && ok.used() == 0.0);
        let bump = |f: &dyn Fn(&mut UnitLogic)| {
            let mut u = ok.clone();
            f(&mut u);
            u
        };
        for u in [
            bump(&|u| u.start = 1.01 * SWING_TOL),
            bump(&|u| u.swing = 1.01 * SWING_TOL),
            bump(&|u| u.track = 1.01 * TRACK_TOL),
            bump(&|u| u.rule = 1.01 * SWING_TOL),
        ] {
            assert!(!u.functional() && (u.used() - 1.01).abs() < 1e-12, "{u:?}");
            let g = Logic {
                units: vec![ok.clone(), u],
            };
            assert!(!g.functional() && g.used() > 1.0);
        }
        assert!(!Logic::default().functional());
    }
}
