//! A hold that starts from the loop's own state (issue #426, item 2; the
//! fixed schedule it replaces: [`crate::bank_relock::Hold`]).
//!
//! **The signal.** The slow loop's counters ([`crate::bank_slow::Acc`])
//! give one sign per update and channel: the mean, and per harmonic its
//! cosine and its sine. While a harmonic acquires, its channels' signs
//! repeat, and the integral moves one way; once every harmonic is on its
//! target, the sign-LMS dither turns the signs over at random. So the
//! loop reads its state from the net sign of each channel over its last
//! [`Settle::window`] updates (`|Σ s| / window`, 1 while a channel
//! acquires, about `1/√window` on target). In the envelope model at
//! M = 32 [model], every channel's net sign over 16 updates is at most
//! 0.44–0.75 after the first lock and 1.00 in every drift run before it.
//!
//! **The hold.** Every step is [`Settle::scale`] of the law's from the
//! first update at which every channel's net sign is at most
//! [`Settle::on`], until one reaches [`Settle::off`] (a new drift, or a
//! reading's error not yet relocked): then the loop acquires again at the
//! law's step. A rule per harmonic on its own sign changes does not hold:
//! the 1st's envelope (943 cycles [model], 29 updates at M = 32) keeps its
//! signs in runs of tens of updates on target, so it never settles, and
//! a 3rd to 9th held while the 1st acquires leaves the joint budget for
//! longer than no hold at all (#426, the envelope model).
//!
//! **In ngspice** (`tests/bank_relock_turned.rs`, M = 32, the turned law,
//! new seeds 3–5, 6144 cycles, −286 ppm with the reading 25% low and the
//! trim offset): the hold starts 777–1092 cycles after the drift runs'
//! first lock of the derived margins (cycles 2815–2975; in the trim
//! offset's runs at 575–735, before the joint budget's first lock), and
//! no drift run leaves the derived margins after it. 4 of 6 runs are
//! within the joint budget for all of the last 1024 cycles; 2 leave it
//! for up to 75 and 119 cycles in a row, the 9th's amplitude reaching
//! 4.57% and 3.83% against 3.0%. #398's fixed hold on seeds 0–2 of the
//! same cases (other seeds, 6 runs): 3 of 6 runs leave it, the 9th at
//! most 3.65%.

use crate::bank::Cx;
use crate::bank_relock::Hold;
use crate::bank_slow::Acc;

/// The state-driven hold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settle {
    /// Updates over which each channel's net sign is read.
    pub window: usize,
    /// The largest net sign of every channel that starts the hold.
    pub on: f64,
    /// The net sign of any channel that ends it.
    pub off: f64,
    /// The holding step, fraction of the law's.
    pub scale: f64,
}

/// #426's pick [model]: the net sign over 16 updates (512 cycles at
/// M = 32), the hold from at most 0.25 at a quarter of the step, ended by
/// a channel at 1. In the envelope model (5 cases, 6 seeds of its own,
/// 6144 cycles) it keeps 806–1024 of the last 1024 cycles within the
/// joint budget, against 839–1024 for #398's fixed hold from cycle 3072
/// and 44–1024 for no hold; a holding step of 0.125 keeps 0–1024.
pub const SETTLE: Settle = Settle {
    window: 16,
    on: 0.25,
    off: 1.0,
    scale: 0.25,
};

/// How the steps change over a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Schedule {
    /// The law's steps throughout.
    None,
    /// From a fixed cycle (#398).
    Fixed(Hold),
    /// From the counters' signs (#426).
    State(Settle),
}

/// A run's schedule and its state.
#[derive(Debug, Clone)]
pub struct Stepper {
    sched: Schedule,
    /// Per update, each channel's sign (the mean's, then per harmonic
    /// its cosine's and its sine's).
    signs: Vec<Vec<i64>>,
    holding: bool,
    /// The end cycle of the first held update.
    pub held: Option<usize>,
    /// Updates held, and the holds ended.
    pub counts: (usize, usize),
}

impl Stepper {
    /// A run under `sched`.
    pub fn new(sched: Schedule) -> Stepper {
        Stepper {
            sched,
            signs: Vec::new(),
            holding: false,
            held: None,
            counts: (0, 0),
        }
    }

    /// The largest net sign of any channel over the last `w` updates
    /// (`None` before `w` updates).
    fn net(&self, w: usize) -> Option<f64> {
        let n = self.signs.len().checked_sub(w)?;
        let last = &self.signs[n..];
        let ch = last.first().map_or(0, Vec::len);
        (0..ch)
            .map(|c| last.iter().map(|s| s[c]).sum::<i64>().unsigned_abs() as f64 / w as f64)
            .reduce(f64::max)
    }

    /// The steps `x` (the mean's, per harmonic) for the update that ends
    /// cycle `n` with the counters `acc`.
    pub fn at(&mut self, n: usize, acc: &Acc, x: &(f64, Vec<Cx>)) -> (f64, Vec<Cx>) {
        let s = match self.sched {
            Schedule::None => return x.clone(),
            Schedule::Fixed(h) => return Hold::at(Some(&h), n, x),
            Schedule::State(s) => s,
        };
        self.signs.push(
            std::iter::once(acc.dc.signum())
                .chain(acc.k.iter().flat_map(|a| [a[0].signum(), a[1].signum()]))
                .collect(),
        );
        match self.net(s.window) {
            Some(v) if !self.holding && v <= s.on => {
                self.holding = true;
                self.held.get_or_insert(n);
            }
            Some(v) if self.holding && v >= s.off => {
                self.holding = false;
                self.counts.1 += 1;
            }
            _ => {}
        }
        if !self.holding {
            return x.clone();
        }
        self.counts.0 += 1;
        (
            x.0 * s.scale,
            x.1.iter().map(|v| v.scale(s.scale)).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Settle = Settle {
        window: 4,
        on: 0.25,
        off: 1.0,
        scale: 0.25,
    };

    fn acc(dc: i64, k: &[[i64; 2]]) -> Acc {
        Acc { dc, k: k.to_vec() }
    }

    #[test]
    fn the_hold_starts_when_every_channel_turns_over_and_ends_on_a_run() {
        let x = (2.0, vec![Cx::new(1.0, 0.0), Cx::new(0.0, 4.0)]);
        let held = (0.5, vec![Cx::new(0.25, 0.0), Cx::new(0.0, 1.0)]);
        let mut st = Stepper::new(Schedule::State(S));
        // acquiring: every sign the same for 4 updates, net 1
        for u in 0..4 {
            assert_eq!(st.at(32 * u + 31, &acc(1, &[[1, 1], [-1, 1]]), &x), x);
        }
        // the signs turn over: over the last 4 updates every channel's net
        // is 1 1 1 −1 → 0.5, then 1 1 −1 1 → 0.5, then 1 −1 1 −1 → 0
        let mut got = Vec::new();
        for (u, g) in [-1, 1, -1].iter().enumerate() {
            got.push(st.at(32 * (4 + u) + 31, &acc(*g, &[[*g, *g], [-*g, *g]]), &x));
        }
        assert_eq!(got[..2], [x.clone(), x.clone()]);
        assert_eq!(got[2], held);
        assert_eq!(st.held, Some(32 * 6 + 31));
        // the 1st's sine runs the same way (−1 from the 7th update on): at
        // the 9th its last 4 are all −1, and the hold ends after 3 held
        // updates
        let mut last = held.clone();
        for u in 7..10 {
            last = st.at(32 * u + 31, &acc(1, &[[1, -1], [1, 1]]), &x);
        }
        assert_eq!(last, x);
        assert_eq!(st.counts, (3, 1));
        assert_eq!(st.held, Some(32 * 6 + 31));
    }

    #[test]
    fn the_fixed_and_no_schedule_are_the_holds() {
        let x = (2.0, vec![Cx::new(1.0, -1.0)]);
        let h = Hold {
            after: 64,
            scale: 0.25,
        };
        let a = Acc::default();
        assert_eq!(Stepper::new(Schedule::None).at(100, &a, &x), x);
        let mut f = Stepper::new(Schedule::Fixed(h));
        assert_eq!(f.at(63, &a, &x), x);
        assert_eq!(f.at(64, &a, &x), Hold::at(Some(&h), 64, &x));
    }
}
