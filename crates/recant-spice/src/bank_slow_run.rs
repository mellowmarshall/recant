//! The slow loop's ngspice runs (issue #370, item 3; the loop:
//! [`crate::bank_slow`]): #18's bank on one phase's rail with #18's R–C
//! load and nothing else (the plant of a trim offset and of drift is the
//! bank and the rail's capacitance), its drive fixed for `M` cycles at a
//! time, the loop's decisions and updates made in Rust between runs.
//!
//! **Segments.** The run is cut into ngspice runs of
//! [`crate::bank_slow_segment::SEGMENT`] cycles, each started from the
//! last one's end and stored as it ends ([`crate::bank_slow_segment`]).
//!
//! **The cases** ([`CASES`]): #295's 0.06% trim offset (the rail's
//! capacitance above the trim), and #18's drifts of half and one
//! bandwidth (143 and 286 ppm, every resonance moved down).

use crate::bank::{C_REF, Cx, Design, Load, ORDER};
use crate::bank_cosim::{self as bc, Drive, Split};
use crate::bank_relock::Law;
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{Acc, Slow, State, strobe};
use crate::bank_slow_segment::{SEGMENT, segment, stored_card};
use crate::clocks::Timing;
use crate::deck::Tools;
use std::f64::consts::PI;
use std::path::Path;

/// One disturbance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    /// Label.
    pub name: &'static str,
    /// The rail's capacitance over the trim, fraction.
    pub offset: f64,
    /// Every resonance moved by, ppm.
    pub drift_ppm: f64,
}

/// The cases.
pub const CASES: [Case; 3] = [
    Case {
        name: "trim offset 0.06%",
        offset: 6e-4,
        drift_ppm: 0.0,
    },
    Case {
        name: "drift -143 ppm",
        offset: 0.0,
        drift_ppm: -143.0,
    },
    Case {
        name: "drift -286 ppm",
        offset: 0.0,
        drift_ppm: -286.0,
    },
];

/// One cycle of a run: its harmonics `0 ..= ORDER` in the phase's
/// reference and its in-band wave error (fraction of `Vdd`).
#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    /// Harmonics.
    pub v: Vec<Cx>,
    /// The in-band wave error.
    pub band: f64,
    /// The node at the cycle's strobes, V.
    pub strobed: Vec<f64>,
}

/// A run: its cycles, and the drive after each update.
#[derive(Debug, Clone)]
pub struct Looped {
    /// Per cycle from cycle 0.
    pub cycles: Vec<Cycle>,
    /// The drive of each interval (the first: the nominal plant's).
    pub drives: Vec<Drive>,
    /// The first update's end cycle with every step held (a state-driven
    /// hold, [`crate::bank_settle`]).
    pub held: Option<usize>,
}

/// The nominal rail's split: #18's R–C at `C_REF` with stage time `tau`.
pub fn split(tau: f64, offset: f64) -> Split {
    Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: C_REF * (1.0 + offset),
            tau,
        },
    }
}

/// The drive that holds the nominal plant `d` on the target.
pub fn nominal(d: &Design, tau: f64) -> Drive {
    Drive::locked(d, &split(tau, 0.0), &[Cx::default(); ORDER + 1])
}

/// The drive that holds case `c`'s plant on the target (the loop's
/// destination from [`nominal`]).
pub fn needed(d: &Design, tau: f64, c: &Case) -> Drive {
    let plant = d.shifted(c.drift_ppm);
    Drive::locked(&plant, &split(tau, c.offset), &[Cx::default(); ORDER + 1])
}

/// What a run shares: tools, temperature, the nominal design, the timing,
/// the phase and the stage time.
pub struct Plant<'a> {
    /// The tools.
    pub tools: &'a Tools,
    /// °C.
    pub temp: f64,
    /// The bank as trimmed.
    pub design: &'a Design,
    /// The timing.
    pub timing: &'a Timing,
    /// The phase.
    pub ph: usize,
    /// #18's stage time constant, s.
    pub tau: f64,
}

/// The time of strobe `j` in cycle `n` of a run (cycle 0 from time 0) on
/// phase `ph`.
pub fn strobe_time(t: &Timing, ph: usize, n: usize, j: usize) -> f64 {
    let x = (t.peak(ph) + strobe(n, j) / (2.0 * PI) * t.cycle()).rem_euclid(t.cycle());
    n as f64 * t.cycle() + x
}

/// The slow loop `s` on case `c` over `cycles` cycles (a multiple of `M`),
/// through the store `dir`; `seed` draws the comparators' noise.
pub fn run(
    p: &Plant,
    c: &Case,
    s: &Slow,
    law: &Law,
    (cycles, seed): (usize, u64),
    dir: &Path,
) -> Result<Looped, String> {
    run_held(p, c, (s, law, &Schedule::None), (cycles, seed), dir)
}

/// [`run`] with a hold schedule ([`crate::bank_relock::Hold`],
/// [`crate::bank_settle::Settle`]): the same segments as [`run`] up to the
/// first held update.
pub fn run_held(
    p: &Plant,
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
    dir: &Path,
) -> Result<Looped, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !s.m.is_multiple_of(SEGMENT) || !cycles.is_multiple_of(s.m) {
        return Err(format!("{cycles} cycles, M {}, segments {SEGMENT}", s.m));
    }
    let d = p.design;
    let start = law.start(d, p.tau, c);
    let deltas = law.steps(s, d, p.tau, c);
    let mut st = State::new(&start);
    let mut drive = start.clone();
    let mut drives = vec![start];
    let mut acc = Acc::default();
    let mut sched = Stepper::new(*hold);
    let mut state: Option<Vec<(String, f64)>> = None;
    let mut all = Vec::new();
    let card = stored_card(p)?;
    for first in (0..cycles).step_by(SEGMENT) {
        let (got, end) = segment(p, c, &drive, (first, state.as_deref()), (&card, dir))?;
        for (i, y) in got.iter().enumerate() {
            let n = first + i;
            for (j, v) in y.strobed.iter().enumerate() {
                let dec = s.decide(d, seed, n, j, *v);
                s.count(d, &mut acc, n, j, dec);
            }
            if (n + 1) % s.m == 0 {
                drive = s.update_by(&mut st, &acc, &sched.at(n, &acc, &deltas));
                drives.push(drive.clone());
                acc = Acc::default();
            }
        }
        all.extend(got);
        state = Some(end);
    }
    Ok(Looped {
        cycles: all,
        drives,
        held: sched.held,
    })
}

/// Whether cycle `y` is within #18's margins (`derived`: with the
/// harmonics' margins of the pick's device, [`crate::bank_margins::of_design`]).
pub fn locked(d: &Design, y: &Cycle, derived: bool) -> bool {
    use crate::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
    let margin = |k: usize| {
        if derived {
            crate::bank_margins::margin_in(&crate::bank_margins::of_design(d).set, k)
        } else {
            (AMP_MARGIN, PHASE_MARGIN_DEG)
        }
    };
    y.band <= WAVE_MARGIN
        && bc::errors(d, &y.v).iter().all(|x| {
            let (a, p) = margin(x.0);
            x.1.abs() <= a && x.2.abs() <= p
        })
}

/// The first cycle from which every cycle of `c` is within the margins of
/// [`locked`] (`None`: the last is not).
pub fn relock(d: &Design, c: &[Cycle], derived: bool) -> Option<usize> {
    let bad = c.iter().rposition(|y| !locked(d, y, derived));
    match bad {
        None => Some(0),
        Some(n) if n + 1 < c.len() => Some(n + 1),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{PICKS, QModel};
    use crate::bank_cosim::{theta, timing};
    use crate::lal2_prefix as px;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn strobes_sit_at_their_bank_phase() {
        let t = timing(&px::PICKS[0]);
        for (n, j) in [(0, 0), (3, 5), (17, 7)] {
            let x = strobe_time(&t, 3, n, j);
            assert_eq!((x / t.cycle()).floor() as usize, n);
            let th = theta(&t, 3, x).rem_euclid(2.0 * PI);
            assert!(
                (th - strobe(n, j).rem_euclid(2.0 * PI)).abs() < 1e-9,
                "{th}"
            );
        }
    }

    #[test]
    fn relock_is_the_first_cycle_of_the_locked_tail() {
        let d = design();
        let on = Cycle {
            v: (0..=ORDER)
                .map(|k| {
                    if k == 0 {
                        Cx::new(d.pick.vdd / 2.0, 0.0)
                    } else if k % 2 == 1 {
                        d.target(k)
                    } else {
                        Cx::default()
                    }
                })
                .collect(),
            band: 0.0,
            strobed: vec![],
        };
        let mut off = on.clone();
        off.v[9] = off.v[9].scale(1.05);
        assert!(locked(&d, &on, false) && !locked(&d, &off, false));
        // 5% on the 9th is inside its derived margin, 25% is not
        assert!(locked(&d, &off, true));
        let mut far = on.clone();
        far.v[9] = far.v[9].scale(1.25);
        assert!(!locked(&d, &far, true));
        let c = vec![off.clone(), on.clone(), off.clone(), on.clone(), on.clone()];
        assert_eq!(relock(&d, &c, false), Some(3));
        assert_eq!(relock(&d, &c, true), Some(0));
        assert_eq!(relock(&d, std::slice::from_ref(&on), false), Some(0));
        assert_eq!(relock(&d, &[on, off], false), None);
    }
}
