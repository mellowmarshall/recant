//! The #18 reference bank in a burst (issue #1068, #295 Phase 1 Gate G5):
//! ngspice decks of its cold ring-up, its coast-down and its active drain,
//! against the burst bound of `recant_engine::apps_tank`.
//!
//! **The bank.** [`Bench::reference`] is the reference bank of the
//! ngspice cross-check ([`crate::bank_spice`]): [`Design::new`] at the
//! 10 MHz pick, [`QModel::Equal`], trimmed for the [`C_REF`] data load with
//! the data stage's `τ` and no ballast. The mutants: [`Bench::half_q`]
//! (every `R_m` doubled, the trim kept) and [`Bench::zero_load`] (no data
//! load, the bank trimmed for none).
//!
//! **The decks** are the cross-check's circuit (static capacitance, BVD
//! branches, the `R`–`C` data load, the sustainer's feed-forward sine
//! currents) with every element's initial condition (`uic`): zeros for the
//! cold ring-up ([`Deck::Ringup`]), the steady state ([`start`]) for a
//! stop ([`Deck::Stop`], the sustainer off, an optional drain resistor from
//! the rail node to ground) and for a steady window ([`Deck::Steady`]).
//! The sustainer's currents reach the node through one 0 V source, whose
//! current is the sustainer's. ngspice steps at `cycle / steps` and writes
//! `samples` points per cycle (`interp`): the node and load voltages, the
//! motional capacitors' voltages, the inductors' and the load capacitor's
//! currents and the sustainer's. Every energy is a trapezoid sum over the
//! samples ([`crate::bank_burst_trace`]), exact for the bank's harmonics
//! (products up to the 18th) at 32 samples per cycle; a drain deck's own
//! loss and the data load's are integrated in the deck at ngspice's steps
//! (`v(ed)`, `v(el)`, pJ), since the node's first discharge into the drain
//! is faster than any sample grid.
//!
//! **The bound** ([`Bound`]) is `apps_tank`'s for one rail: the stored
//! energy and the motional loss per cycle of the steady state, the slowest
//! harmonic's envelope `τ`, and a burst of the stored energy plus
//! [`STARTUP_TAUS`] `τ` of full-amplitude loss.

use crate::bank::{C_REF, Design, Load, PICKS, QModel};
use crate::bank_lock::SUSTAINER;
use crate::bank_sim::start;
use crate::bank_trace::Stage;
use std::fmt::Write as _;

/// The burst's ring-up, slowest-harmonic envelope time constants [I]
/// (`e^-5`: within 0.7 % of full swing); `recant_engine::apps_tank` takes
/// its bound from here.
pub const STARTUP_TAUS: f64 = 5.0;

/// ngspice's time steps per cycle (the step-halving check is in the live
/// tests).
pub const STEPS: usize = 2048;

/// Samples per cycle of the long decks.
pub const SAMPLES: usize = 32;

/// A bank and the data load it drives.
#[derive(Debug, Clone, PartialEq)]
pub struct Bench {
    /// The bank.
    pub d: Design,
    /// The data load (`c = 0`: none).
    pub load: Load,
}

impl Bench {
    /// The #18 reference bank (module notes).
    pub fn reference() -> Result<Bench, String> {
        Bench::of(QModel::Equal)
    }

    /// The reference bank with Q model `qm` (its split optimized for it).
    pub fn of(qm: QModel) -> Result<Bench, String> {
        let tau = Stage::of_data()?.tau;
        let load = Load { c: C_REF, tau };
        let none = Load { c: 0.0, tau };
        Ok(Bench {
            d: Design::new(PICKS[0], (load, none), qm),
            load,
        })
    }

    /// The same bank with no data load: the load gone from the circuit and
    /// from the sustainer's model of the node, the trim kept.
    pub fn zero_load(&self) -> Bench {
        let mut b = self.clone();
        b.load.c = 0.0;
        b.d.trim.0.c = 0.0;
        b
    }

    /// The same bank at half the Q: every motional resistance doubled,
    /// the trim kept.
    pub fn half_q(&self) -> Bench {
        let mut b = self.clone();
        b.d.res.iter_mut().for_each(|r| r.rm *= 2.0);
        b
    }

    /// The DC energy of the steady state (`vdd/2` on every capacitor), J.
    pub fn dc_stored(&self) -> f64 {
        let c = self.d.c0() + self.load.c + self.d.res.iter().map(|r| r.cm).sum::<f64>();
        0.5 * c * (self.d.pick.vdd / 2.0).powi(2)
    }
}

/// `apps_tank`'s burst bound for one rail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bound {
    /// Stored energy of the steady state (time average), J.
    pub stored: f64,
    /// Motional loss per cycle, J.
    pub loss_per_cycle: f64,
    /// The slowest harmonic's envelope time constant, cycles.
    pub tau: f64,
    /// The ring-up, cycles ([`STARTUP_TAUS`] `τ`).
    pub startup: f64,
    /// The burst's overhead: stored plus the ring-up's loss, J.
    pub burst: f64,
    /// Idle cycles past which a burst costs less than ringing on.
    pub breakeven: f64,
}

impl Bound {
    /// The bound of bank `d`.
    pub fn of(d: &Design) -> Bound {
        let steady = d.steady();
        let stored = steady.iter().map(|h| h.stored).sum::<f64>();
        let loss_per_cycle = d.loss_per_cycle();
        let tau = steady.iter().map(|h| d.tau_cycles(h)).fold(0.0, f64::max);
        let startup = STARTUP_TAUS * tau;
        let burst = stored + startup * loss_per_cycle;
        Bound {
            stored,
            loss_per_cycle,
            tau,
            startup,
            burst,
            breakeven: burst / loss_per_cycle,
        }
    }
}

/// A transient's length and resolution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// Cycles.
    pub cycles: usize,
    /// ngspice's steps per cycle.
    pub steps: usize,
    /// Samples written per cycle.
    pub samples: usize,
}

impl Run {
    /// `cycles` at [`STEPS`] and [`SAMPLES`].
    pub fn of(cycles: usize) -> Run {
        Run {
            cycles,
            steps: STEPS,
            samples: SAMPLES,
        }
    }
}

/// A deck of the bank (module notes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deck {
    /// The cold ring-up: every element at 0, the sustainer's currents
    /// times the drive (1: the feed-forward; 0: none).
    Ringup(f64),
    /// The stop from the steady state: the sustainer off, a drain resistor
    /// (Ω) from the node to ground or none.
    Stop(Option<f64>),
    /// The steady window: from the steady state, the sustainer on.
    Steady,
}

impl Deck {
    /// The initial state (the order of [`start`]).
    pub fn x0(self, b: &Bench) -> Vec<f64> {
        let x = start(&b.d);
        match self {
            Deck::Ringup(_) => vec![0.0; x.len()],
            Deck::Stop(_) | Deck::Steady => x,
        }
    }

    /// The sustainer's drive.
    pub fn drive(self) -> f64 {
        match self {
            Deck::Ringup(a) => a,
            Deck::Stop(_) => 0.0,
            Deck::Steady => 1.0,
        }
    }

    /// The drain resistor, Ω.
    pub fn drain(self) -> Option<f64> {
        match self {
            Deck::Stop(r) => r,
            Deck::Ringup(_) | Deck::Steady => None,
        }
    }

    /// The deck's text for bench `b` over `run`.
    pub fn text(self, b: &Bench, run: Run) -> String {
        deck(b, &self.x0(b), self.drive(), self.drain(), run)
    }
}

/// The vectors each deck writes, in order (`v(l)` and `@cl[i]` only with a
/// data load).
pub fn vectors(b: &Bench) -> Vec<String> {
    let r = b.d.res.len();
    let mut v = vec!["v(n)".to_string()];
    if b.load.c > 0.0 {
        v.push("v(l)".into());
        v.push("@cl[i]".into());
    }
    v.extend((0..r).map(|m| format!("v(b{m})")));
    v.extend((0..r).map(|m| format!("@l{m}[i]")));
    v.push("i(vsus)".into());
    v
}

/// The sustainer's current coefficients `(amplitude, phase in degrees)` of
/// `SIN` per harmonic, times `drive`.
pub fn sources(d: &Design, drive: f64) -> Vec<(usize, f64, f64)> {
    let ctl = SUSTAINER.start(d);
    d.bank
        .harmonics()
        .enumerate()
        .map(|(hk, k)| {
            let (a, b) = ctl.coefficients(hk);
            (k, drive * a.hypot(b), a.atan2(b).to_degrees())
        })
        .collect()
}

fn deck(b: &Bench, x: &[f64], drive: f64, drain: Option<f64>, run: Run) -> String {
    let d = &b.d;
    let t = 1.0 / d.pick.f;
    let n = x.len();
    let mut s = String::from(
        "* recant bank burst (#1068)\n.option reltol=1e-7 abstol=1e-16 vntol=1e-10 interp\n",
    );
    let _ = writeln!(s, "CS n 0 {:e} IC={:e}", d.c0(), x[0]);
    for (m, r) in d.res.iter().enumerate() {
        let _ = writeln!(s, "R{m} n a{m} {:e}", r.rm);
        let _ = writeln!(s, "L{m} a{m} b{m} {:e} IC={:e}", r.lm, x[1 + 2 * m]);
        let _ = writeln!(s, "CM{m} b{m} 0 {:e} IC={:e}", r.cm, x[2 + 2 * m]);
    }
    if b.load.c > 0.0 {
        let _ = writeln!(s, "RL n l {:e}", b.load.r());
        let _ = writeln!(s, "CL l 0 {:e} IC={:e}", b.load.c, x[n - 2]);
    }
    if let Some(r) = drain {
        let _ = writeln!(s, "RD n 0 {r:e}");
        let _ = writeln!(s, "BED 0 ed I={:e}*v(n)*v(n)\nCED ed 0 1 IC=0", 1e12 / r);
        if b.load.c > 0.0 {
            let g = 1e12 / b.load.r();
            let _ = writeln!(
                s,
                "BEL 0 el I={g:e}*(v(n)-v(l))*(v(n)-v(l))\nCEL el 0 1 IC=0"
            );
        }
    }
    for (k, amp, ph) in sources(d, drive) {
        let f = d.pick.f * k as f64;
        let _ = writeln!(s, "I{k} 0 sus SIN(0 {amp:e} {f:e} 0 0 {ph:e})");
    }
    s.push_str("VSUS sus n 0\n");
    let mut list = vectors(b).join(" ");
    if drain.is_some() {
        list.push_str(if b.load.c > 0.0 {
            " v(ed) v(el)"
        } else {
            " v(ed)"
        });
    }
    let _ = writeln!(s, ".save {list}");
    let h = t / run.steps as f64;
    let out = t / run.samples as f64;
    let end = run.cycles as f64 * t;
    let _ = writeln!(s, ".tran {out:e} {end:e} 0 {h:e} uic");
    let _ = writeln!(
        s,
        ".control\nset num_threads=1\nset numdgt=12\nset width=4096\nrun\nprint {list}\n.endc\n.end"
    );
    s
}
