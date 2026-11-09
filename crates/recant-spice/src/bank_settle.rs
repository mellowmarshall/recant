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
//!
//! **#453: a holding step per harmonic** ([`Schedule::Graded`],
//! [`WEIGHTS`]: the 1st at twice #426's holding step, the 3rd and the 5th
//! at 0.625 of it, the 7th at 0.75, the 9th at 0.5; picked on all three
//! of the envelope model's seed sets). In ngspice on new seeds 6–8 (the
//! true holdout; the same two cases, 6144 cycles), all 6 runs are within
//! the joint budget for all of the last 1024 cycles, the 9th at most
//! 2.14 %, each from cycle 3545 at the latest to its end. #426's hold on
//! the same seeds: 0 of 6 (718–1008 of the last 1024 cycles, runs out of
//! up to 136 cycles, the 9th up to 4.75 %). 0 exits in 6 runs bounds the
//! rate of runs that leave only below 39 % (95 %). The 7th comes near its
//! limit: 1.37 % against 1.485 % (seed 7, −286 ppm; #426's hold: 0.90–
//! 1.03 %). The envelope model has no stated error for the hold: it gives
//! #426's hold 52 of 90 runs out, ngspice 6 of 6. In it the weights make
//! some exits longer (on a second plant, up to 590 cycles in a row), so
//! the claim is the ngspice runs', on these two cases.
//!
//! **#465: the other cases fail once.** On new seeds 9–11 (−286 ppm read
//! 25 % high, −143 ppm read high and low; 6144 cycles), 8 of 9 weighted
//! runs are within the joint budget for all of the last 1024 cycles (the
//! 7th at most 1.20 % against 1.485 %). −143 ppm read high on seed 9 is
//! within it for none of them: after its first held update (cycle 1599) it
//! never settles (0–132 cycles within per 512), the 9th at up to 8.86 % /
//! 5.37° and the 7th at 2.84 % in the last 1024. On that seed #426's hold
//! keeps 982 of the 1024 (36 out in a row, the 9th at 3.21 %) and no hold
//! 145. Over #453's and #465's new seeds the weights hold 14 of 15 runs.
//! In the envelope model [model] the weights are bracketed on the seed
//! sets that chose them but leave the budget in 6 of 30 runs on a new seed
//! set ([`WEIGHTS`]). A hold that keeps the joint budget at all times on
//! every case is still open.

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

/// #453's holding weights per harmonic (bank order, the 1st to the 9th),
/// with [`SETTLE`] ([`Schedule::Graded`]) [model]: the 1st holds at twice
/// #426's step, the 3rd and the 5th at 0.625 of it, the 7th at 0.75 and
/// the 9th at 0.5. Picked from 480 weight sets in the envelope model
/// (`tests/bank_relock_sweep.rs`, 5 cases × 6 seeds, 6144 cycles) by the
/// fewest runs out of the joint budget over all three seed sets together
/// (90 runs): 4 of 90 (#426's hold: 52). Alone it ranks 4th, 10th and 1st
/// of 481 on the sets `model453`, `model426` and `holdout3`, so all three
/// chose it; the holdout is ngspice's seeds 6–8. Its worst run is within
/// the budget for 379 of 1024 cycles (#426's: 751), and on `model426` its
/// 7th is out for 285 cycles (#426's: 51). On a second plant (the bank
/// trimmed for a 10 ps stage time): 18 of 90 runs out (#426's: 48), the
/// worst within for 81. #465 extended the grid one or two steps below
/// the 5th, the 7th and the 9th (576 weight sets): on the same three sets
/// it is still the first of 577, and each of its 10 neighbours one step
/// away leaves the budget in more runs (7–25 of 90), so the optimum is
/// bracketed there. It does not hold out: on a new model seed set
/// (`holdout465`) 6 of 30 runs leave the budget, one for 555 cycles in a
/// row (#426's hold: 20, 203), and 6 of the 10 neighbours do better; on
/// the second plant over four seed sets, 23 of 120 (#426's: 64), up to 712
/// cycles in a row (#426's: 214). Weights sized to the envelope delay
/// ([`graded`], `a` = ±0.5, ±1, 1.5) do worse than #426's hold: 11–30 of
/// 30 runs leave it.
pub const WEIGHTS: [f64; 5] = [2.0, 0.625, 0.625, 0.75, 0.5];

/// How the steps change over a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Schedule {
    /// The law's steps throughout.
    None,
    /// From a fixed cycle (#398).
    Fixed(Hold),
    /// From the counters' signs (#426).
    State(Settle),
    /// From the counters' signs, each harmonic's holding step weighted
    /// (bank order; the mean's at the plain scale): #453's step per
    /// harmonic ([`graded`]).
    Graded(Settle, [f64; 5]),
}

/// #453's holding weights: harmonic `q`'s holding step against the last
/// harmonic's, `((1 + p + τ_last/M) / (1 + p + τ_q/M))^a`, where `τ_q` is
/// its envelope time in cycles and `(1 + p + τ/M)` steps its sign-LMS
/// dither [I]. With `a` = 1 each harmonic's dither is the same number of
/// its own steps; `a` = 0 is #426's hold.
pub fn graded(env: &[f64], m: usize, p: f64, a: f64) -> [f64; 5] {
    let dither = |t: f64| 1.0 + p + t / m as f64;
    let last = env.last().copied().unwrap_or(0.0);
    let mut w = [1.0; 5];
    for (x, t) in w.iter_mut().zip(env) {
        *x = (dither(last) / dither(*t)).powf(a);
    }
    w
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
        let (s, w) = match self.sched {
            Schedule::None => return x.clone(),
            Schedule::Fixed(h) => return Hold::at(Some(&h), n, x),
            Schedule::State(s) => (s, [1.0; 5]),
            Schedule::Graded(s, w) => (s, w),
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
            x.1.iter()
                .zip(w.into_iter().chain(std::iter::repeat(1.0)))
                .map(|(v, w)| v.scale(s.scale * w))
                .collect(),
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
    fn a_graded_hold_weights_each_harmonics_holding_step() {
        let x = (2.0, vec![Cx::new(1.0, 0.0), Cx::new(0.0, 4.0)]);
        let mut st = Stepper::new(Schedule::Graded(S, [2.0, 0.5, 9.0, 9.0, 9.0]));
        for u in 0..4 {
            assert_eq!(st.at(32 * u + 31, &acc(1, &[[1, 1], [-1, 1]]), &x), x);
        }
        let mut got = x.clone();
        for (u, g) in [-1, 1, -1].iter().enumerate() {
            got = st.at(32 * (4 + u) + 31, &acc(*g, &[[*g, *g], [-*g, *g]]), &x);
        }
        // the mean at the plain scale, the harmonics at scale × weight
        assert_eq!(got, (0.5, vec![Cx::new(0.5, 0.0), Cx::new(0.0, 0.5)]));
        assert_eq!(st.held, Some(32 * 6 + 31));
    }

    #[test]
    fn graded_weights_follow_the_dither_in_steps() {
        // by hand: p 1.5, M 32, τ 64 and 32 cycles: dither 4.5 and 3.5
        // steps; a = 1 weights the first 3.5/4.5, the last 1
        let w = graded(&[64.0, 32.0], 32, 1.5, 1.0);
        assert!((w[0] - 3.5 / 4.5).abs() < 1e-15, "{w:?}");
        assert_eq!(w[1..], [1.0; 4]);
        assert_eq!(graded(&[64.0, 32.0], 32, 1.5, 0.0), [1.0; 5]);
        let v = graded(&[64.0, 32.0], 32, 1.5, -2.0);
        assert!((v[0] - (4.5f64 / 3.5).powi(2)).abs() < 1e-12, "{v:?}");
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
