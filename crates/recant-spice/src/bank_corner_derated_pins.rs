//! Pinned deterministic and live `ngspice 45.2` BSIM-CMG OSDI tables for
//! issue #1731 (Refs #586) Part 2 (`1 MHz` derated `FixedBankCtrlTt` `d286p`
//! `k3` post-hold characterization & retune across `SS/FF × {0.60 V 85 °C, 0.70 V 125 °C}`):
//! - **Stage A (`LOOP_SIG05`, `V_os = 1.0 mV, σ = 0.5 mV`) vs Stage B
//!   (`LOOP_SIG05_PELGROM`, `V_os = 0.5 mV, σ = 0.5 mV`, correcting `#1625`'s
//!   `4×`-noise / `1×`-offset mismatch at identical `σ = 0.5 mV` energy):**
//!   Lowering `off` (`0.625 -> 0.50`) worsens `k3` (`335 -> 224/600` Stage A)
//!   because spurious guard trips trigger `5×` floor-`1.0` step bursts.
//!   Raising `off: 0.625 -> 1.00` with `w_3 = 0.15` (`SCHED_060_DERATED`,
//!   keeping `GUARDED_060`'s `window = 16, on = 0.25, scale = 0.1875`) lifts
//!   Stage A to `493/600` (`100, 135, 125, 133`), and pairing with Pelgrom-
//!   matched `LOOP_SIG05_PELGROM` (`4.48×` higher small-signal chopped gain at
//!   the same `σ = 0.5 mV` `loop_energy_trade`) lifts Stage B to `520/600`
//!   (`116, 141, 126, 137`; Stage B beats Stage A on all `8/8` grid points).
//!   Row 6 (`w20-off100-s150`) scored `527/600` in Stage B (`+7` runs), but row 7
//!   (`der-w15-off100`) was selected from Stage A (`493` vs `473/600`), tighter
//!   `FF 85 °C` tail (`ms = 0.3662, l = 502` vs `0.5871, l = 910`), and keeping
//!   `GUARDED_060`'s `scale = 0.1875` unchanged.
//! - **Combined (`300`-run), strictly unseen holdout (`150`-run), `TT 25 °C`,
//!   and `Antipodal` compatibility:**
//!   On `MODEL_SETS_10` (`300`-run combined: `5` tuning + `5` unseen sets),
//!   (`LOOP_SIG05_PELGROM`, `SCHED_060_DERATED`) holds `1045/1200` (`87.1%`:
//!   `244, 273, 255, 273 / 300`); on the `5` strictly unseen sets
//!   (`MODEL_SETS_10[5..]`, `150`-run holdout) it holds `525/600` (`87.5%`:
//!   `128, 132, 129, 136 / 150`). On `TT 25 °C`, `150`-run hold rises from the
//!   `GUARDED_060 + LOOP` baseline (`147/150, l = 44`, `PINNED_ANTIPODAL_TT_REG`)
//!   to `150/150, l = 0`; the `300`-run `TT` check holds `299/300` with `l = 76`
//!   (`1` run exceeds `#1580`'s `l <= 55` threshold). Under `StrobeMode::Antipodal`
//!   (carrying `Δη_vs_base = -0.008889..-0.022222` at `1 MHz σ = 0.5 mV`), derated
//!   hold climbs to `551/600` (`91.8%`: `130, 145, 138, 138 / 150`), `TT_AP = 150/150, l = 0`.
//! - **Live `ngspice 45.2` `6,144`-cycle validation (`14` runs, `FixedBankCtrlTt`):**
//!   All `14/14` runs hold `1024/1024, l = 0` on `TT` margins (`ms <= 0.0922`),
//!   all `6/6` `0.70 V 125 °C` (`SS` + `FF`) runs hold `1024/1024` on corner
//!   margins, `2/2` `TT 25 °C` controls hold `1024/1024, rel = true`, and `3/4`
//!   previously failing `d286p` runs (`SS 85 °C`, `SS 125 °C`, `FF 125 °C`)
//!   close to `1024/1024` (`k3_max <= 0.0621%`). All `10/10` derated `1024/1024`
//!   corner closures have `rel = false` (extended post-first-lock out-of-margin
//!   spans of `405–1,025` cycles, up to `864` continuous cycles on `SS 85 °C`,
//!   before holding all `1,024` tail cycles). Two residual corner-margin `k3`
//!   slips remain at `0.60 V 85 °C`: `FF 85 °C d286p` (`925/1024, l = 99, ms = 0.1577,
//!   k3_max = 0.1104%` vs `0.105%` limit) and `SS 85 °C trim` (`731/1024, l = 293,
//!   ms = 0.2046, k3_max = 0.1023%` on the `0.075% = 0.095 mV` `k3` limit), giving
//!   `10/12` derated (`12/14` overall) `1024/1024` corner closure (`83.3%`,
//!   matching the `87.5%` unseen holdout rate).

use crate::bank_corner_derated_tune::DeratedWinnerChecks;
use crate::bank_corner_hot::HotSweepMetrics;
use crate::bank_corner_hot_pins::{HotModelPin, assert_hot_model_pin};
use crate::bank_corner_hot_signoff_run::LiveHotSignoffResult;

/// Pinned Stage A (`LOOP_SIG05`) `8`-candidate × `4`-corner `150`-run sweep.
pub const PINNED_DERATED_STAGE_A: [[HotModelPin; 4]; 8] = [
    [
        (14, 496, 0.4729, 0.0588),
        (58, 323, 0.2779, 0.0616),
        (46, 365, 0.5692, 0.0568),
        (99, 247, 0.2886, 0.0579),
    ],
    [
        (49, 651, 0.5649, 0.0627),
        (103, 515, 0.5858, 0.0654),
        (80, 596, 0.5842, 0.0692),
        (103, 399, 0.4163, 0.0613),
    ],
    [
        (40, 502, 0.8046, 0.0749),
        (55, 597, 0.4859, 0.0777),
        (59, 508, 0.6370, 0.0780),
        (70, 564, 0.6115, 0.0847),
    ],
    [
        (53, 552, 0.5301, 0.0531),
        (88, 526, 0.5534, 0.0621),
        (79, 486, 0.5167, 0.0587),
        (122, 465, 0.5774, 0.0581),
    ],
    [
        (78, 497, 0.5867, 0.0489),
        (122, 483, 0.5186, 0.0557),
        (91, 337, 0.3938, 0.0504),
        (128, 461, 0.4151, 0.0535),
    ],
    [
        (78, 711, 0.6092, 0.0470),
        (124, 408, 0.3416, 0.0463),
        (107, 329, 0.4287, 0.0456),
        (135, 313, 0.2692, 0.0465),
    ],
    [
        (89, 1024, 0.7931, 0.0465),
        (128, 459, 0.4674, 0.0447),
        (120, 447, 0.4774, 0.0445),
        (136, 598, 0.2932, 0.0467),
    ],
    [
        (100, 718, 0.3778, 0.0397),
        (135, 448, 0.5041, 0.0438),
        (125, 456, 0.3537, 0.0408),
        (133, 356, 0.3928, 0.0459),
    ],
];

/// Pinned Stage B (`LOOP_SIG05_PELGROM`) `8`-candidate × `4`-corner `150`-run sweep.
pub const PINNED_DERATED_STAGE_B: [[HotModelPin; 4]; 8] = [
    [
        (30, 436, 0.5862, 0.0495),
        (84, 283, 0.3549, 0.0538),
        (73, 420, 0.5491, 0.0487),
        (112, 297, 0.3431, 0.0525),
    ],
    [
        (83, 467, 0.6441, 0.0492),
        (97, 516, 0.5115, 0.0568),
        (89, 492, 0.7418, 0.0581),
        (108, 436, 0.5133, 0.0627),
    ],
    [
        (43, 466, 0.5909, 0.0690),
        (61, 442, 0.4832, 0.0752),
        (60, 503, 0.5385, 0.0709),
        (79, 424, 0.4074, 0.0683),
    ],
    [
        (67, 370, 0.4876, 0.0437),
        (113, 422, 0.4489, 0.0531),
        (104, 505, 0.4930, 0.0442),
        (128, 476, 0.3787, 0.0507),
    ],
    [
        (102, 381, 0.5716, 0.0413),
        (127, 494, 0.5319, 0.0498),
        (127, 484, 0.5881, 0.0473),
        (128, 487, 0.5174, 0.0555),
    ],
    [
        (101, 571, 0.5397, 0.0427),
        (133, 327, 0.3404, 0.0422),
        (129, 923, 0.8313, 0.0450),
        (137, 411, 0.4496, 0.0450),
    ],
    [
        (118, 399, 0.4295, 0.0357),
        (139, 910, 0.5871, 0.0443),
        (127, 400, 0.6745, 0.0414),
        (143, 502, 0.4807, 0.0415),
    ],
    [
        (116, 607, 0.4926, 0.0420),
        (141, 502, 0.3662, 0.0404),
        (126, 748, 0.7479, 0.0443),
        (137, 508, 0.3461, 0.0453),
    ],
];

/// Pinned `MODEL_SETS_10` (`300`-run combined: `5` tuning + `5` unseen sets)
/// for (`LOOP_SIG05_PELGROM`, `SCHED_060_DERATED`).
pub const PINNED_DERATED_COMBINED_300: [HotModelPin; 4] = [
    (244, 607, 0.6692, 0.0397),
    (273, 502, 0.3662, 0.0399),
    (255, 748, 0.7479, 0.0434),
    (273, 508, 0.4130, 0.0444),
];

/// Pinned `MODEL_SETS_10[5..]` (`150`-run strictly unseen holdout, `525/600 = 87.5%`)
/// for (`LOOP_SIG05_PELGROM`, `SCHED_060_DERATED`).
pub const PINNED_DERATED_UNSEEN_150: [HotModelPin; 4] = [
    (128, 379, 0.6692, 0.0373),
    (132, 387, 0.3239, 0.0393),
    (129, 389, 0.5778, 0.0425),
    (136, 422, 0.4130, 0.0436),
];

/// Pinned `TT 25 °C` zero-regression pins `[TT 150 SE, TT 300 SE, TT 150 AP]`.
pub const PINNED_DERATED_TT_REG: [HotModelPin; 3] = [
    (150, 0, 0.1416, 0.0315),
    (299, 76, 0.1824, 0.0332),
    (150, 0, 0.1265, 0.0306),
];

/// Pinned `StrobeMode::Antipodal` `150`-run derated compatibility (`551/600`).
pub const PINNED_DERATED_ANTIPODAL: [HotModelPin; 4] = [
    (130, 413, 0.4545, 0.0362),
    (145, 82, 0.1839, 0.0355),
    (138, 366, 0.3809, 0.0362),
    (138, 525, 0.4132, 0.0434),
];

/// Compact Part 2 live `ngspice 45.2` run pin:
/// `(held, (tt_w, tt_l, tt_ms), (cor_w, cor_l, cor_rel, cor_ms), (k3_rms, k3_max), by_h_k3)`.
pub type LiveDeratedPin = (
    Option<usize>,
    (usize, usize, f64),
    (usize, usize, bool, f64),
    (f64, f64),
    usize,
);

/// Pinned Part 2 live `ngspice 45.2` `6,144`-cycle validation (`14` runs).
pub const PINNED_LIVE_DERATED_TUNE: [LiveDeratedPin; 14] = [
    (
        Some(607),
        (1024, 0, 0.0550),
        (731, 293, false, 0.2046),
        (0.0561, 0.1023),
        293,
    ),
    (
        Some(2911),
        (1024, 0, 0.0698),
        (1024, 0, false, 0.0927),
        (0.0143, 0.0263),
        0,
    ),
    (
        Some(3103),
        (1024, 0, 0.0922),
        (1024, 0, false, 0.1028),
        (0.0324, 0.0514),
        0,
    ),
    (
        Some(639),
        (1024, 0, 0.0638),
        (1024, 0, false, 0.0812),
        (0.0321, 0.0568),
        0,
    ),
    (
        Some(2943),
        (1024, 0, 0.0542),
        (925, 99, true, 0.1577),
        (0.0478, 0.1104),
        99,
    ),
    (
        Some(3103),
        (1024, 0, 0.0656),
        (1024, 0, false, 0.1480),
        (0.0505, 0.1036),
        0,
    ),
    (
        Some(575),
        (1024, 0, 0.0567),
        (1024, 0, false, 0.0853),
        (0.0239, 0.0512),
        0,
    ),
    (
        Some(2975),
        (1024, 0, 0.0618),
        (1024, 0, false, 0.0859),
        (0.0210, 0.0516),
        0,
    ),
    (
        Some(3199),
        (1024, 0, 0.0836),
        (1024, 0, false, 0.0981),
        (0.0242, 0.0489),
        0,
    ),
    (
        Some(575),
        (1024, 0, 0.0492),
        (1024, 0, false, 0.0880),
        (0.0467, 0.0704),
        0,
    ),
    (
        Some(2623),
        (1024, 0, 0.0658),
        (1024, 0, false, 0.0776),
        (0.0269, 0.0621),
        0,
    ),
    (
        Some(3263),
        (1024, 0, 0.0711),
        (1024, 0, false, 0.1052),
        (0.0350, 0.0842),
        0,
    ),
    (
        Some(607),
        (1024, 0, 0.0752),
        (1024, 0, true, 0.0752),
        (0.0460, 0.0772),
        0,
    ),
    (
        Some(2783),
        (1024, 0, 0.0651),
        (1024, 0, true, 0.0651),
        (0.0275, 0.0531),
        0,
    ),
];

fn assert_hot_n(got: HotSweepMetrics, want: HotModelPin, total: usize, use_tt: bool, tag: &str) {
    let s = if use_tt { got.tt } else { got.cor };
    assert_eq!(
        (s.total, s.hold_ok, s.longest_out),
        (total, want.0, want.1),
        "{tag}"
    );
    assert!((s.max_share - want.2).abs() < 2e-4, "{tag} ms");
    assert!((got.k3_amp_rms_pct - want.3).abs() < 2e-4, "{tag} k3_rms");
}

/// Assert Stage A vs Stage B `8 × 4` sweeps and winner holdout/TT/Antipodal checks.
pub fn assert_part2_deterministic(
    sa: &[[HotSweepMetrics; 4]; 8],
    sb: &[[HotSweepMetrics; 4]; 8],
    wc: &DeratedWinnerChecks,
) {
    for ci in 0..8 {
        for k in 0..4 {
            assert_hot_model_pin(
                sa[ci][k],
                PINNED_DERATED_STAGE_A[ci][k],
                &format!("r2-sa[{ci}][{k}]"),
            );
            assert_hot_model_pin(
                sb[ci][k],
                PINNED_DERATED_STAGE_B[ci][k],
                &format!("r2-sb[{ci}][{k}]"),
            );
        }
    }
    for k in 0..4 {
        assert_hot_n(
            wc.combined_300[k],
            PINNED_DERATED_COMBINED_300[k],
            300,
            false,
            &format!("r2-c300[{k}]"),
        );
        assert_hot_model_pin(
            wc.unseen_150[k],
            PINNED_DERATED_UNSEEN_150[k],
            &format!("r2-u150[{k}]"),
        );
        assert_hot_model_pin(
            wc.antipodal_150[k],
            PINNED_DERATED_ANTIPODAL[k],
            &format!("r2-ap150[{k}]"),
        );
    }
    assert_hot_n(wc.tt_150, PINNED_DERATED_TT_REG[0], 150, true, "r2-tt150");
    assert_hot_n(wc.tt_300, PINNED_DERATED_TT_REG[1], 300, true, "r2-tt300");
    assert_hot_n(
        wc.tt_antipodal_150,
        PINNED_DERATED_TT_REG[2],
        150,
        true,
        "r2-ttap150",
    );
}

/// Assert all `14` Part 2 live `ngspice 45.2` runs match [`PINNED_LIVE_DERATED_TUNE`].
pub fn assert_part2_live_derated(res: &[LiveHotSignoffResult]) {
    assert_eq!(res.len(), PINNED_LIVE_DERATED_TUNE.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_DERATED_TUNE).enumerate() {
        let tag = format!("r2-live[{i:02}] ({})", g.spec.label);
        assert_eq!(g.held, w.0, "{tag} held");
        assert_eq!((g.tt.0, g.tt.1), (w.1.0, w.1.1), "{tag} TT");
        assert!((g.tt.3 - w.1.2).abs() < 2e-4, "{tag} TT ms");
        assert_eq!(
            (g.cor_true.0, g.cor_true.1, g.cor_true.2),
            (w.2.0, w.2.1, w.2.2),
            "{tag} COR"
        );
        assert!((g.cor_true.3 - w.2.3).abs() < 2e-4, "{tag} COR ms");
        assert!((g.k3_amp_rms_pct - w.3.0).abs() < 2e-4, "{tag} k3_rms");
        assert!((g.k3_amp_max_pct - w.3.1).abs() < 2e-4, "{tag} k3_max");
        assert_eq!(g.tail_by_harm, [0, w.4, 0, 0, 0], "{tag} by_h");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_derated_tune::{LOOP_SIG05_PELGROM, chopped_comp_gain_per_mv};
    use crate::bank_corner_hot::{LOOP_SIG05, loop_energy_trade};
    use crate::bank_corner_relock::design_for_tau;

    #[test]
    fn part2_pelgrom_gain_zero_extra_energy_and_derated_invariants() {
        // Pelgrom-matched LOOP_SIG05_PELGROM halves offset (4x area) at identical sigma = 0.5 mV
        // energy (checked via loop_energy_trade, which scales comparator energy by (1 mV / sigma)^2)
        // and restores exp(1.5) = 4.4817x small-signal chopped gain.
        let ratio = chopped_comp_gain_per_mv(LOOP_SIG05_PELGROM.offset, LOOP_SIG05_PELGROM.noise)
            / chopped_comp_gain_per_mv(LOOP_SIG05.offset, LOOP_SIG05.noise);
        assert!((ratio - 1.5f64.exp()).abs() < 1e-12);
        assert_eq!(LOOP_SIG05_PELGROM.offset, 0.5 * LOOP_SIG05.offset);
        assert_eq!(
            (LOOP_SIG05_PELGROM.noise, LOOP_SIG05_PELGROM.m),
            (LOOP_SIG05.noise, LOOP_SIG05.m)
        );
        let d1 = design_for_tau(1, 192.8237e-12);
        assert_eq!(
            loop_energy_trade(&d1, LOOP_SIG05_PELGROM.noise, LOOP_SIG05_PELGROM.m),
            loop_energy_trade(&d1, LOOP_SIG05.noise, LOOP_SIG05.m)
        );
        // Stage B beats Stage A on every single grid point (8/8).
        for ci in 0..8 {
            let sa_tot: usize = PINNED_DERATED_STAGE_A[ci].iter().map(|r| r.0).sum();
            let sb_tot: usize = PINNED_DERATED_STAGE_B[ci].iter().map(|r| r.0).sum();
            assert!(sb_tot > sa_tot, "cand {ci}: SB {sb_tot} <= SA {sa_tot}");
        }
        // Winner holds 520/600 (tuning), 525/600 (unseen), 1045/1200 (combined), 551/600 (AP), 150/150 TT.
        assert_eq!(
            PINNED_DERATED_STAGE_B[7].iter().map(|r| r.0).sum::<usize>(),
            520
        );
        assert_eq!(
            PINNED_DERATED_UNSEEN_150.iter().map(|r| r.0).sum::<usize>(),
            525
        );
        assert_eq!(
            PINNED_DERATED_COMBINED_300
                .iter()
                .map(|r| r.0)
                .sum::<usize>(),
            1045
        );
        for k in 0..4 {
            assert_eq!(
                PINNED_DERATED_STAGE_B[7][k].0 + PINNED_DERATED_UNSEEN_150[k].0,
                PINNED_DERATED_COMBINED_300[k].0
            );
        }
        assert_eq!(
            PINNED_DERATED_ANTIPODAL.iter().map(|r| r.0).sum::<usize>(),
            551
        );
        assert_eq!(PINNED_DERATED_TT_REG[0].0, 150);
        assert_eq!(PINNED_DERATED_TT_REG[2].0, 150);
        // Live: 14/14 TT 1024/1024; 10/12 derated + 2/2 TT = 12/14 corner 1024/1024;
        // 6/6 0.70 V 125 C closed; 2 honest 0.60 V 85 C slips (idx 0 & 4).
        for r in &PINNED_LIVE_DERATED_TUNE {
            assert_eq!((r.1.0, r.1.1), (1024, 0));
        }
        let cor_ok = PINNED_LIVE_DERATED_TUNE[..12]
            .iter()
            .filter(|r| r.2.0 == 1024)
            .count();
        assert_eq!(cor_ok, 10);
        assert!(PINNED_LIVE_DERATED_TUNE[0].2.0 == 731 && PINNED_LIVE_DERATED_TUNE[4].2.0 == 925);
        for r in &PINNED_LIVE_DERATED_TUNE[6..14] {
            assert_eq!((r.2.0, r.4), (1024, 0));
        }
    }
}
