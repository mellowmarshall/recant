//! Pinned live `ngspice 45.2` BSIM-CMG OSDI tables for issue #1537 (Refs #586)
//! Part 3:
//! - Part 3A: Live BSIM-CMG `tgate` corner stage `τ(cond) = R_on_max(cond) * C_stage`
//!   (`C_stage = 1.036296 fF` held fixed at LVT TT data across corners, ignoring
//!   smaller corner/T capacitance drift; `LVT TT data τ = 9.853 ps`) across all 5
//!   `BOUNDING_CORNERS` × 2 picks (`10` points). Cold temperature inversion
//!   pushes `SS −40 °C` to `153.41 ps` (`3.205× SRAM TT`) on `10 MHz 0.70 V`
//!   and `1,433.60 ps` (`7.435× SRAM TT`, `145.5× LVT data`) on `1 MHz 0.60 V`.
//! - Part 3B: Deterministic envelope-model sweeps (`150` runs/corner = `600`/pick)
//!   under corner-matched `τ`, `sramTT-vs-cor`, and `lvtTT-vs-cor`, judged on both
//!   frozen `TT` margins and Part 1 corner margins. Two structural failure modes:
//!   1. `SS −40 °C` TT-vs-corner mismatch fails `0/150` relock & hold (`b1 = 153,600`)
//!      on both picks because absolute `(ωτ)²` reaches `6.57e-3–7.53e-3`
//!      (`Δ(ωτ)² ≈ 6.45e-3–6.80e-3` above SRAM TT's `1.2e-4–7.3e-4`, driving
//!      susceptance drop at `k=9` + `3.2×–7.4×` damping). Corner-matched `τ`
//!      restores TT-margin hold to `149/150` (`10 MHz`; 1 outlier with
//!      `min_within = 0`, `longest = 1024`, `max_s = 1.1235`) and `150/150`
//!      (`1 MHz`) (`594/600` and `590/600` across all 4 corners).
//!   2. Judging against Part 1 hot `125 °C` corner margins exposes severe amplitude-
//!      margin shrinkage (`1 MHz` `k3` amp `0.2%`, `0.15× = 0.03%`): `1 MHz` `SS/FF
//!      125 °C` collapses to `0/150` hold even when corner-matched (`max_s = 1.49–1.66`);
//!      `10 MHz` `SS/FF 125 °C` drops to `15/150` and `66/150` matched.
//! - Part 3C: Live `ngspice 45.2` `6,144`-cycle validation (`32` runs = `12,272`
//!   unique 16-cycle segments across `SS −40 °C` and `FF 125 °C`, unseen `seeds
//!   15..17`; segments bypass the deck ledger) confirms both failure modes directly:
//!   all 20 corner-matched runs hold `1024/1024` on TT margins (`0` `b1` fails),
//!   all 6 `SS −40 °C` TT-mismatch runs fail `0/1024` (`held = None`, `b1 = 1024`,
//!   `max_s = 6.71–10.07` TT / `11.40–14.53` COR), and all 8 `1 MHz FF 125 °C`
//!   runs (`5/5` matched + `3/3` TT-mismatch) fail corner-margin hold
//!   (`136–311/1024`, `rel = false`, `max_s = 0.495–1.587`) despite `8/8` holding
//!   `>= 996/1024` (`7/8` at `1024/1024`) on TT margins.

use crate::bank_corner_relock::{CornerTau, RelockSummary};
use crate::bank_corner_relock_run::LiveRelockResult;

/// Pinned Part 3A live BSIM-CMG `tgate` `[r_min, r_mid, r_max, v_in_worst, tau_ps]`,
/// `[pick][BOUNDING_CORNERS]`.
pub const PINNED_CORNER_TAUS: [[[f64; 5]; 5]; 2] = [
    [
        [6694.44, 44857.25, 46188.31, 0.34, 47.8648],
        [7341.53, 111163.23, 148038.42, 0.32, 153.4116],
        [9447.01, 36127.74, 36283.55, 0.36, 37.6005],
        [4916.69, 64872.21, 75372.32, 0.33, 78.1080],
        [6325.81, 20366.91, 20568.64, 0.37, 21.3152],
    ],
    [
        [8483.71, 137245.43, 186070.09, 0.27, 192.8237],
        [9595.08, 688117.11, 1383386.28, 0.27, 1433.5975],
        [11967.39, 70342.73, 74499.83, 0.28, 77.2039],
        [6093.50, 425379.86, 661973.71, 0.28, 686.0006],
        [7744.24, 40539.02, 41632.56, 0.28, 43.1437],
    ],
];

/// Compact pinned [`RelockSummary`] tuple:
/// `(hold_ok, relock_ok, longest_out, min_within, max_share, band_1st_fails)`.
pub type SweepPin = (usize, usize, usize, usize, f64, usize);

/// Pinned Part 3B `TT 25 °C` baseline sweeps (`[sramTT-base, lvtTT-base]`), `[pick][2]`.
pub const PINNED_TT_BASE_SWEEP: [[SweepPin; 2]; 2] = [
    [
        (150, 135, 0, 1024, 0.1403, 0),
        (145, 116, 96, 928, 0.1800, 0),
    ],
    [
        (147, 127, 44, 980, 0.1662, 0),
        (145, 114, 100, 924, 0.1659, 0),
    ],
];

/// Pinned Part 3B corner sweeps judged on frozen `TT` margins,
/// `[pick][extreme_corner][mode: 0=matched, 1=sramTT-vs-cor, 2=lvtTT-vs-cor]`.
pub const PINNED_CORNER_SWEEP_TT: [[[SweepPin; 3]; 4]; 2] = [
    [
        [
            (149, 138, 1024, 0, 1.1235, 0),
            (0, 0, 1024, 0, 8.5754, 153600),
            (0, 0, 1024, 0, 20.7081, 153600),
        ],
        [
            (148, 137, 32, 992, 0.1559, 0),
            (148, 126, 106, 918, 0.1921, 0),
            (148, 129, 119, 905, 0.1839, 0),
        ],
        [
            (150, 143, 0, 1024, 0.1451, 0),
            (150, 135, 0, 1024, 0.1331, 0),
            (40, 142, 841, 121, 0.5950, 769),
        ],
        [
            (147, 129, 227, 797, 0.1894, 0),
            (140, 109, 217, 807, 0.1967, 0),
            (146, 120, 147, 877, 0.1910, 0),
        ],
    ],
    [
        [
            (150, 136, 0, 1024, 0.1359, 0),
            (0, 0, 1024, 0, 10.1210, 153600),
            (0, 0, 1024, 0, 14.2083, 153600),
        ],
        [
            (147, 117, 121, 875, 0.1737, 0),
            (146, 94, 109, 879, 0.1692, 0),
            (148, 85, 106, 918, 0.1847, 0),
        ],
        [
            (150, 141, 0, 1024, 0.1461, 0),
            (140, 141, 224, 731, 0.2200, 0),
            (21, 142, 1024, 0, 0.9704, 830),
        ],
        [
            (143, 117, 167, 857, 0.2031, 0),
            (140, 79, 362, 662, 0.3193, 0),
            (145, 113, 117, 844, 0.1815, 0),
        ],
    ],
];

/// Pinned Part 3B corner sweeps judged on Part 1 corner margins,
/// `[pick][extreme_corner][mode: 0=matched, 1=sramTT-vs-cor, 2=lvtTT-vs-cor]`.
pub const PINNED_CORNER_SWEEP_COR: [[[SweepPin; 3]; 4]; 2] = [
    [
        [
            (92, 125, 1024, 0, 1.1235, 0),
            (0, 0, 1024, 0, 14.5782, 153600),
            (0, 0, 1024, 0, 35.2037, 153600),
        ],
        [
            (15, 56, 371, 423, 0.3334, 0),
            (27, 38, 459, 340, 0.3392, 0),
            (14, 32, 580, 390, 0.3695, 0),
        ],
        [
            (148, 143, 131, 890, 0.1802, 0),
            (150, 135, 0, 1024, 0.1489, 0),
            (29, 142, 841, 42, 0.5950, 769),
        ],
        [
            (66, 92, 459, 523, 0.4025, 0),
            (54, 49, 473, 476, 0.3608, 0),
            (68, 71, 303, 404, 0.3205, 0),
        ],
    ],
    [
        [
            (134, 136, 117, 858, 0.2035, 0),
            (0, 0, 1024, 0, 13.8498, 153600),
            (0, 0, 1024, 0, 19.4429, 153600),
        ],
        [
            (0, 0, 1024, 0, 1.6631, 0),
            (0, 4, 1024, 0, 1.6014, 0),
            (0, 10, 1011, 6, 1.3709, 0),
        ],
        [
            (150, 141, 0, 1024, 0.1499, 0),
            (136, 141, 259, 616, 0.2785, 0),
            (15, 143, 1024, 0, 0.9704, 830),
        ],
        [
            (0, 0, 1024, 0, 1.4876, 0),
            (0, 4, 1016, 8, 2.0360, 0),
            (0, 5, 1024, 0, 1.4120, 0),
        ],
    ],
];

/// Compact pinned Part 3C judgment tuple:
/// `(within, longest, relock_ok, max_share, band_1st_fails)`.
pub type LiveJudgePin = (usize, usize, bool, f64, usize);

/// Pinned Part 3C live `ngspice 45.2` `6,144`-cycle slow-loop results across the
/// 32-run [`crate::bank_corner_relock_run::live_relock_matrix`]:
/// `(held, tt_judgment, corner_judgment)`.
pub const PINNED_LIVE_RELOCK: [(Option<usize>, LiveJudgePin, LiveJudgePin); 32] = [
    (
        Some(511),
        (1024, 0, true, 0.0801, 0),
        (992, 26, true, 0.1602, 0),
    ),
    (
        Some(2271),
        (1024, 0, true, 0.0723, 0),
        (1003, 21, true, 0.1638, 0),
    ),
    (
        Some(2239),
        (1024, 0, true, 0.0604, 0),
        (1024, 0, true, 0.1368, 0),
    ),
    (
        Some(2175),
        (1024, 0, true, 0.0748, 0),
        (998, 19, true, 0.1617, 0),
    ),
    (
        Some(2431),
        (1024, 0, true, 0.0666, 0),
        (1022, 2, true, 0.1509, 0),
    ),
    (
        None,
        (0, 1024, false, 8.1395, 1024),
        (0, 1024, false, 13.8372, 1024),
    ),
    (
        None,
        (0, 1024, false, 6.7084, 1024),
        (0, 1024, false, 11.4042, 1024),
    ),
    (
        None,
        (0, 1024, false, 8.5463, 1024),
        (0, 1024, false, 14.5288, 1024),
    ),
    (
        Some(543),
        (1024, 0, true, 0.0997, 0),
        (960, 64, false, 0.1652, 0),
    ),
    (
        Some(2591),
        (1024, 0, true, 0.1058, 0),
        (994, 30, true, 0.1594, 0),
    ),
    (
        Some(2911),
        (1024, 0, true, 0.1000, 0),
        (1024, 0, true, 0.1186, 0),
    ),
    (
        Some(2399),
        (1024, 0, true, 0.1087, 0),
        (1024, 0, true, 0.1237, 0),
    ),
    (
        Some(2623),
        (1024, 0, true, 0.0880, 0),
        (869, 102, true, 0.1869, 0),
    ),
    (
        Some(2399),
        (1024, 0, true, 0.1188, 0),
        (852, 70, true, 0.1782, 0),
    ),
    (
        Some(3391),
        (1024, 0, true, 0.1226, 0),
        (810, 214, false, 0.2605, 0),
    ),
    (
        Some(3039),
        (1023, 1, true, 0.1505, 0),
        (849, 145, false, 0.1964, 0),
    ),
    (
        Some(703),
        (1024, 0, true, 0.0499, 0),
        (1024, 0, true, 0.0785, 0),
    ),
    (
        Some(2303),
        (1024, 0, true, 0.0561, 0),
        (1024, 0, true, 0.1165, 0),
    ),
    (
        Some(2495),
        (1024, 0, true, 0.0472, 0),
        (1024, 0, true, 0.1006, 0),
    ),
    (
        Some(2335),
        (1024, 0, true, 0.1423, 0),
        (1024, 0, true, 0.1423, 0),
    ),
    (
        Some(2591),
        (1024, 0, true, 0.0388, 0),
        (1024, 0, true, 0.0854, 0),
    ),
    (
        None,
        (0, 1024, false, 10.0320, 1024),
        (0, 1024, false, 13.7280, 1024),
    ),
    (
        None,
        (0, 1024, false, 8.8096, 1024),
        (0, 1024, false, 12.0553, 1024),
    ),
    (
        None,
        (0, 1024, false, 10.0684, 1024),
        (0, 1024, false, 13.7778, 1024),
    ),
    (
        Some(703),
        (1024, 0, true, 0.0995, 0),
        (209, 475, false, 0.8010, 0),
    ),
    (
        Some(2719),
        (1024, 0, true, 0.1030, 0),
        (162, 345, false, 0.8549, 0),
    ),
    (
        Some(2751),
        (1024, 0, true, 0.0820, 0),
        (217, 249, false, 0.4951, 0),
    ),
    (
        Some(3135),
        (1024, 0, true, 0.0893, 0),
        (147, 522, false, 0.7937, 0),
    ),
    (
        Some(3135),
        (1024, 0, true, 0.0922, 0),
        (159, 628, false, 1.1986, 0),
    ),
    (
        Some(1887),
        (996, 28, true, 0.1579, 0),
        (304, 264, false, 0.7459, 0),
    ),
    (
        Some(3167),
        (1024, 0, true, 0.0711, 0),
        (311, 276, false, 0.8449, 0),
    ),
    (
        Some(3679),
        (1024, 0, false, 0.1221, 0),
        (136, 483, false, 1.5870, 0),
    ),
];

fn assert_sweep_eq(got: RelockSummary, want: SweepPin, tag: &str) {
    assert_eq!(got.total, 150, "{tag} total");
    assert_eq!(got.hold_ok, want.0, "{tag} hold_ok");
    assert_eq!(got.relock_ok, want.1, "{tag} relock_ok");
    assert_eq!(got.longest_out, want.2, "{tag} longest_out");
    assert_eq!(got.min_within, want.3, "{tag} min_within");
    assert!(
        (got.max_share - want.4).abs() < 2e-4,
        "{tag} max_share {} != {}",
        got.max_share,
        want.4
    );
    assert_eq!(got.band_1st_fails, want.5, "{tag} band_1st_fails");
}

fn assert_judge_eq(got: LiveJudgePin, want: LiveJudgePin, tag: &str) {
    assert_eq!(got.0, want.0, "{tag} within");
    assert_eq!(got.1, want.1, "{tag} longest");
    assert_eq!(got.2, want.2, "{tag} relock_ok");
    assert!(
        (got.3 - want.3).abs() < 2e-4,
        "{tag} max_share {} != {}",
        got.3,
        want.3
    );
    assert_eq!(got.4, want.4, "{tag} band_1st_fails");
}

/// Assert all 10 Part 3A [`CornerTau`] values match pinned live `ngspice 45.2` values.
pub fn assert_part3a_taus(taus: &[[CornerTau; 5]; 2]) {
    for pick in 0..2 {
        for ci in 0..5 {
            let g = taus[pick][ci];
            let [rmin, rmid, rmax, vin, tau_ps] = PINNED_CORNER_TAUS[pick][ci];
            let tag = format!(
                "part3a p={pick} ci={ci} ({} {})",
                g.cond.corner, g.cond.temp
            );
            assert!((g.r_on_min_ohm - rmin).abs() < 0.05, "{tag} r_min");
            assert!((g.r_on_mid_ohm - rmid).abs() < 0.05, "{tag} r_mid");
            assert!((g.r_on_max_ohm - rmax).abs() < 0.05, "{tag} r_max");
            assert!((g.v_in_worst_v - vin).abs() < 1e-4, "{tag} v_in");
            assert!((g.tau_s * 1e12 - tau_ps).abs() < 2e-4, "{tag} tau_ps");
        }
    }
}

/// Assert a Part 3B `TT 25 °C` baseline sweep (`mode: 0=sramTT-base, 1=lvtTT-base`).
pub fn assert_part3b_tt_base(pick: usize, mode: usize, got: RelockSummary) {
    assert_sweep_eq(
        got,
        PINNED_TT_BASE_SWEEP[pick][mode],
        &format!("part3b tt p={pick} m={mode}"),
    );
}

/// Assert a Part 3B extreme-corner sweep (`mode: 0=matched, 1=sramTT-vs-cor, 2=lvtTT-vs-cor`).
pub fn assert_part3b_corner(
    pick: usize,
    ci: usize,
    mode: usize,
    got_tt: RelockSummary,
    got_cor: RelockSummary,
) {
    assert_sweep_eq(
        got_tt,
        PINNED_CORNER_SWEEP_TT[pick][ci][mode],
        &format!("part3b TT p={pick} ci={ci} m={mode}"),
    );
    assert_sweep_eq(
        got_cor,
        PINNED_CORNER_SWEEP_COR[pick][ci][mode],
        &format!("part3b COR p={pick} ci={ci} m={mode}"),
    );
}

/// Assert all 32 Part 3C live `ngspice 45.2` slow-loop runs match pinned values.
pub fn assert_part3c_results(res: &[LiveRelockResult]) {
    assert_eq!(res.len(), PINNED_LIVE_RELOCK.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_RELOCK).enumerate() {
        let tag = format!("part3c run={i:02}");
        assert_eq!(g.held, w.0, "{tag} held");
        assert_judge_eq(g.tt, w.1, &format!("{tag} TT"));
        assert_judge_eq(g.corner, w.2, &format!("{tag} COR"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_trace::Stage;

    #[test]
    fn part3_pinned_tau_sweep_and_live_invariants() {
        let stage = Stage::of_data().unwrap();
        for p in 0..2 {
            // tau_ps matches R_on_max * C_stage; SS -40 C is slowest and FF 125 C is fastest.
            for &[rmin, rmid, rmax, _, tau_ps] in &PINNED_CORNER_TAUS[p] {
                assert!(rmin < rmid && rmid <= rmax);
                assert!((rmax * stage.c * 1e12 - tau_ps).abs() < 2e-4);
            }
            assert!(PINNED_CORNER_TAUS[p][1][4] > PINNED_CORNER_TAUS[p][3][4]);
            assert!(PINNED_CORNER_TAUS[p][3][4] > PINNED_CORNER_TAUS[p][0][4]);
            assert!(PINNED_CORNER_TAUS[p][0][4] > PINNED_CORNER_TAUS[p][2][4]);
            assert!(PINNED_CORNER_TAUS[p][2][4] > PINNED_CORNER_TAUS[p][4][4]);
            // SS -40 C TT mismatch collapses 0/150 on both picks; matched recovers >=149/150 TT.
            assert_eq!(PINNED_CORNER_SWEEP_TT[p][0][1].0, 0);
            assert_eq!(PINNED_CORNER_SWEEP_TT[p][0][1].5, 153600);
            assert_eq!(PINNED_CORNER_SWEEP_TT[p][0][2].0, 0);
            assert!(PINNED_CORNER_SWEEP_TT[p][0][0].0 >= 149);
            // 1 MHz 125 C corner-margin hold collapses 0/150 even when matched.
            if p == 1 {
                assert_eq!(PINNED_CORNER_SWEEP_COR[1][1][0].0, 0);
                assert_eq!(PINNED_CORNER_SWEEP_COR[1][3][0].0, 0);
            }
        }
        // Live 32-run matrix: all 20 matched runs hold 1024/1024 on TT margins;
        // all 6 SS -40 C TT-mismatch runs fail 0/1024 with held=None & b1=1024.
        let matched_idx = [
            0, 1, 2, 3, 4, 8, 9, 10, 11, 12, 16, 17, 18, 19, 20, 24, 25, 26, 27, 28,
        ];
        for i in matched_idx {
            assert!(PINNED_LIVE_RELOCK[i].0.is_some());
            assert_eq!(PINNED_LIVE_RELOCK[i].1.0, 1024);
            assert_eq!(PINNED_LIVE_RELOCK[i].1.4, 0);
        }
        for i in [5, 6, 7, 21, 22, 23] {
            assert_eq!(PINNED_LIVE_RELOCK[i].0, None);
            assert_eq!(PINNED_LIVE_RELOCK[i].1.0, 0);
            assert_eq!(PINNED_LIVE_RELOCK[i].1.4, 1024);
        }
        for row in &PINNED_LIVE_RELOCK[24..] {
            assert!(!row.2.2);
            assert!(row.2.0 < 350);
        }
    }
}
