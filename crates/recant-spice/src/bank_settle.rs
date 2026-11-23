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
//! set ([`WEIGHTS`]).
//!
//! **#474: per-harmonic hysteresis guard** ([`Schedule::Guarded`],
//! [`GUARDED`]). Under [`Schedule::Graded`], one global `holding` flag
//! serves all 11 channels at `off = 1.0`: when the mean or the 1st hits a
//! 16-update sign run, every harmonic resets to the full `1.0` acquiring
//! step (`0.125` of margin with proportional dither, blowing quiet 3rd–9th
//! harmonics out for 350–712 cycles [model]), while at the `0.15` joint
//! boundary comparator noise flips 1–3 of 16 signs so `off = 1.0` never
//! fires on seed 9. [`Schedule::Guarded`] acquires globally until every
//! channel is at most [`Settle::on`], then latches each harmonic's own
//! weight independently with hysteresis: when a harmonic's cosine or sine
//! reaches [`Settle::off`] (`0.5`: 12 of 16 signs one way), only that
//! harmonic steps up to `#426`'s holding floor (`scale × max(w, 1)`),
//! returning to `scale × w` once both quadratures fall back to
//! [`Settle::on`] (`0.25`). Frozen on `model426` and `model453` alone (3 of
//! 60 out, longest 42 cycles), on 90 main-plant runs not used to pick `GUARDED`
//! (`holdout3`, `holdout465`, `holdout474`; 60 in `holdout465` + `holdout474`
//! untouched by `WEIGHTS` too) it bounds exits to 113 cycles (11 of 90 out,
//! worst 911/1024 vs #453's 41/1024, 555 cycles and #426's 57 of 90, 203
//! cycles) and on 150 second-plant runs (`tau = 10 ps`) to 107 cycles (11
//! of 150 out, worst 917/1024 vs #453's 25, 712 and #426's 80, 214) [model,
//! no stated predictive error for the hold]. In ngspice on unseen seeds 12–14
//! across all 5 cases (15 runs, 3 unseen seeds per case, 6144 cycles), 11 of
//! 15 stay within the joint budget for all of the last 1024 cycles and 4 exit
//! briefly before recovering inside by cycle 6143 (979/1024, 45 cycles on
//! −143 ppm read high seed 12; 958/1024, 66 cycles on the trim offset seed 13;
//! 943/1024, 45 cycles on −286 ppm read high seed 14; 810/1024, 196 cycles on
//! the trim offset seed 14); on #465's diagnostic seed 9 (noted separately)
//! it keeps 1024/1024 (last out cycle 1990, 9th at 1.06 %). Zero-exit lock at
//! all times on every seed remains open.

//!
//! **#506 / #524 / #586 (owner-adopted `SPLIT_ANCHOR`, #663):** the `#474`
//! `GUARDED` / `WEIGHTS` counts above are on #383's `LVT` margins and share;
//! on the pick's own device no legacy `LVT`-tuned guarded run stays within it
//! ([`crate::bank_margins`]). For the picks' own steady `SRAM` devices,
//! [`GUARDED_070`] / [`WEIGHTS_070`] (`10 MHz SRAM 0.70 V`) and
//! [`GUARDED_060`] / [`WEIGHTS_060`] (`1 MHz SRAM 0.60 V`) are the promoted
//! per-pick guarded holds ([`guarded_pick`], [`guarded_for`]).
//!
//! **#752: a channel-0 (DC) hysteresis guard** ([`Schedule::GuardedDc`],
//! [`guarded_dc_for`]): [`Schedule::Guarded`]'s entry and per-harmonic
//! hysteresis unchanged, and the mean held at its own absolute multiplier
//! [`DC_HOLD_SCALE`] of the law's step, stepped up to `max(dc_hold, 1)`
//! while its net sign is unquiet (at [`Settle::off`], back at
//! [`Settle::on`]). The envelope model carries no data current on the mean,
//! so its runs check only that the guard leaves the odd harmonics' hold
//! intact; the DC excursion is checked on the Gate 0 replay of the measured
//! block currents.
use crate::bank::{Cx, Design};
use crate::bank_relock::Hold;
use crate::bank_slow::Acc;
use std::ops::Range;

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

/// #474's hysteresis thresholds for [`Schedule::Guarded`] with [`WEIGHTS`],
/// tuned only on `model426` and `model453` on the main plant [model, no
/// stated predictive error for the hold]: `window = 16`, global entry and
/// per-harmonic return at `on = 0.25`, per-harmonic step-up to `#426`'s
/// holding floor (`scale × max(w, 1)`) at `off = 0.5` (12 of 16 updates
/// one way), base holding `scale = 0.25`.
pub const GUARDED: Settle = Settle {
    window: 16,
    on: 0.25,
    off: 0.5,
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

/// Owner-adopted (#586 / #663; frozen in #524 Goal 4) guarded hold for
/// `10 MHz SRAM 0.70 V`, tuned only on the 150 disjoint model runs
/// (`model426`, `model453`, `holdout3`, `holdout465`, `holdout474`: `145/150`
/// within `0.15`, `longest = 96 <= 100`; `STRICT_OWN_SHARE[0] = 0.114`:
/// `115/150`). Pre-registered before running unseen ngspice `seeds 15..17` [model].
pub const GUARDED_070: Settle = Settle {
    window: 16,
    on: 0.375,
    off: 0.625,
    scale: 0.1875,
};

/// Per-harmonic holding weights for [`GUARDED_070`] (`10 MHz SRAM 0.70 V`,
/// `[1st, 3rd, 5th, 7th, 9th]`).
pub const WEIGHTS_070: [f64; 5] = [2.0, 0.5, 0.5, 0.625, 0.5];

/// Owner-adopted (#586 / #663; frozen in #524 Goal 4) guarded hold for
/// `1 MHz SRAM 0.60 V`, tuned only on the 150 disjoint model runs
/// (`model426`, `model453`, `holdout3`, `holdout465`, `holdout474`: `145/150`
/// within `0.15`, `longest = 100 <= 100`; `STRICT_OWN_SHARE[1] = 0.140`:
/// `142/150`). Pre-registered before running unseen ngspice `seeds 15..17` [model].
pub const GUARDED_060: Settle = Settle {
    window: 16,
    on: 0.25,
    off: 0.625,
    scale: 0.1875,
};

/// Per-harmonic holding weights for [`GUARDED_060`] (`1 MHz SRAM 0.60 V`,
/// `[1st, 3rd, 5th, 7th, 9th]`).
pub const WEIGHTS_060: [f64; 5] = [1.5, 0.4, 0.4, 0.5, 0.5];

/// The promoted guarded holding `(Settle, weights)` pair for design `d`'s pick
/// ([`crate::bank_margins::of_design`]): `(`[`GUARDED_070`]`, `[`WEIGHTS_070`]`)`
/// for `10 MHz SRAM 0.70 V` and `(`[`GUARDED_060`]`, `[`WEIGHTS_060`]`)` for
/// `1 MHz SRAM 0.60 V`.
pub fn guarded_pick(d: &Design) -> (Settle, [f64; 5]) {
    let dev = crate::bank_margins::of_design(d);
    if *dev == crate::bank_margins::SRAM_070 {
        (GUARDED_070, WEIGHTS_070)
    } else if *dev == crate::bank_margins::SRAM_060 {
        (GUARDED_060, WEIGHTS_060)
    } else {
        panic!(
            "no promoted guarded hold for {:?} {:.2} V",
            dev.flavor, dev.vdd
        )
    }
}

/// The promoted guarded holding [`Schedule`] for design `d`'s pick
/// ([`guarded_pick`]).
pub fn guarded_for(d: &Design) -> Schedule {
    let (s, w) = guarded_pick(d);
    Schedule::Guarded(s, w)
}

/// #752's holding multiplier of the mean's step in
/// [`Schedule::GuardedDc`]: **absolute** (it replaces [`Settle::scale`] for
/// channel 0, it does not multiply it), stepped up to
/// `DC_HOLD_SCALE.max(1.0)` while channel 0 is unquiet.
pub const DC_HOLD_SCALE: f64 = 0.5;

/// [`guarded_for`] with #752's channel-0 guard: design `d`'s promoted
/// `(Settle, weights)` ([`guarded_pick`]) and [`DC_HOLD_SCALE`].
pub fn guarded_dc_for(d: &Design) -> Schedule {
    let (s, w) = guarded_pick(d);
    Schedule::GuardedDc(s, w, DC_HOLD_SCALE)
}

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
    /// Global entry at [`Settle::on`], then per-harmonic hysteresis
    /// between `scale × w` and `#426`'s holding floor `scale × max(w, 1)`
    /// across [`Settle::off`] and [`Settle::on`] (#474).
    Guarded(Settle, [f64; 5]),
    /// [`Schedule::Guarded`] plus channel-0 hysteresis (#752): the mean
    /// holds at the absolute multiplier `dc_hold` (in place of
    /// [`Settle::scale`]) while quiet, at `dc_hold.max(1.0)` from its net
    /// sign at [`Settle::off`] until back at [`Settle::on`].
    GuardedDc(Settle, [f64; 5], f64),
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
    /// Per harmonic in [`Schedule::Guarded`], whether its own weight holds
    /// (`false`: stepped up to `scale × max(w, 1)` until back at `on`).
    quiet: [bool; 5],
    /// In [`Schedule::GuardedDc`], whether the mean holds at `dc_hold`
    /// (`false`: stepped up to `dc_hold.max(1.0)` until back at `on`).
    quiet_dc: bool,
    /// The end cycle of the first held update.
    pub held: Option<usize>,
    /// Updates held, and the holds or quiet latches ended (harmonic latches
    /// and, in [`Schedule::GuardedDc`], the mean's).
    pub counts: (usize, usize),
}

impl Stepper {
    /// A run under `sched`.
    pub fn new(sched: Schedule) -> Stepper {
        Stepper {
            sched,
            signs: Vec::new(),
            holding: false,
            quiet: [true; 5],
            quiet_dc: true,
            held: None,
            counts: (0, 0),
        }
    }

    /// The largest net sign of channels `chs` over the last `w` updates
    /// (`None` before `w` updates or if `chs` is empty).
    fn net_in(&self, w: usize, chs: Range<usize>) -> Option<f64> {
        let n = self.signs.len().checked_sub(w)?;
        let last = &self.signs[n..];
        let end = chs.end.min(last.first().map_or(0, Vec::len));
        (chs.start..end)
            .map(|c| last.iter().map(|s| s[c]).sum::<i64>().unsigned_abs() as f64 / w as f64)
            .reduce(f64::max)
    }

    /// The steps `x` (the mean's, per harmonic) for the update that ends
    /// cycle `n` with the counters `acc`.
    pub fn at(&mut self, n: usize, acc: &Acc, x: &(f64, Vec<Cx>)) -> (f64, Vec<Cx>) {
        let (s, w, guarded, dc_hold) = match self.sched {
            Schedule::None => return x.clone(),
            Schedule::Fixed(h) => return Hold::at(Some(&h), n, x),
            Schedule::State(s) => (s, [1.0; 5], false, None),
            Schedule::Graded(s, w) => (s, w, false, None),
            Schedule::Guarded(s, w) => (s, w, true, None),
            Schedule::GuardedDc(s, w, h) => (s, w, true, Some(h)),
        };
        self.signs.push(
            std::iter::once(acc.dc.signum())
                .chain(acc.k.iter().flat_map(|a| [a[0].signum(), a[1].signum()]))
                .collect(),
        );
        if !self.holding {
            if self
                .net_in(s.window, 0..usize::MAX)
                .is_some_and(|v| v <= s.on)
            {
                self.holding = true;
                self.quiet = [true; 5];
                self.quiet_dc = true;
                self.held.get_or_insert(n);
            }
        } else if guarded {
            if let (Some(_), Some(v)) = (dc_hold, self.net_in(s.window, 0..1)) {
                if self.quiet_dc && v >= s.off {
                    self.quiet_dc = false;
                    self.counts.1 += 1;
                } else if !self.quiet_dc && v <= s.on {
                    self.quiet_dc = true;
                }
            }
            for q in 0..self.quiet.len() {
                if let Some(v) = self.net_in(s.window, 1 + 2 * q..3 + 2 * q) {
                    if self.quiet[q] && v >= s.off {
                        self.quiet[q] = false;
                        self.counts.1 += 1;
                    } else if !self.quiet[q] && v <= s.on {
                        self.quiet[q] = true;
                    }
                }
            }
        } else if self
            .net_in(s.window, 0..usize::MAX)
            .is_some_and(|v| v >= s.off)
        {
            self.holding = false;
            self.counts.1 += 1;
        }
        if !self.holding {
            return x.clone();
        }
        self.counts.0 += 1;
        let weights = w
            .into_iter()
            .zip(self.quiet)
            .map(|(wq, q)| if guarded && !q { wq.max(1.0) } else { wq })
            .chain(std::iter::repeat(1.0));
        let dc = dc_hold.map_or(s.scale, |h| if self.quiet_dc { h } else { h.max(1.0) });
        (
            x.0 * dc,
            x.1.iter()
                .zip(weights)
                .map(|(v, wq)| v.scale(s.scale * wq))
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
    fn a_guarded_hold_steps_up_only_the_drifting_harmonic_with_hysteresis() {
        // GUARDED directly (window 16, on 0.25, off 0.5, scale 0.25);
        // q = 0 has weight 2.0 (> 1.0), q = 1 has weight 0.5 (floor 1.0)
        assert_eq!(
            (GUARDED.window, GUARDED.on, GUARDED.off, GUARDED.scale),
            (16, 0.25, 0.5, 0.25)
        );
        let x = (2.0, vec![Cx::new(1.0, 0.0), Cx::new(0.0, 4.0)]);
        let quiet = (0.5, vec![Cx::new(0.5, 0.0), Cx::new(0.0, 0.5)]);
        let floor1 = (0.5, vec![Cx::new(0.5, 0.0), Cx::new(0.0, 1.0)]);
        let mut st = Stepper::new(Schedule::Guarded(GUARDED, [2.0, 0.5, 1.0, 1.0, 1.0]));
        let mut u = 0usize;
        let step = |st: &mut Stepper, u: &mut usize, dc: i64, k0: [i64; 2], k1: [i64; 2]| {
            let r = st.at(32 * *u + 31, &acc(dc, &[k0, k1]), &x);
            *u += 1;
            r
        };
        // 16 updates all +1 (net 1.0), then 5 pairs of [-1, +1] replace 5 +1s
        // with -1s (11 +1, 5 -1 -> net 6/16 = 0.375 > on = 0.25: still acquiring)
        for _ in 0..16 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), x);
        }
        for _ in 0..5 {
            assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, -1]), x);
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), x);
        }
        // harmonics reach 10 +1, 6 -1 (0.25 == on) while dc stays at 11 +1, 5 -1
        // (0.375 > on): dc keeps acquisition active until dc settles too
        assert_eq!(step(&mut st, &mut u, 1, [-1, -1], [-1, -1]), x);
        assert_eq!(st.held, None);
        let enter_cycle = 32 * u + 31;
        assert_eq!(step(&mut st, &mut u, -1, [1, 1], [1, 1]), quiet);
        assert_eq!(st.held, Some(enter_cycle));
        // settle k0 and k1 (both cos and sin) to 8 pairs of (+1, -1) while dc
        // runs +1 for 16 updates straight (dc net 1.0 must NOT unhold harmonics)
        for _ in 0..8 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), quiet);
            assert_eq!(step(&mut st, &mut u, 1, [-1, -1], [-1, -1]), quiet);
        }
        assert_eq!(st.counts, (17, 0));
        // upward hysteresis on q = 1 sine: 3 pairs raise q = 1 sine to 11 +1,
        // 5 -1 (net 6/16 = 0.375 < off = 0.5: stays quiet)
        for _ in 0..3 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), quiet);
            assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, 1]), quiet);
        }
        // 4th pair: first call keeps 11 +1 (0.375), second reaches 12 +1, 4 -1
        // (net 8/16 = 0.5 == off): ONLY q = 1 steps up to floor 1.0
        assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), quiet);
        assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, 1]), floor1);
        assert_eq!(st.counts, (25, 1));
        // downward hysteresis: drop q = 1 sine to 11 +1 (0.375 > on) while
        // raising q = 1 cos to 11 +1 (0.375 > on): stays on floor1
        assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, -1]), floor1);
        assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [1, -1]), floor1);
        for _ in 0..2 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), floor1);
            assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [1, -1]), floor1);
        }
        // drop sine to 10 +1 (0.25 == on) while cos stays at 11 +1 (0.375 > on):
        // max(0.375, 0.25) = 0.375 > on, so q = 1 stays on floor1
        assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, -1]), floor1);
        assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, -1]), floor1);
        // now drop cos from 11 +1 to 10 +1 (0.25 == on) too -> returns to quiet
        assert_eq!(step(&mut st, &mut u, 1, [1, 1], [-1, 1]), quiet);
        // finally trip q = 0 (weight 2.0 > 1.0): max(2.0, 1.0) stays 2.0, counts.1 += 1
        for _ in 0..8 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, -1]), quiet);
            assert_eq!(step(&mut st, &mut u, -1, [1, 1], [-1, 1]), quiet);
        }
        assert_eq!(st.counts.1, 2);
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

    #[test]
    fn promoted_guarded_holds_dispatch_per_pick_and_step_with_hysteresis() {
        use crate::bank::{C_REF, Load, PICKS, QModel};
        let design = |p| {
            let l = |c| Load { c, tau: 1e-11 };
            Design::new(p, (l(C_REF), l(0.0)), QModel::Equal)
        };
        assert_eq!(guarded_pick(&design(PICKS[0])), (GUARDED_070, WEIGHTS_070));
        assert_eq!(guarded_pick(&design(PICKS[1])), (GUARDED_060, WEIGHTS_060));
        assert_eq!(
            guarded_for(&design(PICKS[0])),
            Schedule::Guarded(GUARDED_070, WEIGHTS_070)
        );
        assert_eq!(
            guarded_for(&design(PICKS[1])),
            Schedule::Guarded(GUARDED_060, WEIGHTS_060)
        );
        assert_eq!(
            (
                GUARDED_070.window,
                GUARDED_070.on,
                GUARDED_070.off,
                GUARDED_070.scale
            ),
            (16, 0.375, 0.625, 0.1875)
        );
        assert_eq!(
            (
                GUARDED_060.window,
                GUARDED_060.on,
                GUARDED_060.off,
                GUARDED_060.scale
            ),
            (16, 0.25, 0.625, 0.1875)
        );

        // Verify GUARDED_070 enters hold at net <= 0.375 (11 +1, 5 -1) and
        // steps up only the drifting harmonic at off = 0.625 (13 +1, 3 -1).
        let x = (16.0, vec![Cx::new(16.0, 0.0), Cx::new(0.0, 16.0)]);
        // scale = 0.1875, WEIGHTS_070[0] = 2.0 -> 0.375 * 16 = 6.0;
        // WEIGHTS_070[1] = 0.5 -> 0.09375 * 16 = 1.5; floor1 -> 0.1875 * 16 = 3.0.
        let quiet = (3.0, vec![Cx::new(6.0, 0.0), Cx::new(0.0, 1.5)]);
        let floor1 = (3.0, vec![Cx::new(6.0, 0.0), Cx::new(0.0, 3.0)]);
        let mut st = Stepper::new(Schedule::Guarded(GUARDED_070, WEIGHTS_070));
        let mut u = 0usize;
        let step = |st: &mut Stepper, u: &mut usize, dc: i64, k0: [i64; 2], k1: [i64; 2]| {
            let r = st.at(32 * *u + 31, &acc(dc, &[k0, k1]), &x);
            *u += 1;
            r
        };
        // 16 +1s (net 1.0), then 4 -1s + 12 +1s (net 8/16 = 0.5 > 0.375: acquiring),
        // then 5th -1 gives 11 +1, 5 -1 (net 6/16 = 0.375 == on: enters hold).
        for _ in 0..16 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), x);
        }
        for _ in 0..4 {
            assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, -1]), x);
        }
        assert_eq!(st.held, None);
        assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, -1]), quiet);
        assert!(st.held.is_some());
        // Drive only k1 sine to 13 +1, 3 -1 (net 10/16 = 0.625 == off) after
        // resetting window to alternating signs.
        for _ in 0..8 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), quiet);
            assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, -1]), quiet);
        }
        // Replace 4 -1s on k1 sine with +1 -> 12 +1, 4 -1 (net 0.5 < 0.625: still quiet)
        for _ in 0..4 {
            assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), quiet);
            assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, 1]), quiet);
        }
        // 5th pair reaches 13 +1, 3 -1 on k1 sine (net 0.625 == off) -> floor1 on k1 only
        assert_eq!(step(&mut st, &mut u, 1, [1, 1], [1, 1]), quiet);
        assert_eq!(step(&mut st, &mut u, -1, [-1, -1], [-1, 1]), floor1);
        assert_eq!(st.counts.1, 1);
    }

    /// #752: enter a [`Schedule::GuardedDc`] hold at `GUARDED_070` and settle
    /// every channel (net 0); the steps, the quiet steps and the stepper.
    type Steps = (f64, Vec<Cx>);

    fn dc_entered() -> (Steps, Steps, Stepper, usize) {
        let x = (16.0, vec![Cx::new(16.0, 0.0), Cx::new(0.0, 16.0)]);
        // the mean at DC_HOLD_SCALE × 16 = 8 (not scale × 16 = 3); the 1st at
        // 0.1875 × 2.0 × 16 = 6, the 3rd at 0.1875 × 0.5 × 16 = 1.5
        let quiet = (8.0, vec![Cx::new(6.0, 0.0), Cx::new(0.0, 1.5)]);
        let mut st = Stepper::new(Schedule::GuardedDc(GUARDED_070, WEIGHTS_070, DC_HOLD_SCALE));
        // acquiring for 20 updates; the 21st (11 of 16, 0.375 = on) holds
        let signs = [1; 16].into_iter().chain([-1; 5]).chain([1, -1].repeat(8));
        for (u, g) in signs.enumerate() {
            let want = if u < 20 { &x } else { &quiet };
            assert_eq!(st.at(32 * u + 31, &acc(g, &[[g, g], [g, g]]), &x), *want);
        }
        (x, quiet, st, 37)
    }

    #[test]
    fn a_dc_guard_steps_up_only_the_mean_with_hysteresis() {
        let (x, quiet, mut st, mut u) = dc_entered();
        let up = (16.0, quiet.1.clone());
        // the mean runs +1 while the harmonics alternate: 12 of 16 (0.5) after
        // 9 updates, 13 of 16 (0.625 = off) at the 10th steps the mean only
        let mut step = |st: &mut Stepper, dc: i64, g: i64| {
            u += 1;
            st.at(32 * u + 31, &acc(dc, &[[g, g], [g, g]]), &x)
        };
        for j in 0..10 {
            let g = if j % 2 == 0 { 1 } else { -1 };
            let want = if j < 9 { &quiet } else { &up };
            assert_eq!(step(&mut st, 1, g), *want, "update {j}");
        }
        assert_eq!(st.counts.1, 1);
        // the mean back: 12 of 16 (0.5) twice, then 11 of 16 (0.375 = on)
        assert_eq!(step(&mut st, -1, 1), up);
        assert_eq!(step(&mut st, -1, -1), up);
        assert_eq!(step(&mut st, -1, 1), quiet);
        assert_eq!(st.counts.1, 1);
    }

    #[test]
    fn a_harmonic_step_up_leaves_the_dc_guard_quiet() {
        let (x, quiet, mut st, mut u) = dc_entered();
        // only the 3rd's sine runs: 13 of 16 at the 10th update steps it to
        // the floor (0.1875 × 16 = 3) while the mean stays at 8
        let floor = (8.0, vec![Cx::new(6.0, 0.0), Cx::new(0.0, 3.0)]);
        for j in 0..10 {
            let g = if j % 2 == 0 { 1 } else { -1 };
            let got = st.at(32 * u + 31, &acc(g, &[[g, g], [g, 1]]), &x);
            u += 1;
            assert_eq!(got, if j < 9 { quiet.clone() } else { floor.clone() });
        }
        assert_eq!(st.counts.1, 1);
    }

    #[test]
    fn guarded_dc_for_takes_each_picks_guarded_hold() {
        use crate::bank::{C_REF, Load, PICKS, QModel};
        let design = |p| {
            let l = |c| Load { c, tau: 1e-11 };
            Design::new(p, (l(C_REF), l(0.0)), QModel::Equal)
        };
        assert_eq!(DC_HOLD_SCALE, 0.5);
        assert_eq!(
            guarded_dc_for(&design(PICKS[0])),
            Schedule::GuardedDc(GUARDED_070, WEIGHTS_070, DC_HOLD_SCALE)
        );
        assert_eq!(
            guarded_dc_for(&design(PICKS[1])),
            Schedule::GuardedDc(GUARDED_060, WEIGHTS_060, DC_HOLD_SCALE)
        );
    }

    /// An unpicked supply (`10 MHz SRAM 0.65 V`, marked fragile on #274 / #586)
    /// is rejected at [`crate::bank_margins::of_design`] rather than silently
    /// receiving a promoted schedule.
    #[test]
    #[should_panic(expected = "no derived margins")]
    fn guarded_for_refuses_unpicked_supply() {
        use crate::bank::{C_REF, Load, Pick, QModel};
        let p = Pick {
            name: "10 MHz, SRAM 0.65 V",
            f: 10e6,
            vdd: 0.65,
        };
        let l = |c| Load { c, tau: 1e-11 };
        let _ = guarded_for(&Design::new(p, (l(C_REF), l(0.0)), QModel::Equal));
    }
}
