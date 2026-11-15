//! Drift relock for the slow loop (issue #383, item 2; the loop:
//! [`crate::bank_slow`], its runs: [`crate::bank_slow_run`]). With #370's
//! law, −286 ppm did not relock in 8192 cycles at M = 32, for any seed:
//! every harmonic's integral step is a tenth of #18's 2% of that
//! harmonic, and the 9th's drive needs 122–232 such steps.
//!
//! **A bounded larger step** ([`Law::scaled`]): each harmonic's step is
//! [`crate::bank_slow::Slow::step`] of its own derived margin
//! ([`STEPS`]: #383's margins on #269's bench), not of #18's 2%. The bound is that
//! margin: the 9th's step is 10 times #370's, the 7th's 4.95 times, the
//! 5th's 2.1 times; the 1st's and the 3rd's do not change.
//!
//! **A drift feed-forward** ([`Law::ff`]): a temperature reading gives the
//! drift, with an error (a fraction of the drift); the loop's integral
//! drive starts at the drive that holds the plant at that reading
//! ([`crate::bank_slow_run::needed`], a table of the trimmed design [I]),
//! and the loop relocks only the reading's error. The reading cannot see a
//! trim offset, so the feed-forward's plant has none.
//!
//! **In ngspice** (`tests/bank_relock.rs`, 3 seeds, readings 25% high and
//! low, 2048 cycles): both together first lock −143 ppm at M = 32 at
//! cycles 442–720 (#370: 7873–8161 to its last cycle out), but 5 of the 6
//! runs leave the derived margins again for 44–131 cycles after it (the
//! 9th up to 26.8% against its 20%); −286 ppm first locks at 1120–1281
//! and leaves for 17–212 cycles. At M = 128 nothing locks, and the larger
//! step leaves a limit cycle even on the trim offset (the 9th at 17–24%).
//! The law trades the 9th's phase error for amplitude error. Idealized
//! [I]: [`needed`] is the exact inverse of the plant model that builds the
//! deck, the reading's error is one error common to every resonator, the
//! drift is a step and the feed-forward acts at once.
//!
//! **#398: a turned step** ([`Law::turn`], [`Law::env`]; the steps:
//! [`Law::steps`]). At the reading, each harmonic's plant answers a drive
//! step over `M` cycles turned by some degrees (the 9th 18.0–29.5° at
//! M = 32 and 21–61° at M = 128 for #18's drifts, the envelope model
//! [`crate::bank_relock_model`] [model], no error bar); the sign-LMS counters assume no
//! turn. Each step is turned back by that phase, and sized so that it
//! moves its harmonic by [`crate::bank_slow::Slow::step`] of its derived
//! margin over `M` cycles of that response (the 9th's envelope time, 117
//! cycles [model], is longer than M = 32 and about M = 128). With steps
//! of 0.05 of the margin and a proportional step of 1.5, in ngspice
//! (`tests/bank_relock_turned.rs`, M = 32, 4096 cycles, 3 seeds per case):
//! −286 ppm first locks at cycles 1850–2231 and −143 ppm at 864–1093, and
//! no run leaves the derived margins after its first lock; the trim
//! offset's last cycle out is 198–205. At M = 128, a step (0.1) that holds
//! the trim offset (first lock 2473–2994) does not relock either drift in
//! 4096 cycles: the 1st's and the 3rd's envelopes (943 and 294 cycles
//! [model]) need more than 32 updates at that step. The law holds every harmonic at
//! 0.3–0.6 of its derived margin, not within #383's joint budget
//! (`0.15`, now [`share`]): the sign-LMS dither is about `(1 + p)` steps. A hold
//! schedule ([`Hold`]) acquires with the law's step and then holds with a
//! smaller one: from cycle 3072 [I] (chosen after these runs' first locks)
//! at a quarter of it, the loop is within the joint budget for 833–1024 of
//! the last 1024 cycles of 6144 (12 runs), fully in 8 of them; the others
//! leave it for up to 120 cycles in a row (the 9th's, the 7th's and the
//! 5th's amplitude).
//!
//! **#506: the counts above are on #383's `LVT` margins and share.** On
//! the `10 MHz` pick's own device ([`crate::bank_margins::SRAM_070`]) every
//! turned-law run leaves the margins again after its first lock, and no
//! guarded run stays within the joint budget (`tests/bank_relock_turned.rs`).
//!
//! **#426: M = 32 is the pick.** At M = 128, no law of the turned law
//! with a state-driven hold ([`crate::bank_settle`]; acquiring steps
//! 0.1–0.4, 148 laws) relocks every drift run in 4096 cycles in the
//! envelope model [model]: the best leaves 13 of 30 runs never locked
//! (`tests/bank_relock_sweep.rs`). M = 128 would save only 1.9–3.8 fJ
//! per phase per cycle [I]. The fixed hold above is replaced by one that
//! starts from the counters' own signs ([`crate::bank_settle::SETTLE`]).

use crate::bank::{Cx, Design};
use crate::bank_cosim::{self as bc, Drive};
use crate::bank_lock::AMP_MARGIN;
use crate::bank_margins::{self as ms, Set};
use crate::bank_relock_model as model;
use crate::bank_slow::Slow;
use crate::bank_slow_run::{Case, Cycle, needed, nominal};

/// How the loop steps and where it starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Law {
    /// Each harmonic's step a fraction of its derived margin (else of
    /// #18's 2%).
    pub scaled: bool,
    /// A drift feed-forward with the temperature reading's error, fraction
    /// of the drift (none: the loop starts at the nominal drive).
    pub ff: Option<f64>,
    /// Each harmonic's step turned by the plant's phase at the reading
    /// (#398; with no feed-forward, at the nominal plant).
    pub turn: bool,
    /// Each harmonic's step sized from the plant's response over `M`
    /// cycles at the reading, through its envelope time (#398), not from
    /// `M` cycles of envelope growth.
    pub env: bool,
}

/// #370's law: #18's 2% steps, no feed-forward.
pub const PLAIN: Law = Law {
    scaled: false,
    ff: None,
    turn: false,
    env: false,
};

/// The temperature reading's error in the runs, fraction of the drift
/// (both signs) [I].
pub const READING_ERROR: f64 = 0.25;

impl Law {
    /// The drive steps of loop `s` on `d` under this law: the mean's, then
    /// per harmonic (bank order).
    pub fn deltas(&self, s: &Slow, d: &Design) -> (f64, Vec<f64>) {
        let (dc, h) = s.deltas(d);
        if !self.scaled {
            return (dc, h);
        }
        let h = d
            .bank
            .harmonics()
            .zip(h)
            .map(|(k, x)| x * ms::margin_in(&STEPS, k).0 / AMP_MARGIN)
            .collect();
        (dc, h)
    }

    /// The case the loop's law reads: the reading's drift (none without
    /// a feed-forward), no trim offset.
    pub fn read(&self, c: &Case) -> Case {
        Case {
            offset: 0.0,
            drift_ppm: self.ff.map_or(0.0, |e| c.drift_ppm * (1.0 + e)),
            ..*c
        }
    }

    /// The drive steps of loop `s` on `d` (stage time `tau`) on case `c`:
    /// the mean's, then per harmonic as a complex factor of the counters'
    /// signs. Turned ([`Law::turn`]): by minus the phase of the plant's
    /// `M`-cycle response at the reading ([`crate::bank_relock_model`]
    /// [model], the same table as [`needed`] [I]). Sized from the
    /// envelope ([`Law::env`]): the step moves the harmonic by
    /// [`Slow::step`] of its margin over `M` cycles of that response.
    pub fn steps(&self, s: &Slow, d: &Design, tau: f64, c: &Case) -> (f64, Vec<Cx>) {
        let (dc, h) = self.deltas(s, d);
        let read = model::modes(d, tau, &self.read(c));
        let h = h
            .iter()
            .zip(&read)
            .map(|(x, m)| {
                let g = model::response(m, s.m);
                let size = if self.env {
                    let a = if self.scaled {
                        ms::margin_in(&STEPS, m.k).0
                    } else {
                        AMP_MARGIN
                    };
                    s.step * a * d.target(m.k).abs() / g.abs()
                } else {
                    *x
                };
                let turn = if self.turn {
                    Cx::new(g.re, -g.im).scale(1.0 / g.abs())
                } else {
                    Cx::new(1.0, 0.0)
                };
                turn.scale(size)
            })
            .collect();
        (dc, h)
    }

    /// The loop's first drive on case `c` (stage time `tau`): the nominal
    /// drive, or the drive that holds the plant at the reading's drift.
    pub fn start(&self, d: &Design, tau: f64, c: &Case) -> Drive {
        match self.ff {
            None => nominal(d, tau),
            Some(_) => needed(d, tau, &self.read(c)),
        }
    }
}

/// A hold schedule (#398, item 2): every update that ends cycle `after`
/// or later (the reading's change at cycle 0) steps by `scale` of the
/// law's. The loop acquires with the law's step and holds with a smaller
/// one: the sign-LMS dither is about `(1 + p)` steps, so the law's 0.05 of
/// each margin cannot hold 0.15 of it. The schedule is fixed [I]: the loop
/// does not know when it is locked. With `after` 3072 at M = 32, the
/// updates fall at cycles 3071 and 3103, so the first held update ends
/// cycle 3103 (and `>` for `>=` changes no run of
/// `tests/bank_relock_turned.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    /// The last cycle at the acquiring step.
    pub after: usize,
    /// The holding step, fraction of the law's.
    pub scale: f64,
}

impl Hold {
    /// The steps `x` for the update that ends cycle `n` under `hold`.
    pub fn at(hold: Option<&Hold>, n: usize, x: &(f64, Vec<Cx>)) -> (f64, Vec<Cx>) {
        match hold {
            Some(h) if n >= h.after => (
                x.0 * h.scale,
                x.1.iter().map(|v| v.scale(h.scale)).collect(),
            ),
            _ => x.clone(),
        }
    }
}

/// The loop's step scale per harmonic ([`Law::scaled`]: each step a
/// fraction of these amplitudes): #383's margins on #269's `LVT 0.70 V`
/// bench on the old window ([`crate::bank_margin::END_EFFECT`], issue
/// #520). Issue #506: a design constant of the loop, kept so that its
/// stored runs replay; not the margins the loop is judged by
/// ([`crate::bank_margins::of_design`]).
pub const STEPS: Set = crate::bank_margin::END_EFFECT;

/// The joint share of design `d`'s device (issue #506; #383's `0.15` on
/// #269's bench): of every derived margin at once, at most the 3rd's `2°`
/// cost on the pick's own bench for every sign pattern
/// ([`crate::bank_margin::Error::Joint`]).
pub fn share(d: &Design) -> f64 {
    ms::of_design(d).joint
}

/// The lock criterion of #398 (item 2): cycle `y` within `share` of every
/// derived margin (the 3rd to the 9th) at once, the 1st within #18's 2% /
/// 2° and the wave within #18's 1.1% (the joint budget was measured on the
/// 3rd to the 9th only).
pub fn joint(d: &Design, y: &Cycle, share: f64) -> bool {
    joint_by(d, y, [share; 4])
}

/// [`joint`] with a share per derived margin (the 3rd, 5th, 7th and 9th,
/// the order of the pick's margins, [`crate::bank_margins::of_design`];
/// issue #453).
pub fn joint_by(d: &Design, y: &Cycle, shares: [f64; 4]) -> bool {
    joint_on(d, y, &ms::of_design(d).set, shares)
}

/// [`joint_by`] on the margin set `set` (issue #506: #383's `LVT` set
/// where a record of a choice made on it is kept). With every share 1, it
/// is [`crate::bank_slow_run::locked`] on `set`.
pub fn joint_on(d: &Design, y: &Cycle, set: &Set, shares: [f64; 4]) -> bool {
    use crate::bank_lock::{PHASE_MARGIN_DEG, WAVE_MARGIN};
    y.band <= WAVE_MARGIN
        && bc::errors(d, &y.v).iter().all(|x| {
            let (a, p) = if x.0 == 1 {
                (AMP_MARGIN, PHASE_MARGIN_DEG)
            } else {
                let (a, p) = ms::margin_in(set, x.0);
                let share = shares[(x.0 - 3) / 2];
                (share * a, share * p)
            };
            x.1.abs() <= a && x.2.abs() <= p
        })
}

/// One run's judgment on device `dev` (issue #506; #426's sweeps and
/// `tests/bank_relock_turned.rs`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tail {
    /// The first lock of `dev`'s margins ([`held`]).
    pub lock: Option<(usize, usize, Option<usize>)>,
    /// The cycles within `dev`'s joint budget over the last 1024.
    pub within: usize,
    /// The longest run of cycles out of it over the last 1024.
    pub longest: usize,
    /// The cycles out of it over the last 1024 by the harmonic (bank
    /// order, the 3rd to the 9th; the 1st's slot counts none) whose
    /// amplitude or phase is out.
    pub by_harmonic: [usize; 5],
}

/// The judgment of the cycles `cy` of a loop at `m` cycles per update on
/// device `dev`: its margins and its joint share.
pub fn tail(d: &Design, cy: &[Cycle], m: usize, dev: &ms::Device) -> Tail {
    let ok: Vec<bool> = cy
        .iter()
        .map(|y| joint_on(d, y, &dev.set, [1.0; 4]))
        .collect();
    let end = &cy[cy.len().saturating_sub(1024)..];
    let jt: Vec<bool> = end
        .iter()
        .map(|y| joint_on(d, y, &dev.set, [dev.joint; 4]))
        .collect();
    let mut by_harmonic = [0; 5];
    for y in end {
        for (q, e) in bc::errors(d, &y.v).iter().enumerate() {
            let (a, p) = ms::margin_in(&dev.set, e.0);
            by_harmonic[q] +=
                usize::from(e.0 > 1 && (e.1.abs() > dev.joint * a || e.2.abs() > dev.joint * p));
        }
    }
    Tail {
        lock: held(&ok, m),
        within: jt.iter().filter(|x| **x).count(),
        longest: jt.split(|x| *x).map(<[bool]>::len).max().unwrap_or(0),
        by_harmonic,
    }
}

/// The first cycle from which every cycle of `c` is within the margin set
/// `set` ([`crate::bank_slow_run::relock`] on `set`; `None`: the last is
/// not). Issue #506: the older tests' records name #383's `LVT` set.
pub fn relock_on(d: &Design, c: &[Cycle], set: &Set) -> Option<usize> {
    match c.iter().rposition(|y| !joint_on(d, y, set, [1.0; 4])) {
        None => Some(0),
        Some(n) if n + 1 < c.len() => Some(n + 1),
        Some(_) => None,
    }
}

/// The first lock of a run whose cycles are in (`ok`): the first cycle
/// from which `m` cycles in a row are in; after it, the cycles out and
/// the last cycle out.
pub fn held(ok: &[bool], m: usize) -> Option<(usize, usize, Option<usize>)> {
    let first = (0..=ok.len().checked_sub(m)?).find(|&n| ok[n..n + m].iter().all(|x| *x))?;
    let out = ok[first..].iter().filter(|x| !**x).count();
    let last = (first..ok.len()).rev().find(|&n| !ok[n]);
    Some((first, out, last))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Load, PICKS, QModel};
    use crate::bank_slow::SLOW;
    use crate::bank_slow_run::CASES;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn the_scaled_step_is_a_tenth_of_each_derived_margin() {
        let d = design();
        let (dc0, h0) = PLAIN.deltas(&SLOW, &d);
        let law = Law {
            scaled: true,
            ..PLAIN
        };
        let (dc, h) = law.deltas(&SLOW, &d);
        assert_eq!(dc, dc0);
        // by hand: the derived amplitude margins over #18's 2%
        let want = [(1, 1.0), (3, 1.0), (5, 2.1), (7, 4.95), (9, 10.0)];
        for ((k, (a, b)), w) in d.bank.harmonics().zip(h.iter().zip(&h0)).zip(want) {
            assert_eq!(k, w.0);
            assert!((a / b - w.1).abs() < 1e-12, "k={k}: {}", a / b);
        }
    }

    #[test]
    fn a_share_per_margin_is_the_joint_budget_by_harmonic() {
        // the target with the 9th's amplitude at 1.2 shares of its margin:
        // out of the joint budget at the share, in it with the 9th at 1.5
        // shares; the 7th's phase likewise needs the 7th's share
        let d = design();
        let mut v = vec![Cx::default(); crate::bank::ORDER + 1];
        for k in d.bank.harmonics() {
            v[k] = d.target(k);
        }
        let y = |v: Vec<Cx>| Cycle {
            v,
            band: 0.0,
            strobed: Vec::new(),
        };
        // the pick's own margins and share (issue #506)
        let m = |k: usize| ms::margin_in(&ms::of_design(&d).set, k);
        let j = share(&d);
        let (lo, hi) = (j, 1.5 * j);
        let mut a = v.clone();
        a[9] = a[9].scale(1.0 + 1.2 * j * m(9).0);
        let on = y(v.clone());
        assert!(joint(&d, &on, j) && joint_by(&d, &on, [j; 4]));
        assert!(!joint(&d, &y(a.clone()), j));
        assert!(joint_by(&d, &y(a.clone()), [lo, lo, lo, hi]));
        assert!(!joint_by(&d, &y(a), [lo, lo, hi, lo]));
        let mut p = v.clone();
        p[7] = p[7] * Cx::polar(1.0, (1.2 * j * m(7).1).to_radians());
        assert!(!joint_by(&d, &y(p.clone()), [lo, lo, lo, hi]));
        assert!(joint_by(&d, &y(p.clone()), [lo, lo, hi, lo]));
        // the 3rd's share is the first
        let mut t = v;
        t[3] = t[3].scale(1.0 + 1.2 * j * m(3).0);
        assert!(joint_by(&d, &y(t.clone()), [hi, lo, lo, lo]));
        assert!(!joint_by(&d, &y(t), [lo, hi, hi, hi]));
    }

    #[test]
    fn a_runs_tail_is_judged_on_the_device_given() {
        use crate::bank::ORDER;
        let d = design();
        let on = Cycle {
            v: (0..=ORDER)
                .map(|k| {
                    if k % 2 == 1 {
                        d.target(k)
                    } else {
                        Cx::default()
                    }
                })
                .collect(),
            band: 0.0,
            strobed: vec![],
        };
        // the device given: #506's end-effect set (its 9th at 12.6 % and the
        // 0.05 share, tighter than LVT's 20 % at 0.15)
        let dev = &ms::END_EFFECT[0];
        // the 9th's amplitude just out of the device's joint budget, inside
        // its margin
        let mut out = on.clone();
        out.v[9] = out.v[9].scale(1.0 + 1.01 * dev.joint * ms::margin_in(&dev.set, 9).0);
        let mut cy = vec![on.clone(); 1100];
        cy[1050..1060].fill(out.clone());
        cy[1070..1073].fill(out);
        // the 1st harmonic 0.5 % off: within #18's 2 %, so no exit, and the
        // 1st's slot counts none
        cy[1090].v[1] = cy[1090].v[1].scale(1.005);
        let t = tail(&d, &cy, 32, dev);
        assert_eq!(t.lock, Some((0, 0, None)));
        assert_eq!((t.within, t.longest), (1011, 10));
        assert_eq!(t.by_harmonic, [0, 0, 0, 0, 13]);
        // the first 76 cycles out of the margins: the lock comes after
        let mut far = on.clone();
        far.v[3] = far.v[3].scale(1.0 + 1.01 * ms::margin_in(&dev.set, 3).0);
        cy[..76].fill(far);
        assert_eq!(tail(&d, &cy, 32, dev).lock, Some((76, 0, None)));
        // #383's LVT judgment of the same cycles: wider margins (the 3rd's
        // 2 %, the 9th's 20 % at 0.15), so no exit at all
        let lvt = tail(&d, &cy, 32, &ms::LVT_070);
        assert_eq!((lvt.lock, lvt.within), (Some((0, 0, None)), 1024));
    }

    #[test]
    fn the_feed_forward_starts_at_the_readings_drive() {
        let d = design();
        let tau = 1e-11;
        let c = CASES[2];
        assert_eq!(PLAIN.start(&d, tau, &c), nominal(&d, tau));
        // an exact reading starts at the case's own drive
        let exact = Law {
            ff: Some(0.0),
            ..PLAIN
        };
        assert_eq!(exact.start(&d, tau, &c), needed(&d, tau, &c));
        // a reading 25% high: the drive of 1.25 times the drift; the 9th's
        // drive moves about 1.25 times as far from the nominal (1.22: at
        // one bandwidth of detuning the drive is not quite linear in it)
        let high = Law {
            ff: Some(READING_ERROR),
            ..PLAIN
        }
        .start(&d, tau, &c);
        let (n, w) = (nominal(&d, tau), needed(&d, tau, &c));
        let i = d.bank.harmonics().position(|k| k == 9).unwrap();
        let r = (high.j[i] - n.j[i]).abs() / (w.j[i] - n.j[i]).abs();
        assert!((1.15..1.3).contains(&r), "{r}");
        // a reading 25% low: the drive of 0.75 times the drift, less far
        // from the nominal than the case's own drive
        let low = Law {
            ff: Some(-READING_ERROR),
            ..PLAIN
        }
        .start(&d, tau, &c);
        let read = Case {
            drift_ppm: 0.75 * c.drift_ppm,
            ..c
        };
        assert_eq!(low, needed(&d, tau, &read));
        let r = (low.j[i] - n.j[i]).abs() / (w.j[i] - n.j[i]).abs();
        assert!((0.7..0.8).contains(&r), "{r}");
        // a trim offset is not read: no drift, the nominal plant's drive
        let trim = exact.start(&d, tau, &CASES[0]);
        assert_eq!(trim, nominal(&d, tau));
    }

    #[test]
    fn the_turned_step_cancels_the_plants_phase_at_the_reading() {
        // the step times the plant's M-cycle response at the reading is
        // real and positive (turned), and its size is the step's share of
        // the margin (env)
        let d = design();
        let tau = 1e-11;
        let s = Slow { step: 0.05, ..SLOW };
        let law = Law {
            scaled: true,
            ff: Some(READING_ERROR),
            turn: true,
            env: true,
        };
        let c = CASES[2];
        let (dc, h) = law.steps(&s, &d, tau, &c);
        assert_eq!(dc, law.deltas(&s, &d).0);
        let read = model::modes(&d, tau, &law.read(&c));
        assert_eq!(law.read(&c).drift_ppm, -286.0 * 1.25);
        for (x, m) in h.iter().zip(&read) {
            let v = *x * model::response(m, s.m);
            assert!(v.im.abs() < 1e-9 * v.abs(), "k={}: {v:?}", m.k);
            let want = 0.05 * ms::margin_in(&STEPS, m.k).0 * d.target(m.k).abs();
            assert!(
                (v.re / want - 1.0).abs() < 1e-9,
                "k={}: {} {want}",
                m.k,
                v.re
            );
        }
        // the 9th's plant is turned by tens of degrees at the reading: the
        // turn is not small
        let g9 = model::response(&read[4], s.m);
        assert!(
            g9.arg().to_degrees().abs() > 20.0,
            "{}",
            g9.arg().to_degrees()
        );
        // without turn and env the steps are #383's, real
        let old = Law {
            scaled: true,
            ff: Some(READING_ERROR),
            ..PLAIN
        };
        let (_, h0) = old.steps(&s, &d, tau, &c);
        for (a, b) in h0.iter().zip(old.deltas(&s, &d).1) {
            assert_eq!(*a, Cx::new(b, 0.0));
        }
        // no feed-forward: the law reads the nominal plant
        assert_eq!(PLAIN.read(&c).drift_ppm, 0.0);
    }

    #[test]
    fn the_joint_criterion_is_a_share_of_every_derived_margin() {
        use crate::bank::ORDER;
        let d = design();
        let on = Cycle {
            v: (0..=ORDER)
                .map(|k| {
                    if k % 2 == 1 {
                        d.target(k)
                    } else {
                        Cx::default()
                    }
                })
                .collect(),
            band: 0.0,
            strobed: vec![],
        };
        let j = share(&d);
        assert!(joint(&d, &on, j));
        // the 9th's amplitude and the 3rd's phase: the share of the pick's
        // own margins (issue #506), not #383's LVT ones
        let m = |k: usize| ms::margin_in(&ms::of_design(&d).set, k);
        let at = |k: usize, r: Cx| {
            let mut y = on.clone();
            y.v[k] = y.v[k] * r;
            y
        };
        let a9 = j * m(9).0;
        assert!(joint(&d, &at(9, Cx::new(1.0 + 0.99 * a9, 0.0)), j));
        assert!(!joint(&d, &at(9, Cx::new(1.0 + 1.01 * a9, 0.0)), j));
        assert!(crate::bank_slow_run::locked(
            &d,
            &at(9, Cx::new(1.0 + 1.01 * a9, 0.0)),
            true
        ));
        // locked: the pick's whole margin
        assert!(!crate::bank_slow_run::locked(
            &d,
            &at(9, Cx::new(1.0 + 1.01 * m(9).0, 0.0)),
            true
        ));
        let deg = |x: f64| Cx::polar(1.0, x.to_radians());
        let p3 = j * m(3).1;
        assert!(joint(&d, &at(3, deg(0.99 * p3)), j));
        assert!(!joint(&d, &at(3, deg(1.01 * p3)), j));
        // the 1st keeps #18's 2°
        assert!(joint(&d, &at(1, deg(1.9)), j));
        assert!(!joint(&d, &at(1, deg(2.1)), j));
        // the 10 MHz pick's device is SRAM 0.70 V, not #269's LVT bench
        assert_eq!(ms::of_design(&d), &ms::SRAM_070);
        assert_eq!(share(&d), 0.15);
    }

    #[test]
    fn the_hold_scales_every_step_from_its_cycle_on() {
        let x = (2.0, vec![Cx::new(1.0, -1.0), Cx::new(0.0, 4.0)]);
        let h = Hold {
            after: 64,
            scale: 0.25,
        };
        assert_eq!(Hold::at(None, 100, &x), x);
        assert_eq!(Hold::at(Some(&h), 63, &x), x);
        let y = Hold::at(Some(&h), 64, &x);
        assert_eq!(y.0, 0.5);
        assert_eq!(y.1, vec![Cx::new(0.25, -0.25), Cx::new(0.0, 1.0)]);
    }

    #[test]
    fn held_counts_from_the_first_m_cycles_in_a_row() {
        let ok = [false, true, true, false, true, true, true, false, true];
        assert_eq!(held(&ok, 3), Some((4, 1, Some(7))));
        assert_eq!(held(&ok, 2), Some((1, 2, Some(7))));
        assert_eq!(held(&ok, 4), None);
        assert_eq!(held(&[true; 5], 2), Some((0, 0, None)));
        // the last start (n = len − m) counts; a run shorter than m has none
        assert_eq!(held(&[false, true, true], 2), Some((1, 0, None)));
        assert_eq!(held(&[true], 2), None);
    }
}
