//! Stopping and restarting a 2LAL domain (issue #301, gate criterion 4 of
//! #23 as restated for 2LAL): the bench, the restart sequences, the rules
//! a sequence must keep, and the energy account (break-even idle length).
//!
//! # The bench
//!
//! Two chains of [`STAGES`] buffer latch pairs ([`crate::lal2_chain`]) on
//! levels 1 … 4, so the domain uses all 8 phases (stage 4's reverse enable
//! is on `φ_7`). Each chain is fed at level 0 by an **ideal latched driver
//! standing in for a retention ring** (#274): it pulses a valid value in
//! every wave, through the stop, as a running ring does; the ring is
//! rewritten during the stop ([`ring_value`]), so the restarted waves
//! carry the other value and no state from before the stop can pass for
//! them. The two chains carry complementary values, so every wave drives
//! both wires. The reverse gate of stage 4 reads an ideal driver at level
//! 5, the Bennett copy of the next domain, which runs in the same waves.
//!
//! The domain's stages draw from their **own rails** ([`Chain::domain`]):
//! gated copies `ph<i>d` of the 8 clocks (a per-phase clock enable) and
//! `cl<a>d` of the helpers `č` (a per-phase helper enable), ideal sources
//! built from whole trapezoid pulses ([`Wave::Windows`]). The master
//! clocks keep running for the rings. The enable switches are ideal: their
//! own energy and leakage are not in the deck.
//!
//! # The rules ([`Plan::check`])
//!
//! Stage `k` handles wave `w` with four clock pulses, at absolute ticks
//! `8w + k − 1` (forward enable), `8w + k` (forward gate), `8w + k + 2`
//! (reverse gate) and `8w + k + 3` (reverse enable). Stopped at the low
//! level, every rail is at 0, so both wires of a stopped signal are at 0
//! and every pass PMOS of a gate reading it conducts (#269, [`crate::lal2`]):
//!
//! - **R0** every clock pulse is whole: it starts with its own rising edge;
//! - **R1** (the 2LAL rule at restart) a gate pulses only in a wave in
//!   which every input it reads carries a value;
//! - **R2** a stage's forward gate pulses for a wave if and only if its
//!   reverse gate does (else its output is left high, or jumps);
//! - **R3** each gate pulse has its enable pulse (an enable pulse alone
//!   joins two nodes at 0 and is allowed);
//! - **R4** the helper of a gate's phase is high over the rest after each
//!   gate pulse and low while the gate's inputs are valid; held helpers
//!   ([`Helpers::Held`]) are high without a gap from each rest to the next
//!   input (or the end of the run).
//!
//! The values the deck is checked against follow from the pulses: a stage
//! carries a value in a wave only if its forward gate pulses then with
//! valid inputs; elsewhere its wires are expected at 0.
//!
//! # The sequences ([`Start`], [`Helpers`])
//!
//! A domain computes waves `−1 … RUN − 1`, stops for `stop` waves and
//! computes [`AFTER`] more. The stop is the same for every sequence: each
//! phase stops at the low level after its last pulse. The restart:
//! (a) [`Start::InOrder`]: each phase is enabled at its first rising edge,
//! in tick order, when the inputs of its gates are valid; (b)
//! [`Start::AtOnce`]: every phase is enabled at one instant (the start of
//! the first restarted cycle), the phases that are high there rising over
//! one ramp (a soft start), as the simulator's own start does when the
//! first wave carries a valid vector (#37). [`Start::Early`] enables one
//! phase a cycle early. The helpers stop at the low level and come back
//! with their first rest ([`Helpers::Stopped`], #274's parking: the
//! stopped nodes float), are raised a cycle before the restart and held
//! until each stage's first input rises ([`Helpers::First`]), stay high
//! through the stop ([`Helpers::Held`], the chosen sequence
//! [`Plan::CHOSEN`]: no node floats), or stay off ([`Helpers::Off`]).
//!
//! # The account ([`account`])
//!
//! The domain's energy per cycle is its units' rail taps and the supply
//! (the ring stand-ins' energy is the ring's). Over the span from the
//! first cycle without a new wave to the last restarted wave,
//! `restart = Σ (run − reference) + stop · saving`: the energy above an
//! ideal stop and start (`reference`: the same deck never stopped). The
//! saving per idle cycle is the clocked energy per cycle minus the stopped
//! energy per cycle (measured in the cycles where no domain rail moves);
//! the break-even idle length is `restart / saving` cycles.

use crate::clocks::{TICKS, Timing};
use crate::lal2_chain::{Chain, Kind, Op, Signal, Wave};

/// Buffer stages per chain (levels 1 … `STAGES`).
pub const STAGES: isize = 4;

/// Waves computed before the stop (from wave 0; wave −1 is up at `t = 0`).
pub const RUN: isize = 3;

/// Waves stopped in the restart runs: one cycle with the last pulses'
/// tails, one quiet cycle, one in which [`Helpers::First`] rises.
pub const STOP: isize = 3;

/// Waves computed after the restart.
pub const AFTER: isize = 3;

/// The suffix of the domain's rails.
pub const DOMAIN: &str = "d";

/// The two chains: name and the ring's value before the stop.
pub const CHAINS: [(&str, bool); 2] = [("a", false), ("b", true)];

const T: isize = TICKS as isize;

/// How the clocks restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// (a) Each phase at its first rising edge, in tick order.
    InOrder,
    /// (b) Every phase at one instant, the start of the first restarted
    /// cycle.
    AtOnce,
    /// (a) with phase `p` enabled one cycle early.
    Early(usize),
}

/// What the helpers do across the stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Helpers {
    /// High through the stop (and after the last wave), falling as each
    /// stage's first input rises: no node floats.
    Held,
    /// Low through the stop, back with their first rest (#274).
    Stopped,
    /// Raised in the cycle before the restart, held until each stage's
    /// first input rises.
    First,
    /// Off from the stop on.
    Off,
}

/// A run's schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// The clocks' restart.
    pub start: Start,
    /// The helpers.
    pub helpers: Helpers,
    /// Waves stopped (0: the reference, never stopped).
    pub stop: isize,
}

/// The ring stand-in's value of chain `v0` (its value before the stop) in
/// wave `w`: rewritten in the middle of the stop.
pub fn ring_value(v0: bool, w: isize) -> bool {
    v0 ^ (w > RUN)
}

/// Wire base of chain `c`'s level `k` signal.
pub fn signal(c: &str, k: isize) -> String {
    format!("{c}{k}_")
}

impl Plan {
    /// The never-stopped reference.
    pub const REFERENCE: Plan = Plan {
        start: Start::InOrder,
        helpers: Helpers::Held,
        stop: 0,
    };

    /// The chosen sequence: (a) with the helpers held.
    pub const CHOSEN: Plan = Plan::with(Start::InOrder, Helpers::Held);

    /// The restart candidates run at TT, the chosen one first.
    pub const CANDIDATES: [Plan; 6] = [
        Plan::CHOSEN,
        Plan::with(Start::InOrder, Helpers::First),
        Plan::with(Start::InOrder, Helpers::Stopped),
        Plan::with(Start::AtOnce, Helpers::Held),
        Plan::with(Start::Early(3), Helpers::Held),
        Plan::with(Start::InOrder, Helpers::Off),
    ];

    /// A restart plan with [`STOP`] waves stopped.
    pub const fn with(start: Start, helpers: Helpers) -> Plan {
        Plan {
            start,
            helpers,
            stop: STOP,
        }
    }

    /// Short label.
    pub fn label(&self) -> String {
        if self.stop == 0 {
            return "reference".into();
        }
        let s = match self.start {
            Start::InOrder => "in-order".to_string(),
            Start::AtOnce => "at-once".to_string(),
            Start::Early(p) => format!("phase {p} early"),
        };
        format!("{s}, helpers {:?}", self.helpers).to_lowercase()
    }

    /// The first restarted wave (the same in the reference, so that its
    /// cycles line up with the restart runs').
    pub fn first(&self) -> isize {
        RUN + STOP
    }

    /// The last computed wave.
    pub fn last(&self) -> isize {
        self.first() + AFTER - 1
    }

    /// The run's cycles (one after the last wave, which ends in it).
    pub fn cycles(&self) -> usize {
        (self.last() + 2) as usize
    }

    /// Whether the plan computes wave `w` (the reference: every wave of
    /// the same span).
    pub fn computes(&self, w: isize) -> bool {
        let span = if self.stop == 0 { -1 } else { self.first() };
        (-1..RUN).contains(&w) || (span..=self.last()).contains(&w)
    }

    /// The pulses (absolute rising ticks) the computed waves need, sorted.
    fn needed(&self) -> Vec<isize> {
        let mut v = Vec::new();
        for w in (-1..=self.last()).filter(|w| self.computes(*w)) {
            for k in 1..=STAGES {
                v.extend([k - 1, k, k + 2, k + 3].map(|d| T * w + d));
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// The clock windows of phase `p`, `[on, off]` in absolute ticks
    /// (rising over one ramp from `on`, falling from `off`).
    pub fn clock(&self, p: isize) -> Vec<(isize, isize)> {
        let mut v: Vec<(isize, isize)> = self
            .needed()
            .into_iter()
            .filter(|x| x.rem_euclid(T) == p)
            .map(|x| (x, x + 4))
            .collect();
        let t0 = T * self.first();
        match self.start {
            Start::InOrder => {}
            Start::AtOnce => {
                let tail = t0 - T + p;
                if self.stop > 0 && tail + 4 > t0 {
                    v.push((t0, tail + 4));
                }
            }
            Start::Early(q) if q as isize == p && self.stop > 0 => {
                if let Some(&(x, _)) = v.iter().find(|x| x.0 >= t0) {
                    v.push((x - T, x - T + 4));
                }
            }
            Start::Early(_) => {}
        }
        v.sort();
        v
    }

    /// The gate pulses on phase `a` the plan intends (the helpers follow
    /// these, not the clock windows).
    fn gate_pulses(&self, a: isize) -> Vec<isize> {
        let gated =
            (1..=STAGES).any(|k| (k - a).rem_euclid(T) == 0 || (k + 2 - a).rem_euclid(T) == 0);
        let all = self.needed().into_iter().filter(|x| x.rem_euclid(T) == a);
        if gated { all.collect() } else { Vec::new() }
    }

    /// The phases with gates (and so helpers).
    pub fn helper_phases() -> Vec<isize> {
        (0..T)
            .filter(|&a| (1..=STAGES).any(|k| k.rem_euclid(T) == a || (k + 2).rem_euclid(T) == a))
            .collect()
    }

    /// The helper windows of the gates on phase `a` (absolute ticks).
    pub fn helper(&self, a: isize) -> Vec<(isize, isize)> {
        let t0 = T * self.first();
        let pulses = self.gate_pulses(a);
        let mut v: Vec<(isize, isize)> = pulses
            .iter()
            .filter(|&&x| self.helpers != Helpers::Off || self.stop == 0 || x < t0)
            .map(|&x| (x + 5, x + 7))
            .collect();
        if self.helpers == Helpers::First
            && self.stop > 0
            && let Some(&x) = pulses.iter().find(|&&x| x >= t0)
        {
            v.push((t0 - T, x - 1));
        }
        if self.helpers == Helpers::Held {
            // high from each rest to the next pulse's input, and to the end
            let end = T * (self.cycles() as isize + 1);
            for (i, &x) in pulses.iter().enumerate() {
                let next = pulses.get(i + 1).map_or(end, |n| n - 1);
                if next > x + 7 {
                    v.push((x + 5, next));
                }
            }
        }
        v.sort();
        v
    }

    /// The chains with the values the pulses give (see the module notes),
    /// and the domain's rails as extras over `t`.
    pub fn chain(&self, t: &Timing) -> Chain {
        let cycles = self.cycles();
        let waves = || -1..cycles as isize;
        let pulses: Vec<Vec<(isize, isize)>> = (0..T).map(|p| self.clock(p)).collect();
        let pulse = |x: isize| {
            let p = x.rem_euclid(T) as usize;
            pulses[p]
                .iter()
                .any(|&(on, off)| on <= x + 3 && off == x + 4)
        };
        let mut signals = Vec::new();
        for (c, v0) in CHAINS {
            let ring: Vec<Option<bool>> = waves().map(|w| Some(ring_value(v0, w))).collect();
            let mut prev = ring.clone();
            signals.push(driven(&signal(c, 0), 0, ring));
            let mut stages = Vec::new();
            for k in 1..=STAGES {
                let vals: Vec<Option<bool>> = waves()
                    .zip(&prev)
                    .map(|(w, v)| v.filter(|_| pulse(T * w + k)))
                    .collect();
                stages.push(Signal {
                    name: signal(c, k),
                    level: k,
                    kind: Kind::Stage {
                        op: Op::Buf,
                        fwd: vec![signal(c, k - 1)],
                        rev: vec![signal(c, k + 1)],
                        gated: None,
                    },
                    values: vals.clone(),
                });
                prev = vals;
            }
            signals.push(driven(&signal(c, STAGES + 1), STAGES + 1, prev));
            signals.extend(stages);
        }
        let secs = |w: &[(isize, isize)]| Wave::Windows {
            windows: w
                .iter()
                .map(|&(a, b)| (a as f64 * t.tick(), b as f64 * t.tick()))
                .collect(),
            invert: false,
        };
        let mut extras: Vec<(String, Wave)> = (0..T)
            .map(|p| {
                (
                    format!("{}{DOMAIN}", crate::clocks::hat(p as usize)),
                    secs(&pulses[p as usize]),
                )
            })
            .collect();
        for a in Plan::helper_phases() {
            extras.push((
                format!("{}{DOMAIN}", crate::lal2::clamp(a as usize)),
                secs(&self.helper(a)),
            ));
        }
        Chain {
            signals,
            loads: Vec::new(),
            extras,
            cycles,
            domain: DOMAIN.into(),
            balanced: false,
            symtree: false,
        }
    }

    /// Check the rules R0 … R4 of the module notes on the plan's windows
    /// and the values they give (`chain`, from [`Plan::chain`]).
    pub fn check(&self, chain: &Chain) -> Result<(), String> {
        let windows: Vec<Vec<(isize, isize)>> = (0..T).map(|p| self.clock(p)).collect();
        let mut pulses = Vec::new();
        for (p, ws) in windows.iter().enumerate() {
            for &(on, off) in ws {
                let x = on - (on - p as isize).rem_euclid(T);
                if (on, off) != (x, x + 4) {
                    return Err(format!(
                        "R0: phase {p} starts at tick {on}, inside its pulse from tick {x}"
                    ));
                }
                pulses.push(x);
            }
        }
        let has = |x: isize| pulses.contains(&x);
        let value = |s: &str, w: isize| -> Option<bool> {
            let sig = chain.get(s)?;
            *sig.values.get((w + 1) as usize)?
        };
        let n = chain.cycles as isize;
        for s in &chain.signals {
            let Kind::Stage { fwd, rev, .. } = &s.kind else {
                continue;
            };
            let k = s.level;
            for w in -1..n {
                let (f, r) = (has(T * w + k), has(T * w + k + 2));
                for (on, ins, side) in [(f, fwd, "forward"), (r, rev, "reverse")] {
                    if on && ins.iter().any(|i| value(i, w).is_none()) {
                        return Err(format!(
                            "R1: {} {side} gate pulses in wave {w} with an input at rest",
                            s.name
                        ));
                    }
                }
                if f != r {
                    return Err(format!(
                        "R2: {} forward {f}, reverse {r} in wave {w}",
                        s.name
                    ));
                }
                if (f && !has(T * w + k - 1)) || (r && !has(T * w + k + 3)) {
                    return Err(format!(
                        "R3: {} gate without its enable in wave {w}",
                        s.name
                    ));
                }
            }
        }
        for a in Plan::helper_phases() {
            let hw = self.helper(a);
            let mut own: Vec<isize> = pulses
                .iter()
                .copied()
                .filter(|x| x.rem_euclid(T) == a)
                .collect();
            own.sort();
            for (i, &x) in own.iter().enumerate() {
                // held: high without a gap until the next input (or the end)
                let until = match (self.helpers, own.get(i + 1)) {
                    (Helpers::Held, Some(n)) => n - 1,
                    (Helpers::Held, None) => T * chain.cycles as isize,
                    _ => x + 7,
                };
                if !hw.iter().any(|&(on, off)| on <= x + 5 && off >= until) {
                    return Err(format!(
                        "R4: helper {a} not high from the pulse at tick {x} to tick {until}"
                    ));
                }
                if hw.iter().any(|&(on, off)| off > x - 1 && on < x + 5) {
                    return Err(format!(
                        "R4: helper {a} high while the inputs of the pulse at tick {x} are valid"
                    ));
                }
            }
        }
        Ok(())
    }

    /// The cycles in which no domain rail moves (no clock pulse, no helper
    /// edge; a helper held high is parked): the stopped energy is
    /// measured there.
    pub fn quiet(&self) -> Vec<usize> {
        let pulses: Vec<(isize, isize)> = (0..T).flat_map(|p| self.clock(p)).collect();
        let helpers: Vec<(isize, isize)> = Plan::helper_phases()
            .into_iter()
            .flat_map(|a| self.helper(a))
            .collect();
        (1..self.cycles())
            .filter(|&c| {
                let r = T * c as isize..T * (c as isize + 1);
                let clear = pulses.iter().all(|&(on, off)| off < r.start || on >= r.end);
                clear
                    && helpers
                        .iter()
                        .all(|&(on, off)| !r.contains(&on) && !r.contains(&off))
            })
            .collect()
    }
}

fn driven(name: &str, level: isize, values: Vec<Option<bool>>) -> Signal {
    Signal {
        name: name.into(),
        level,
        kind: Kind::Driven,
        values,
    }
}

/// The energy account of a restart (see the module notes), joules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Account {
    /// Clocked energy per cycle (the reference over the span).
    pub clocked: f64,
    /// Stopped energy per cycle (the quiet cycles).
    pub stopped: f64,
    /// Energy above an ideal stop and start.
    pub restart: f64,
}

impl Account {
    /// Energy saved per idle cycle.
    pub fn saving(&self) -> f64 {
        self.clocked - self.stopped
    }

    /// The idle length (cycles) above which stopping saves energy.
    pub fn breakeven(&self) -> f64 {
        self.restart / self.saving()
    }
}

/// The account of `plan` from the domain's energy per cycle of its run and
/// of the reference (index `c − 1` for cycle `c`).
pub fn account(plan: &Plan, run: &[f64], reference: &[f64]) -> Result<Account, String> {
    let span = RUN as usize..=plan.last() as usize;
    let at = |v: &[f64], c: usize| v.get(c - 1).copied().ok_or(format!("no cycle {c}"));
    let quiet = plan.quiet();
    if quiet.is_empty() || plan.stop == 0 {
        return Err(format!("{}: no quiet cycle", plan.label()));
    }
    let (mut diff, mut refs) = (0.0, 0.0);
    for c in span.clone() {
        diff += at(run, c)? - at(reference, c)?;
        refs += at(reference, c)?;
    }
    let clocked = refs / span.count() as f64;
    let mut stopped = 0.0;
    for &c in &quiet {
        stopped += at(run, c)?;
    }
    stopped /= quiet.len() as f64;
    Ok(Account {
        clocked,
        stopped,
        restart: diff + plan.stop as f64 * (clocked - stopped),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Timing {
        Timing::new(0.6, 100e-9)
    }

    #[test]
    fn in_order_keeps_every_rule_and_the_others_break_one() {
        let ok = Plan::CANDIDATES[0];
        ok.check(&ok.chain(&t())).unwrap();
        for p in &Plan::CANDIDATES[1..3] {
            p.check(&p.chain(&t())).unwrap();
        }
        Plan::REFERENCE.check(&Plan::REFERENCE.chain(&t())).unwrap();
        let err = |p: Plan| p.check(&p.chain(&t())).unwrap_err();
        assert!(
            err(Plan::CANDIDATES[3]).starts_with("R0: phase 5"),
            "{}",
            err(Plan::CANDIDATES[3])
        );
        // phase 3 a cycle early: stage 1's reverse gate reads stage 2 at rest
        assert!(
            err(Plan::CANDIDATES[4]).starts_with("R1: a1_ reverse"),
            "{}",
            err(Plan::CANDIDATES[4])
        );
        assert!(
            err(Plan::CANDIDATES[5]).starts_with("R4: helper 1"),
            "{}",
            err(Plan::CANDIDATES[5])
        );
    }

    #[test]
    fn the_running_chain_follows_the_timing_rule_and_the_values() {
        // the chain's own check, with the ring stand-ins at rest in the
        // waves the domain does not compute (the stages ignore them there)
        for p in [Plan::REFERENCE, Plan::CANDIDATES[0]] {
            let mut c = p.chain(&t());
            for s in c.signals.iter_mut().filter(|s| s.level == 0) {
                for (i, v) in s.values.iter_mut().enumerate() {
                    if !p.computes(i as isize - 1) {
                        *v = None;
                    }
                }
            }
            c.check().unwrap();
        }
        assert_eq!(Plan::REFERENCE.cycles(), Plan::CANDIDATES[0].cycles());
        let p = Plan::CANDIDATES[0];
        let c = p.chain(&t());
        assert_eq!(c.cycles, (RUN + STOP + AFTER + 1) as usize);
        let s = |n: &str| c.get(n).unwrap().values.clone();
        let w0 = p.first();
        for k in 1..=STAGES {
            let v = s(&signal("a", k));
            assert_eq!(
                v[(RUN + 1) as usize..=w0 as usize],
                vec![None; STOP as usize]
            );
            // the restarted waves carry the rewritten value
            assert_eq!(v[(w0 + 1) as usize], Some(true));
            assert_eq!(v[0], Some(false));
        }
        assert_eq!(s("b5_"), s("b4_"));
        // the domain's rails: 8 clocks and the helpers of phases 1 … 6
        assert_eq!(Plan::helper_phases(), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(c.extras.len(), 14);
        // at t = 0 the domain clocks equal the master clocks
        for (i, (name, w)) in c.extras.iter().take(8).enumerate() {
            assert_eq!(name, &format!("ph{i}d"));
            for x in [0.0, 0.3, 1.1, 3.7, 7.5] {
                let at = x * t().tick();
                assert!(
                    (w.at(&t(), at) - t().hat_at(i, at)).abs() < 1e-12,
                    "{name} {x}"
                );
            }
        }
        // ... and the helpers the master helpers in the first cycles
        for a in Plan::helper_phases() {
            let w = &c.extras[8 + a as usize - 1].1;
            for k in 0..16 {
                let x = (k as f64 + 0.5) * t().tick();
                let want = crate::lal2::clamp_at(&t(), a as usize, 4, x, &|i, y| t().hat_at(i, y));
                assert!((w.at(&t(), x) - want).abs() < 1e-12, "cl{a} at {k}");
            }
        }
    }

    #[test]
    fn the_stop_and_the_restart_pulse_in_order() {
        let p = Plan::CHOSEN;
        let t0 = T * p.first();
        for ph in 0..T {
            let c = p.clock(ph);
            // the last pulse before the stop is in the last running cycle
            let last = c.iter().filter(|w| w.0 < t0).map(|w| w.0).max().unwrap();
            assert_eq!(last, T * (RUN - 1) + ph);
            // the first after it is the phase's own tick of the first cycle
            let first = c.iter().find(|w| w.0 >= t0).unwrap().0;
            assert_eq!(first, t0 + ph);
        }
        // held helpers: high from the last rest to the first input
        assert!(p.helper(1).contains(&(T * (RUN - 1) + 6, t0)));
        assert_eq!(p.quiet(), vec![(RUN + 1) as usize, (RUN + 2) as usize]);
        assert_eq!(p.label(), "in-order, helpers held");
        // helpers First rise a cycle before the restart
        let first = Plan::CANDIDATES[1];
        assert!(first.helper(1).contains(&(t0 - T, t0)));
        assert_eq!(first.quiet(), vec![(RUN + 1) as usize]);
        // helpers Stopped: low from the last rest to the first pulse
        let stopped = Plan::CANDIDATES[2];
        assert!(stopped.helper(1).iter().all(|w| w.0 >= t0 || w.1 < t0 - T));
        assert!(Plan::REFERENCE.quiet().is_empty());
    }

    #[test]
    fn the_account_subtracts_the_reference_and_counts_the_stopped_energy() {
        let p = Plan::CANDIDATES[1];
        let n = p.cycles() - 1;
        let reference = vec![10.0; n];
        let mut run = reference.clone();
        // the stopped cycles at 1 each, the first restarted cycle 4 above
        // the reference
        for c in RUN..p.first() {
            run[c as usize - 1] = 1.0;
        }
        run[p.first() as usize - 1] += 4.0;
        let a = account(&p, &run, &reference).unwrap();
        assert_eq!((a.clocked, a.stopped, a.saving()), (10.0, 1.0, 9.0));
        // Σ(run − ref) = 3 · (1 − 10) + 4, plus 3 stopped cycles' saving
        assert!((a.restart - 4.0).abs() < 1e-9, "{a:?}");
        assert!((a.breakeven() - 4.0 / 9.0).abs() < 1e-12);
        assert!(account(&Plan::REFERENCE, &run, &reference).is_err());
    }
}
