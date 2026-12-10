//! Issue #1601 (Refs #586) Part 1: Formal non-breaking corner even-harmonic
//! admissibility policy (`CornerEvenPolicy`), even-ripple helper utilities, and
//! live `ngspice 45.2` slow-loop even-ripple runner (`run_held_with_even`).
//!
//! Keeps `#663`'s `TT 25 °C` [`FROZEN_EVEN_BUDGET`] (`[0.50, 0.45]×` own `2°`
//! cost) frozen, while codifying PVT corner admissibility via multi-seed
//! (`Seeded(1..=3)`) 8-phase block `functional() && G_rel >= 0.99` paired with
//! unchopped slow-loop `k = 2, 4, 6` even-ripple immunity.

use std::path::Path;

use crate::bank::{Cx, Design};
use crate::bank_anchor::{EVEN_BLOCK_G_DROP_MAX, FROZEN_EVEN_BUDGET};
use crate::bank_even::EVENS;
use crate::bank_relock::Law;
use crate::bank_settle::{Schedule, Stepper};
use crate::bank_slow::{Acc, Slow, State, StrobeMode};
use crate::bank_slow_run::{Case, Cycle, Looped, Plant};
use crate::bank_slow_segment::{SEGMENT, segment_with_even, stored_card};
use crate::clocks::TICKS;
use crate::harmonic::Even;

/// Non-breaking corner even-harmonic admissibility policy.
///
/// Leaves `#663`'s `TT 25 °C` single-cell budget (`[0.50, 0.45]×`) untouched
/// and judges PVT corners by multi-seed 8-phase block admissibility plus
/// slow-loop even-ripple immunity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerEvenPolicy {
    /// Frozen `#663` `TT 25 °C` single-cell even budget `[10 MHz, 1 MHz]` (× own `2°` cost).
    pub tt_frozen_cell_budget: [f64; 2],
    /// Minimum required `#142` 8-phase block `G_rel` across `[Each, Shared] × [lo, hi]`.
    pub min_block_g_rel: f64,
    /// Minimum distinct held-out 8-phase block operand seeds (`Seeded(1..=3)`).
    pub min_block_seeds: usize,
    /// Maximum allowed `150`-run hold-count drop at `1×` corner even ripple vs `0×`.
    pub max_slow_hold_drop_runs: usize,
    /// Maximum allowed relative tracking error on injected `Cycle.v[2,4,6]` in live SPICE.
    pub max_ripple_track_err: f64,
}

/// Adopted non-breaking corner even-harmonic admissibility policy.
pub const CORNER_EVEN_POLICY: CornerEvenPolicy = CornerEvenPolicy {
    tt_frozen_cell_budget: FROZEN_EVEN_BUDGET,
    min_block_g_rel: 1.0 - EVEN_BLOCK_G_DROP_MAX,
    min_block_seeds: 3,
    max_slow_hold_drop_runs: 2,
    max_ripple_track_err: 0.01,
};

/// Multi-seed 8-phase block and slow-loop even-ripple evidence for one corner vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerEvenEvidence<'a> {
    /// Per-seed 8-phase block `(functional, g_rel: [[Each_lo, Each_hi], [Shared_lo, Shared_hi]])`.
    pub block_seeds: &'a [(bool, [[f64; 2]; 2])],
    /// `150`-run slow-loop hold count (`within == 1024`) at `0×` even ripple (frozen `TT` margins).
    pub slow_hold_0x: usize,
    /// `150`-run slow-loop hold count at `1×` worst-corner even ripple (frozen `TT` margins).
    pub slow_hold_1x: usize,
    /// Tail wave-band / 1st-harmonic failures at `1×` even ripple across `150` runs.
    pub slow_b1_1x: usize,
    /// Max relative error of live `Cycle.v[2,4,6]` against target ripple over the `1,024`-cycle steady tail (`5120..6144`).
    pub live_ripple_track_err: f64,
}

/// Structured admissibility verdict produced by [`check_corner_even_admissible`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerEvenVerdict {
    /// Overall admissibility (`true` iff every gate passes).
    pub admissible: bool,
    /// Whether `policy.tt_frozen_cell_budget` matches `#663`'s [`FROZEN_EVEN_BUDGET`].
    pub tt_budget_unchanged: bool,
    /// Whether all multi-seed 8-phase block runs passed `functional()`.
    pub block_functional: bool,
    /// Worst `G_rel` across all seeds and `[Each, Shared] × [lo, hi]`.
    pub min_block_g_rel: f64,
    /// Whether `min_block_g_rel >= policy.min_block_g_rel`.
    pub block_g_ok: bool,
    /// Whether `block_seeds.len() >= policy.min_block_seeds`.
    pub seeds_ok: bool,
    /// Whether slow-loop `1×` even ripple preserves hold immunity (`b1 == 0` and drop within limit).
    pub slow_loop_immune: bool,
    /// Whether live `segment_with_even` ripple fidelity is strictly `< policy.max_ripple_track_err`.
    pub ripple_fidelity_ok: bool,
}

/// Judge a corner even-trap vector against [`CornerEvenPolicy`].
pub fn check_corner_even_admissible(
    policy: &CornerEvenPolicy,
    ev: &CornerEvenEvidence<'_>,
) -> CornerEvenVerdict {
    let tt_budget_unchanged = policy.tt_frozen_cell_budget == FROZEN_EVEN_BUDGET;
    let seeds_ok = ev.block_seeds.len() >= policy.min_block_seeds;
    let block_functional = !ev.block_seeds.is_empty() && ev.block_seeds.iter().all(|s| s.0);
    let min_block_g_rel = ev
        .block_seeds
        .iter()
        .flat_map(|s| s.1.into_iter().flatten())
        .fold(f64::INFINITY, f64::min);
    let block_g_ok = min_block_g_rel.is_finite() && min_block_g_rel >= policy.min_block_g_rel;
    let hold_drop = ev.slow_hold_0x.saturating_sub(ev.slow_hold_1x);
    let slow_loop_immune = ev.slow_b1_1x == 0 && hold_drop <= policy.max_slow_hold_drop_runs;
    let ripple_fidelity_ok = ev.live_ripple_track_err.is_finite()
        && ev.live_ripple_track_err < policy.max_ripple_track_err;
    let admissible = tt_budget_unchanged
        && seeds_ok
        && block_functional
        && block_g_ok
        && slow_loop_immune
        && ripple_fidelity_ok;
    CornerEvenVerdict {
        admissible,
        tt_budget_unchanged,
        block_functional,
        min_block_g_rel,
        block_g_ok,
        seeds_ok,
        slow_loop_immune,
        ripple_fidelity_ok,
    }
}

/// Convert normalized [`Even`] (`amp` fraction of `Vdd`, `phase` rad) into volt phasors `[V_2, V_4, V_6]`.
pub fn even_to_phasors(e: Even, vdd: f64) -> [Cx; 3] {
    std::array::from_fn(|q| Cx::polar(e.amp[q] * vdd, e.phase[q]))
}

/// Scale `[V_2, V_4, V_6]` volt phasors by scalar `scale`.
pub fn scale_phasors(ev: [Cx; 3], scale: f64) -> [Cx; 3] {
    ev.map(|x| x.scale(scale))
}

/// Select the worst rail `p ∈ 0..8` of `evens` by peak `|V_2|` (tie-breaking on Σ `|V_k|`),
/// returning `(rail_idx, [V_2, V_4, V_6])` in volts.
pub fn worst_rail_even(evens: &[Even; TICKS], vdd: f64) -> (usize, [Cx; 3]) {
    let (idx, e) = evens
        .iter()
        .copied()
        .enumerate()
        .max_by(|(_, a), (_, b)| {
            a.amp[0].total_cmp(&b.amp[0]).then_with(|| {
                let sa: f64 = a.amp.iter().sum();
                let sb: f64 = b.amp.iter().sum();
                sa.total_cmp(&sb)
            })
        })
        .expect("8 rails");
    (idx, even_to_phasors(e, vdd))
}

/// Antipodal differential odd-harmonic sample `(v(θ) − v(θ + π)) / 2`:
/// preserves every odd harmonic (`k = 1, 3, 5, 7, 9`) with unity gain while
/// cancelling DC and every even harmonic (`k = 2, 4, 6`) identically before
/// the 1-bit sign comparator.
#[inline]
pub fn antipodal_odd_sample(v_theta: f64, v_theta_plus_pi: f64) -> f64 {
    0.5 * (v_theta - v_theta_plus_pi)
}

/// Live `ngspice 45.2` slow-loop runner with optional steady even-harmonic voltage
/// ripple injection via [`crate::bank_slow_segment::segment_with_even`] under
/// [`StrobeMode::SingleEnded`].
pub fn run_held_with_even(
    ctrl: (&Design, f64),
    p: &Plant,
    c: &Case,
    loop_cfg: (&Slow, &Law, &Schedule),
    run_cfg: (usize, u64),
    even: Option<[Cx; 3]>,
    dir: &Path,
) -> Result<Looped, String> {
    run_held_with_even_mode(
        ctrl,
        p,
        c,
        loop_cfg,
        run_cfg,
        even,
        StrobeMode::SingleEnded,
        dir,
    )
}

/// Live `ngspice 45.2` slow-loop runner with optional steady even-harmonic voltage
/// ripple injection and explicit [`StrobeMode`].
#[allow(clippy::too_many_arguments)]
pub fn run_held_with_even_mode(
    (d_ctrl, tau_ctrl): (&Design, f64),
    p: &Plant,
    c: &Case,
    (s, law, hold): (&Slow, &Law, &Schedule),
    (cycles, seed): (usize, u64),
    even: Option<[Cx; 3]>,
    mode: StrobeMode,
    dir: &Path,
) -> Result<Looped, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !s.m.is_multiple_of(SEGMENT) || !cycles.is_multiple_of(s.m) {
        return Err(format!("{cycles} cycles, M {}, segments {SEGMENT}", s.m));
    }
    let start = law.start(d_ctrl, tau_ctrl, c);
    let deltas = law.steps(s, d_ctrl, tau_ctrl, c);
    let mut st = State::new(&start);
    let mut drive = start.clone();
    let mut drives = vec![start];
    let mut acc = Acc::default();
    let mut sched = Stepper::new(*hold);
    let mut state: Option<Vec<(String, f64)>> = None;
    let mut all = Vec::new();
    let card = stored_card(p)?;
    for first in (0..cycles).step_by(SEGMENT) {
        let (got, end) =
            segment_with_even(p, c, &drive, (first, state.as_deref()), (&card, dir), even)?;
        for (i, y) in got.iter().enumerate() {
            let n = first + i;
            s.sample_cycle(d_ctrl, mode, &mut acc, (seed, n), &y.strobed);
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

/// Maximum relative phasor tracking error `max_n |v[k] - target[q]| / |target[q]|`
/// across all cycles for `k = 2, 4, 6`.
pub fn ripple_track_max_err(cycles: &[Cycle], target: [Cx; 3]) -> [f64; 3] {
    let mut errs = [0.0f64; 3];
    for y in cycles {
        for (q, (&k, &want)) in EVENS.iter().zip(&target).enumerate() {
            let mag = want.abs();
            if mag > 0.0 {
                errs[q] = errs[q].max((y.v[k] - want).abs() / mag);
            }
        }
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_even_policy_preserves_frozen_tt_budget_and_checks_all_gates() {
        assert_eq!(CORNER_EVEN_POLICY.tt_frozen_cell_budget, [0.50, 0.45]);
        assert_eq!(CORNER_EVEN_POLICY.tt_frozen_cell_budget, FROZEN_EVEN_BUDGET);
        let seeds_ok = [
            (true, [[0.9981, 0.9990], [0.9985, 0.9991]]),
            (true, [[0.9984, 0.9992], [0.9986, 0.9993]]),
            (true, [[0.9980, 0.9989], [0.9982, 0.9990]]),
        ];
        let good = CornerEvenEvidence {
            block_seeds: &seeds_ok,
            slow_hold_0x: 150,
            slow_hold_1x: 149,
            slow_b1_1x: 0,
            live_ripple_track_err: 0.002,
        };
        let v = check_corner_even_admissible(&CORNER_EVEN_POLICY, &good);
        assert!(v.admissible && v.tt_budget_unchanged && v.seeds_ok && v.block_g_ok);
        assert!((v.min_block_g_rel - 0.9980).abs() < 1e-12);
        let mut bad_g = seeds_ok;
        bad_g[1].1[0][0] = 0.9899;
        assert!(
            !check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    block_seeds: &bad_g,
                    ..good
                }
            )
            .admissible
        );
        let mut bad_fn = seeds_ok;
        bad_fn[2].0 = false;
        assert!(
            !check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    block_seeds: &bad_fn,
                    ..good
                }
            )
            .admissible
        );
        assert!(
            !check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    block_seeds: &seeds_ok[..2],
                    ..good
                }
            )
            .admissible
        );
        assert!(
            !check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    slow_hold_1x: 147,
                    ..good
                }
            )
            .admissible
        );
        assert!(
            !check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    slow_b1_1x: 1,
                    ..good
                }
            )
            .admissible
        );
        assert!(
            !check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    live_ripple_track_err: 0.011,
                    ..good
                }
            )
            .admissible
        );
        let mut tampered = CORNER_EVEN_POLICY;
        tampered.tt_frozen_cell_budget[0] = 0.60;
        let vt = check_corner_even_admissible(&tampered, &good);
        assert!(!vt.admissible && !vt.tt_budget_unchanged);
        // Antipodal differential odd-harmonic sampling cancels arbitrary even harmonics identically.
        let ev = [
            Cx::polar(1.57e-3, -2.87),
            Cx::polar(1.09e-3, 0.54),
            Cx::polar(0.36e-3, -2.65),
        ];
        let v_odd = |th: f64| 0.35 * (th - 0.2).cos() + 0.08 * (3.0 * th + 0.5).cos();
        let v_ev = |th: f64| {
            EVENS
                .iter()
                .zip(ev)
                .map(|(&k, x)| (x * Cx::polar(1.0, k as f64 * th)).re)
                .sum::<f64>()
        };
        for q in 0..16 {
            let th = std::f64::consts::TAU * q as f64 / 16.0;
            let a = 0.30 + v_odd(th) + v_ev(th);
            let b = 0.30 + v_odd(th + std::f64::consts::PI) + v_ev(th + std::f64::consts::PI);
            assert!((antipodal_odd_sample(a, b) - v_odd(th)).abs() < 1e-14);
        }
    }
}
