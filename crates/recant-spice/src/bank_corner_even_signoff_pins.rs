//! Pinned live `ngspice 45.2` BSIM-CMG OSDI tables for issue #1601 (Refs #586)
//! Part 1 (corner even-trap 8-phase cancellation physics, multi-seed block
//! admissibility, and slow-loop even-ripple immunity):
//! - **8-phase signed single-cell cancellation (`10` vectors, `ph = 0..8`):**
//!   Every positive worst-phase single-cell rise (`+0.2645×..+1.7962×` own `2°`
//!   cost) is paired with a nearly equal-and-opposite negative best-phase drop
//!   (`-0.2370×..-1.9800×`, both confirmed at `tick/3200`), driving the 8-phase
//!   `tick/400` signed mean `(1/8) Σ_a r_a` down to `-0.3179×..+0.0413×`
//!   (`-0.0661..+0.0006 pt`), qualitatively consistent in magnitude with
//!   8-phase block `Pattern::Random` `Δkept/del0` (`-0.1365..+0.0136 pt`; note
//!   the sign flip on `1M SS 125 °C Code(169)`: `-0.0073` vs `+0.0136 pt`, and
//!   `~2.3×` ratio on `1M FF 125 °C Code(0)`: `-0.0597` vs `-0.1365 pt`).
//! - **Multi-seed (`Seeded(1..=3)`) 8-phase block admissibility (all `7`
//!   breaching vectors):** All `21/21` runs pass `functional() == true`
//!   (`used = 0.3846..0.4286`) with worst-seed `#142 G_rel >= 0.998184`
//!   (`<= 0.182%` drop, strictly inside `>= 0.99`); `1 MHz 125 °C Code(0)`
//!   stays `> 1.0001` across all `3` seeds (`Δkept = -0.052 / -0.138 pt`),
//!   confirming negative 8-phase leakage perturbation rather than single-seed
//!   noise.
//! - **Slow-loop even-ripple breach on current single-ended 1-bit comparators
//!   (disclosed honestly):** Live `segment_with_even` tracks `k = 2, 4, 6`
//!   target ripple within `0.064%–0.524%` (`< 1%`) across the `1,024`-cycle
//!   steady tail (`1.27%–8.36%` peak on cycle 0 halves from `1×` to `2×`,
//!   proving fixed additive odd-transient DFT leakage). However, unchopped `1×`
//!   worst-rail corner even ripple (`1.23–1.57 mV` `k=2`, larger than `σ_comp`
//!   and odd-harmonic hold errors) rectifies through single-ended `Slow::decide_at`,
//!   collapsing `150`-run `TT` hold from `148–150/150` to `7/150` (`10M SS -40`),
//!   `1/150` (`10M FF 125`), `45/150` (`1M SS -40`), and `0/150` (`1M FF 125`).
//!   Live `ngspice 45.2` confirms TT collapse on `3/4` `1×` corners (`963/1024`,
//!   `761/1024`, `370/1024`), while `1M SS -40 1×` holds `1024/1024` TT
//!   (`ms = 0.1478`, vs `45/150` in model) yet collapses to `36/1024` on corner
//!   margins (`ms = 0.3150`); both `2×` runs collapse to `0/1024, b1 = 1024`.
//!   Thus `CORNER_EVEN_POLICY` (`FROZEN_EVEN_BUDGET = [0.50, 0.45]×` untouched)
//!   passes `block_g_ok` and `ripple_fidelity_ok` on all `7/7` breaching vectors
//!   yet honestly flags `slow_loop_immune = false` (`admissible = false`) until
//!   antipodal differential odd-harmonic strobing `(v(θ) − v(θ + π))/2` or
//!   `[0, 2, 4, 6]` phase-rotated copies eliminate even ripple before the
//!   1-bit comparator.

use crate::bank::Cx;
use crate::bank_corner_even_signoff::{EvenCancelRow, MultiSeedEvenRow};
use crate::bank_corner_even_slow_run::{EvenRippleModelRow, LiveEvenSlowResult};
use crate::bank_corner_relock::RelockSummary;
use crate::bank_trap_cap::CapCode;

const C169: CapCode = CapCode::Code(169);
const C0: CapCode = CapCode::Code(0);

/// Compact Part 1.2 8-phase signed single-cell cancellation pin:
/// `(pick, ci, leaky, code, worst_ph, best_ph, worst_3200_x, best_3200_x, signed_mean_x, signed_mean_pt, clamped_mean_x, block_dkept_pt)`.
pub type EvenCancelPin = (
    usize,
    usize,
    bool,
    CapCode,
    usize,
    usize,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
);

/// Pinned Part 1.2 8-phase cancellation table (`10` true corner-derived vectors).
pub const PINNED_EVEN_CANCEL: [EvenCancelPin; 10] = [
    (
        0, 0, false, C169, 1, 4, 0.2645, -0.2370, 0.0276, 0.00017, 0.0963, -0.00582,
    ),
    (
        1, 0, false, C169, 2, 5, 0.6662, -0.6170, 0.0329, 0.00022, 0.1822, -0.00484,
    ),
    (
        0, 1, false, C169, 2, 5, 0.6372, -0.8883, -0.0339, -0.00349, 0.2144, 0.00266,
    ),
    (
        1, 1, false, C169, 2, 0, 1.4433, -1.9800, -0.0517, -0.00729, 0.5297, 0.01362,
    ),
    (
        1, 1, true, C0, 6, 0, 1.7962, -1.4262, -0.0708, -0.00998, 0.4875, -0.05118,
    ),
    (
        0, 2, false, C169, 2, 5, 0.4225, -0.3333, 0.0394, 0.00054, 0.1156, -0.00745,
    ),
    (
        1, 2, false, C169, 2, 5, 0.7283, -0.6609, 0.0413, 0.00062, 0.1954, -0.00512,
    ),
    (
        0, 3, false, C169, 2, 5, 0.4920, -0.8570, -0.0778, -0.01402, 0.1572, -0.00488,
    ),
    (
        1, 3, false, C169, 6, 5, 0.7638, -1.8662, -0.3179, -0.06609, 0.2704, -0.07148,
    ),
    (
        1, 3, true, C0, 6, 4, 1.3557, -1.5857, -0.2873, -0.05972, 0.3266, -0.13647,
    ),
];

/// Pinned worst-rail (`φ5`) trimmed `[V_2, V_4, V_6]` `(re, im)` volt phasors,
/// `[pick][0=SS -40 °C, 1=FF 125 °C]`.
pub const PINNED_WORST_EVEN_PHASORS: [[[(f64, f64); 3]; 2]; 2] = [
    [
        [
            (-1.409_849e-3, -4.447_297e-4),
            (6.893_814e-4, 2.895_751e-4),
            (-2.745_813e-4, -1.296_000e-4),
        ],
        [
            (-1.422_270e-3, -4.734_030e-4),
            (8.103_179e-4, 3.929_503e-4),
            (-2.948_500e-4, -1.640_938e-4),
        ],
    ],
    [
        [
            (-1.170_811e-3, -3.770_352e-4),
            (5.406_702e-4, 2.471_121e-4),
            (-2.032_724e-4, -1.121_012e-4),
        ],
        [
            (-1.510_593e-3, -4.217_337e-4),
            (9.292_686e-4, 5.605_098e-4),
            (-3.210_526e-4, -1.720_401e-4),
        ],
    ],
];

/// Convert [`PINNED_WORST_EVEN_PHASORS`] into `[pick][0=SS -40, 1=FF 125]` `[Cx; 3]`.
pub fn pinned_worst_even_cx() -> [[[Cx; 3]; 2]; 2] {
    PINNED_WORST_EVEN_PHASORS.map(|p| p.map(|c| c.map(|(re, im)| Cx::new(re, im))))
}

/// Compact Part 1.3 multi-seed (`Seeded(1..=3)`) 8-phase block pin:
/// `(pick, ci, leaky, used, dkept_pt[3], worst_g_rel, g_rel_each_lo[3], g_rel_shared_lo[3])`.
pub type MultiSeedPin = (usize, usize, bool, f64, [f64; 3], f64, [f64; 3], [f64; 3]);

/// Pinned Part 1.3 multi-seed (`Seeded(1..=3)`) table (all `7` breaching vectors).
pub const PINNED_MULTISEED_EVENS: [MultiSeedPin; 7] = [
    (
        1,
        0,
        false,
        0.4123,
        [-0.00497, -0.00482, -0.00479],
        0.999435,
        [0.999466, 0.999435, 0.999445],
        [0.999896, 0.999862, 0.999867],
    ),
    (
        0,
        1,
        false,
        0.4094,
        [0.00267, 0.00291, 0.00248],
        0.998661,
        [0.998693, 0.998661, 0.998709],
        [0.998811, 0.998779, 0.998826],
    ),
    (
        1,
        1,
        false,
        0.4191,
        [0.01412, 0.01429, 0.01312],
        0.998184,
        [0.998201, 0.998184, 0.998237],
        [0.998201, 0.998184, 0.998237],
    ),
    (
        1,
        1,
        true,
        0.3852,
        [-0.05239, -0.05130, -0.05200],
        1.000106,
        [1.000139, 1.000106, 1.000143],
        [1.000139, 1.000106, 1.000143],
    ),
    (
        1,
        2,
        false,
        0.4153,
        [-0.00524, -0.00500, -0.00505],
        0.999117,
        [0.999153, 0.999117, 0.999136],
        [0.999503, 0.999465, 0.999482],
    ),
    (
        1,
        3,
        false,
        0.4286,
        [-0.07186, -0.07111, -0.07222],
        0.998339,
        [0.998378, 0.998339, 0.998415],
        [0.998378, 0.998339, 0.998415],
    ),
    (
        1,
        3,
        true,
        0.3846,
        [-0.13915, -0.13730, -0.13736],
        1.000563,
        [1.000617, 1.000563, 1.000594],
        [1.000617, 1.000563, 1.000594],
    ),
];

/// Compact `(hold_ok, longest_out, max_share, band_1st_fails)` tuple.
pub type RippleModelPin = (usize, usize, f64, usize);

/// Pinned Part 1.4 `150`-run slow-loop even-ripple model sweeps (`[0×, 1×, 2×]`) on
/// `[10M SS-40, 10M FF125, 1M SS-40, 1M FF125]`: `(tt_pins, cor_pins)`.
pub const PINNED_EVEN_RIPPLE_MODEL: [([RippleModelPin; 3], [RippleModelPin; 3]); 4] = [
    (
        [
            (150, 0, 0.1315, 0),
            (7, 573, 0.2674, 0),
            (0, 1024, 0.4619, 42890),
        ],
        [
            (86, 175, 0.2598, 0),
            (0, 1024, 0.6056, 0),
            (0, 1024, 1.0461, 42890),
        ],
    ),
    (
        [
            (148, 120, 0.1601, 0),
            (1, 670, 0.2861, 0),
            (0, 1024, 0.5602, 147748),
        ],
        [
            (140, 428, 0.3024, 0),
            (0, 995, 0.3530, 0),
            (0, 1024, 0.6333, 147748),
        ],
    ),
    (
        [
            (150, 0, 0.1312, 0),
            (45, 760, 0.2017, 0),
            (0, 1024, 0.3973, 3378),
        ],
        [
            (130, 189, 0.2261, 0),
            (0, 1024, 0.4299, 0),
            (0, 1024, 0.8468, 3378),
        ],
    ),
    (
        [
            (149, 45, 0.1597, 0),
            (0, 1024, 0.2972, 0),
            (0, 1024, 0.8341, 153600),
        ],
        [
            (0, 1024, 1.1321, 0),
            (0, 1024, 1.6880, 0),
            (0, 1024, 2.5497, 153600),
        ],
    ),
];

/// Compact Part 1.4 live `ngspice 45.2` even-ripple slow-loop pin:
/// `(held, tail_trk_max, full_trk_max, tail_band, (tt_w, tt_l, tt_ms, tt_b1), (cor_w, cor_l, cor_ms, cor_b1))`.
pub type LiveEvenSlowPin = (
    Option<usize>,
    f64,
    f64,
    f64,
    (usize, usize, f64, usize),
    (usize, usize, f64, usize),
);

/// Pinned Part 1.4 live `ngspice 45.2` `6,144`-cycle slow-loop even-ripple table (`6` runs).
pub const PINNED_LIVE_EVEN_SLOW: [LiveEvenSlowPin; 6] = [
    (
        Some(2367),
        4.9311e-3,
        7.4504e-2,
        0.00499,
        (963, 61, 0.1741, 0),
        (0, 1024, 0.3943, 0),
    ),
    (
        Some(2719),
        4.8518e-3,
        6.7513e-2,
        0.00589,
        (761, 104, 0.1715, 0),
        (599, 224, 0.1834, 0),
    ),
    (
        Some(2975),
        1.7930e-3,
        3.3758e-2,
        0.01538,
        (0, 1024, 0.4425, 1024),
        (0, 1024, 0.5160, 1024),
    ),
    (
        Some(2367),
        5.2436e-3,
        8.3583e-2,
        0.00460,
        (1024, 0, 0.1478, 0),
        (36, 988, 0.3150, 0),
    ),
    (
        Some(2591),
        2.5174e-3,
        5.3677e-2,
        0.00706,
        (370, 414, 0.2214, 0),
        (0, 1024, 0.4375, 0),
    ),
    (
        Some(3039),
        1.0929e-3,
        2.6840e-2,
        0.01882,
        (0, 1024, 0.5948, 1024),
        (0, 1024, 2.1718, 1024),
    ),
];

/// Assert all `10` Part 1.2 [`EvenCancelRow`] measurements match [`PINNED_EVEN_CANCEL`].
pub fn assert_part1_cancel(rows: &[EvenCancelRow]) {
    assert_eq!(rows.len(), PINNED_EVEN_CANCEL.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_EVEN_CANCEL).enumerate() {
        let tag = format!("s1-cancel row={i}");
        assert_eq!(
            (g.pick, g.corner_idx, g.leaky_code0, g.code),
            (w.0, w.1, w.2, w.3),
            "{tag}"
        );
        assert_eq!((g.worst_ph, g.best_ph), (w.4, w.5), "{tag} ph");
        assert!((g.worst_3200_x - w.6).abs() < 2e-4, "{tag} w3200");
        assert!((g.best_3200_x - w.7).abs() < 2e-4, "{tag} b3200");
        assert!((g.signed_mean_x - w.8).abs() < 2e-4, "{tag} mean_x");
        assert!((g.signed_mean_pt - w.9).abs() < 2e-5, "{tag} mean_pt");
        assert!((g.clamped_mean_x - w.10).abs() < 2e-4, "{tag} clamp_x");
        assert!((g.block_dkept_pt - w.11).abs() < 2e-5, "{tag} blk_dk");
    }
    let want_v = pinned_worst_even_cx();
    for (pick, p_arr) in want_v.iter().enumerate() {
        for (slot, ci) in [(0usize, 0usize), (1, 3)] {
            let r = rows
                .iter()
                .find(|x| x.pick == pick && x.corner_idx == ci && !x.leaky_code0)
                .unwrap();
            for q in 0..3 {
                assert!(
                    (r.worst_rail_v[q] - p_arr[slot][q]).abs() < 2e-8,
                    "p={pick} ci={ci} q={q}"
                );
            }
        }
    }
}

/// Assert all `7` Part 1.3 [`MultiSeedEvenRow`] measurements match [`PINNED_MULTISEED_EVENS`].
pub fn assert_part1_multiseed(rows: &[MultiSeedEvenRow]) {
    assert_eq!(rows.len(), PINNED_MULTISEED_EVENS.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_MULTISEED_EVENS).enumerate() {
        let tag = format!("s1-mseed row={i}");
        assert_eq!(
            (g.pick, g.corner_idx, g.leaky_code0),
            (w.0, w.1, w.2),
            "{tag}"
        );
        for s in 0..3 {
            assert!(g.seeds[s].functional, "{tag} s={s} functional");
            assert!((g.seeds[s].used - w.3).abs() < 2e-4, "{tag} s={s} used");
            assert!((g.dkept_pt[s] - w.4[s]).abs() < 2e-5, "{tag} s={s} dk");
            assert!(
                (g.seeds[s].g_rel[0][0] - w.6[s]).abs() < 2e-6,
                "{tag} s={s} each_lo"
            );
            assert!(
                (g.seeds[s].g_rel[1][0] - w.7[s]).abs() < 2e-6,
                "{tag} s={s} shared_lo"
            );
        }
        assert!((g.worst_g_rel - w.5).abs() < 2e-6, "{tag} worst_g");
    }
}

fn assert_rm_pin(got: RelockSummary, want: RippleModelPin, tag: &str) {
    assert_eq!(
        (got.total, got.hold_ok, got.longest_out, got.band_1st_fails),
        (150, want.0, want.1, want.3),
        "{tag}"
    );
    assert!(
        (got.max_share - want.2).abs() < 2e-4,
        "{tag} ms {} != {}",
        got.max_share,
        want.2
    );
}

/// Assert all `4 × 3` Part 1.4 deterministic even-ripple model sweeps match [`PINNED_EVEN_RIPPLE_MODEL`].
pub fn assert_part1_ripple_model(rows: &[EvenRippleModelRow]) {
    assert_eq!(rows.len(), PINNED_EVEN_RIPPLE_MODEL.len());
    for (i, (g, (wt, wc))) in rows.iter().zip(&PINNED_EVEN_RIPPLE_MODEL).enumerate() {
        for s in 0..3 {
            assert_rm_pin(g.tt[s], wt[s], &format!("s1-mod r={i} s={s} TT"));
            assert_rm_pin(g.cor[s], wc[s], &format!("s1-mod r={i} s={s} COR"));
        }
    }
}

/// Assert all `6` Part 1.4 live `ngspice 45.2` slow-loop even-ripple runs match [`PINNED_LIVE_EVEN_SLOW`].
pub fn assert_part1_live_even_slow(res: &[LiveEvenSlowResult]) {
    assert_eq!(res.len(), PINNED_LIVE_EVEN_SLOW.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_EVEN_SLOW).enumerate() {
        let tag = format!("s1-live-ev run={i} ({})", g.spec.label);
        let tail_mx = g.tail_track_err.into_iter().fold(0.0f64, f64::max);
        let full_mx = g.track_err.into_iter().fold(0.0f64, f64::max);
        assert_eq!(g.held, w.0, "{tag} held");
        assert!(
            tail_mx < 0.01 && (tail_mx - w.1).abs() < 2e-5,
            "{tag} tail_trk {tail_mx:e}"
        );
        assert!((full_mx - w.2).abs() < 2e-4, "{tag} full_trk {full_mx:e}");
        assert!((g.tail_max_band - w.3).abs() < 2e-5, "{tag} band");
        assert_eq!((g.tt.0, g.tt.1, g.tt.4), (w.4.0, w.4.1, w.4.3), "{tag} TT");
        assert!((g.tt.3 - w.4.2).abs() < 2e-4, "{tag} TT ms");
        assert_eq!(
            (g.corner.0, g.corner.1, g.corner.4),
            (w.5.0, w.5.1, w.5.3),
            "{tag} COR"
        );
        assert!((g.corner.3 - w.5.2).abs() < 2e-4, "{tag} COR ms");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_anchor::EVEN_BLOCK_G_DROP_MAX;
    use crate::bank_corner_even_policy::{
        CORNER_EVEN_POLICY, CornerEvenEvidence, check_corner_even_admissible,
    };

    #[test]
    fn part1_pinned_cancellation_multiseed_and_slow_ripple_invariants() {
        for r in &PINNED_EVEN_CANCEL {
            // Every positive worst phase pairs with a negative best phase, collapsing the signed mean.
            assert!(r.6 > 0.2 && r.7 < -0.2);
            assert!(r.8.abs() < 0.5 * r.6);
        }
        // All 7 breaching multi-seed vectors pass >= 0.99 across Seeded(1..=3); leaky Code(0) stays > 1.0.
        for r in &PINNED_MULTISEED_EVENS {
            assert!(r.5 >= 1.0 - EVEN_BLOCK_G_DROP_MAX);
            if r.2 {
                assert!(r.5 > 1.0 && r.4.iter().all(|&dk| dk < -0.05));
            }
        }
        // Live steady-tail ripple tracking < 1% on all 6 runs; cycle-0 leakage halves from 1x to 2x.
        for r in &PINNED_LIVE_EVEN_SLOW {
            assert!(r.1 < 0.01);
        }
        assert!((PINNED_LIVE_EVEN_SLOW[1].2 / PINNED_LIVE_EVEN_SLOW[2].2 - 2.0).abs() < 1e-3);
        assert!((PINNED_LIVE_EVEN_SLOW[4].2 / PINNED_LIVE_EVEN_SLOW[5].2 - 2.0).abs() < 1e-3);
        // Unmitigated single-ended 1x ripple fails CornerEvenPolicy's slow-loop immunity gate honestly.
        let seeds = [(true, [[0.998184, 0.999140]; 2]); 3];
        let v = check_corner_even_admissible(
            &CORNER_EVEN_POLICY,
            &CornerEvenEvidence {
                block_seeds: &seeds,
                slow_hold_0x: PINNED_EVEN_RIPPLE_MODEL[0].0[0].0,
                slow_hold_1x: PINNED_EVEN_RIPPLE_MODEL[0].0[1].0,
                slow_b1_1x: PINNED_EVEN_RIPPLE_MODEL[0].0[1].3,
                live_ripple_track_err: PINNED_LIVE_EVEN_SLOW[0].1,
            },
        );
        assert!(v.block_g_ok && v.ripple_fidelity_ok && !v.slow_loop_immune && !v.admissible);
    }
}
