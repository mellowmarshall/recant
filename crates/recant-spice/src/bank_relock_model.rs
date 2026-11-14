//! An envelope model of the slow loop's plant (issue #398, item 1) [model]:
//! #18's bank on one rail with #18's R–C load, one cycle at a time, to
//! choose the relock law before it runs in ngspice
//! ([`crate::bank_slow_run`]). It is not a result: every loop claim is
//! from ngspice.
//!
//! **The plant per harmonic.** At harmonic `k` only the resonator tuned
//! to `k` moves slowly; every other branch follows the node at once and
//! goes into the node's admittance `Y` (static capacitance, loads, the
//! other motional branches). The tuned branch's motional current `I`
//! obeys `L' dI/dt = V − Z I` with `L' = L_m + 1/(ω² C_m)` (the slope of
//! the branch's reactance) and the node `V = (J − I)/Y`. Over one cycle
//! `T` this is exact: `I ← a I + b J`, `a = e^{pT}`, `p = −(1/Y + Z)/L'`,
//! `b = (a − 1)/(p Y L')`. The steady state is `V = J / node_y`, as
//! [`crate::bank_cosim::Drive::locked`] assumes. The rail's mean is the
//! node's capacitance `C₀ + C_REF` charged by the drive's mean.

use crate::bank::{C_REF, Cx, Design, ORDER};
use crate::bank_cosim::Drive;
use crate::bank_relock::Law;
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{Acc, STROBES, Slow, State, strobe};
use crate::bank_slow_run::{Case, Cycle, split};
use std::f64::consts::PI;

/// One harmonic's per-cycle plant: `I ← a I + b J`, `V = (J − I) / y`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mode {
    /// The harmonic.
    pub k: usize,
    /// The tuned branch's decay and turn per cycle.
    pub a: Cx,
    /// The drive's share per cycle, A per A.
    pub b: Cx,
    /// The node's admittance without the tuned branch, S.
    pub y: Cx,
}

/// The plant of case `c` (stage time `tau`) on the trimmed bank `d`.
pub fn modes(d: &Design, tau: f64, c: &Case) -> Vec<Mode> {
    let plant = d.shifted(c.drift_ppm);
    let rest = split(tau, c.offset).rest;
    let t = 1.0 / d.pick.f;
    plant
        .bank
        .harmonics()
        .map(|k| {
            let w = plant.w(k);
            let n = plant
                .res
                .iter()
                .position(|r| r.k == k)
                .expect("a resonator per harmonic");
            let r = plant.res[n];
            let mut y = Cx::new(0.0, w * plant.c0()) + rest.y(w);
            for (m, o) in plant.res.iter().enumerate() {
                if m != n {
                    y = y + Cx::new(1.0, 0.0) / o.z(w);
                }
            }
            let lp = r.lm + 1.0 / (w * w * r.cm);
            let p = (Cx::new(1.0, 0.0) / y + r.z(w)).scale(-1.0 / lp);
            let a = Cx::polar((p.re * t).exp(), p.im * t);
            let b = (a - Cx::new(1.0, 0.0)) / (p * y).scale(lp);
            Mode { k, a, b, y }
        })
        .collect()
}

/// The envelope time of each mode, cycles (`−1/ln|a|`).
pub fn env_cycles(m: &[Mode]) -> Vec<f64> {
    m.iter().map(|x| -1.0 / x.a.abs().ln()).collect()
}

/// The node's change `M` cycles after a unit step of mode `x`'s drive,
/// V per A (the node's capacitance at once, the tuned branch through its
/// envelope).
pub fn response(x: &Mode, m: usize) -> Cx {
    let one = Cx::new(1.0, 0.0);
    let mut am = one;
    for _ in 0..m {
        am = am * x.a;
    }
    let i = x.b * (one - am) / (one - x.a);
    (one - i) / x.y
}

/// The steady node phasor of each mode under drive `j`.
pub fn steady(m: &[Mode], j: &Drive) -> Vec<Cx> {
    m.iter()
        .zip(&j.j)
        .map(|(x, j)| {
            let i = x.b * *j / (Cx::new(1.0, 0.0) - x.a);
            (*j - i) / x.y
        })
        .collect()
}

/// The mean of the target wave, V.
pub fn target_mean(d: &Design) -> f64 {
    (0..256)
        .map(|n| d.target_at(2.0 * PI * n as f64 / 256.0))
        .sum::<f64>()
        / 256.0
}

/// The loop `s` under `law` on case `c` in the model, `cycles` cycles,
/// noise seed `seed`, with the hold schedule `hold`: the cycles as [`crate::bank_slow_run::run`] gives
/// them (the even harmonics 0), the plant starting on the target.
pub fn run(
    d: &Design,
    tau: f64,
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
) -> Vec<Cycle> {
    let m = modes(d, tau, c);
    let start = law.start(d, tau, c);
    let steps = law.steps(s, d, tau, c);
    let mut st = State::new(&start);
    let mut drive = start;
    let mut acc = Acc::default();
    let mut sched = Stepper::new(*hold);
    // on the target: each tuned branch at the target node's current
    let plant = d.shifted(c.drift_ppm);
    let mut i: Vec<Cx> = m
        .iter()
        .map(|x| {
            let r = plant.res.iter().find(|r| r.k == x.k).expect("tuned");
            d.target(x.k) / r.z(plant.w(x.k))
        })
        .collect();
    let mean = target_mean(d);
    let mut v0 = mean;
    let cn = d.c0() + C_REF;
    let mut out = Vec::with_capacity(cycles);
    for n in 0..cycles {
        let mut v = vec![Cx::default(); ORDER + 1];
        for (q, x) in m.iter().enumerate() {
            let j = drive.j[q];
            let before = (j - i[q]) / x.y;
            i[q] = x.a * i[q] + x.b * j;
            let after = (j - i[q]) / x.y;
            v[x.k] = (before + after).scale(0.5);
        }
        let before = v0;
        v0 += drive.dc / (cn * d.pick.f);
        v[0] = Cx::new(0.5 * (before + v0), 0.0);
        let at = |th: f64| -> f64 {
            v[0].re
                + d.bank
                    .harmonics()
                    .map(|k| (v[k] * Cx::polar(1.0, k as f64 * th)).re)
                    .sum::<f64>()
        };
        let band = (0..64)
            .map(|q| 2.0 * PI * q as f64 / 64.0)
            .map(|th| (at(th) - d.target_at(th)).abs())
            .fold(0.0, f64::max)
            / d.pick.vdd;
        let strobed: Vec<f64> = (0..STROBES).map(|j| at(strobe(n, j))).collect();
        for (j, x) in strobed.iter().enumerate() {
            let dec = s.decide(d, seed, n, j, *x);
            s.count(d, &mut acc, n, j, dec);
        }
        if (n + 1) % s.m == 0 {
            drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &steps));
            acc = Acc::default();
        }
        out.push(Cycle { v, band, strobed });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{Load, PICKS, QModel};
    use crate::bank_slow_run::{CASES, needed, nominal};

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn the_modes_hold_the_target_at_the_locked_drive() {
        // the model's steady state under Drive::locked is the target, on
        // the nominal and on the drifted plant
        let d = design();
        for c in &CASES {
            let m = modes(&d, 1e-11, c);
            let v = steady(&m, &needed(&d, 1e-11, c));
            for (x, v) in m.iter().zip(v) {
                let e = (v - d.target(x.k)).abs() / d.target(x.k).abs();
                assert!(e < 1e-9, "{} k={}: {e}", c.name, x.k);
            }
        }
        // the nominal drive on the drifted plant turns the 9th
        let m = modes(&d, 1e-11, &CASES[2]);
        let v = steady(&m, &nominal(&d, 1e-11));
        let r = v[4] / d.target(9);
        assert!(r.arg().to_degrees().abs() > 30.0, "{r:?}");
    }

    #[test]
    fn the_envelope_times_are_the_banks() {
        // −1/ln|a| against Design::tau_cycles (2W/P) within 10%: 0.3% (the
        // 9th) to 9% (the 1st) short, as the mode leaves out the node's own
        // stored energy
        let d = design();
        let m = modes(&d, 1e-11, &CASES[1]);
        let nom = modes(
            &d,
            1e-11,
            &crate::bank_slow_run::Case {
                offset: 0.0,
                drift_ppm: 0.0,
                name: "",
            },
        );
        for ((x, h), t) in nom.iter().zip(d.steady()).zip(env_cycles(&nom)) {
            let want = d.tau_cycles(&h);
            assert!((t / want - 1.0).abs() < 0.1, "k={}: {t} {want}", x.k);
        }
        assert_eq!(m.len(), nom.len());
    }

    #[test]
    fn in_the_model_the_turned_law_stays_locked_where_383s_leaves() {
        // −286 ppm, reading 25% high, seed 0, 4096 cycles at M = 32: #383's
        // law (steps 0.1 of the derived margin, p 2) first locks and
        // leaves again; the turned law (0.05, p 1.5, turned and sized at
        // the reading) stays (ngspice: tests/bank_relock_turned.rs)
        // The claim as made is on #383's LVT margins; issue #506: on the
        // pick's own margins the turned law leaves them again too.
        use crate::bank_margins::{self as ms, Device};
        use crate::bank_relock::{PLAIN, READING_ERROR, tail};
        use crate::bank_slow::SLOW;
        let d = design();
        let c = CASES[2];
        let on = |s: &Slow, law: &Law, dev: &Device| {
            let cy = run(&d, 1e-11, &c, (s, law, &Schedule::None), (4096, 0));
            tail(&d, &cy, s.m, dev).lock
        };
        let lock = |s: &Slow, law: &Law| on(s, law, &ms::LVT_070);
        let old = Law {
            scaled: true,
            ff: Some(READING_ERROR),
            ..PLAIN
        };
        let (f, out, _) = lock(&SLOW, &old).expect("a first lock");
        assert!(f > 500 && out > 50, "{f} {out}");
        let new = Law {
            turn: true,
            env: true,
            ..old
        };
        let s = Slow {
            step: 0.05,
            p: 1.5,
            ..SLOW
        };
        let (f, out, _) = lock(&s, &new).expect("a first lock");
        assert!(f < 3000 && out == 0, "{f} {out}");
        // issue #517: on the pick's steady margins it locks and stays too
        // (cycle 1963; #506's end-effect margins: it left again, > 500)
        let (f, out, _) = on(&s, &new, ms::of_design(&d)).expect("a first lock");
        assert!(f < 3000 && out == 0, "{f} {out}");
    }

    #[test]
    fn in_the_model_the_state_driven_hold_starts_after_the_lock() {
        // −286 ppm, reading 25% low, seed 0, 6144 cycles at M = 32 (the
        // turned law): the hold's first update comes after the first lock
        // of the derived margins, and the last 1024 cycles are within the
        // joint budget for more cycles than with no hold (ngspice:
        // tests/bank_relock_turned.rs)
        // The claim as made is on #383's LVT margins and share; issue #517:
        // it holds on the pick's steady device too.
        use crate::bank_margins::{self as ms, Device};
        use crate::bank_relock::{READING_ERROR, tail};
        use crate::bank_settle::SETTLE;
        use crate::bank_slow::SLOW;
        let d = design();
        let c = CASES[2];
        let law = Law {
            scaled: true,
            ff: Some(-READING_ERROR),
            turn: true,
            env: true,
        };
        let s = Slow {
            step: 0.05,
            p: 1.5,
            ..SLOW
        };
        let go = |h: &Schedule| run(&d, 1e-11, &c, (&s, &law, h), (6144, 0));
        let free = go(&Schedule::None);
        let hold = go(&Schedule::State(SETTLE));
        let at = |c: &[Cycle], dev: &Device| tail(&d, c, s.m, dev);
        let (first, _, _) = at(&free, &ms::LVT_070).lock.expect("a first lock");
        // the hold's first update: where the two runs part
        let part = free
            .iter()
            .zip(&hold)
            .position(|(a, b)| a != b)
            .expect("the hold starts");
        assert!(part > first, "{part} {first}");
        let n = |c: &[Cycle], dev: &Device| at(c, dev).within;
        let lvt = (n(&hold, &ms::LVT_070), n(&free, &ms::LVT_070));
        assert!(lvt.0 > lvt.1 + 200, "{lvt:?}");
        // issue #517: on the pick's steady device the hold keeps 817 of
        // the last 1024 cycles within the joint budget, no hold 141 (#506's
        // end-effect device: 0 and 0)
        let mine = ms::of_design(&d);
        assert_eq!((n(&hold, mine), n(&free, mine)), (817, 141));
    }
}
