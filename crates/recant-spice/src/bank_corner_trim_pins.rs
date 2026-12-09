//! Pinned deterministic envelope-model and live `ngspice 45.2` tables for
//! issue #1562 (Refs #586) Part 1 (Failure Mode 1 closure):
//! - Fixed-`TT` resonator bank + controller-only `τ_est` (`FixedBankCtrlTt`)
//!   completely closes `#1550`'s `SS −40 °C` `τ`-mismatch collapse (`0/150` model,
//!   `0/6` live -> `150/150` model under `GUARDED_070_ON25` / `GUARDED_060`,
//!   `6/6` live at `1024/1024` on BOTH `TT` and corner margins) without
//!   physically re-trimming the LiNbO₃ resonator bank.
//! - Tightening `GUARDED_070`'s hold-entry threshold `on: 0.375 -> 0.25`
//!   (`GUARDED_070_ON25`, matching `GUARDED_060`) eliminates the `10 MHz SS −40 °C`
//!   `1/150` matched outlier (`model453`, `drift -286 ppm`, `ff = +0.25`, `k = 1`:
//!   premature global hold at cycle `671` -> `2495`, `within: 0 -> 1024`,
//!   `max_share: 1.1235 -> 0.0472`) with zero `sramTT-base` `TT 25 °C` regression
//!   (`150/150`, `long = 0`; legacy `lvtTT-base`: `144/150` vs `145/150`) and lifts
//!   `FixedBankCtrlTt` across all 4 corners to `597/600` (`0` `b1` fails).
//! - Exact `±Δτ/τ` pass window (`>= 148/150`, `longest <= 55`, `b1 = 0`) on
//!   `SS −40 °C` (`FixedBankCtrlTt`): `[-40%, +35%]` (`10 MHz`) and `[-30%, +40%]`
//!   (`1 MHz`). Minimum uniform log-spaced on-chip `τ` LUT covering both picks
//!   from the window math (2-bit reaches `~+55%` at `1 MHz`) is `3` bits
//!   (`N = 8` entries: `[-11.6%, +13.1%]` at `10 MHz`, `[-19.7%, +24.5%]`
//!   at `1 MHz`; `597/600` and `593/600` across all 4 corners, `4/4` live
//!   `1024/1024` at worst-case `SS −40 °C` `code 7`, while outside-cliff `−55%`
//!   fails live `565/1024` and `902/1024` TT / `39/1024` and `395/1024` COR;
//!   at `1 MHz`, 4-bit scores `577/600` with `FF 125 °C` at `138/150` due to
//!   finite-sample seed variance rather than LUT error).

use crate::bank_corner_margins_pins::PINNED_CORNER_SETS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RelockSummary, corner_device, design_for_tau, model_seed,
};
use crate::bank_corner_relock_pins::{LiveJudgePin, SweepPin};
use crate::bank_corner_trim::{
    LogTauLut, SCHED_070_ON25, TrimArch, sweep_arch, sweep_model_custom, trace_model_run,
};
use crate::bank_corner_trim_run::LiveTrimResult;
use crate::bank_margins as ms;
use crate::bank_settle::{GUARDED_070, Schedule, WEIGHTS_070};
use crate::bank_slow_run::CASES;
use crate::bank_trace::Stage;

/// Fractional `tau_est / tau_plant` error grid swept on `SS −40 °C` (`15` points).
pub const RATIO_GRID: [f64; 15] = [
    0.45, 0.50, 0.55, 0.60, 0.70, 0.80, 0.90, 1.00, 1.10, 1.20, 1.30, 1.35, 1.40, 1.50, 1.60,
];

/// Pinned Part 1.1 architecture comparison judged on frozen `TT` margins,
/// `[pick][extreme_corner][arch: 0=FixedBankCtrlTt, 1=FixedBankCtrlEst, 2=RetrimmedBank]`.
pub const PINNED_TRIM_ARCH_TT: [[[SweepPin; 3]; 4]; 2] = [
    [
        [
            (149, 138, 19, 1005, 0.1605, 0),
            (148, 112, 1024, 0, 0.5306, 0),
            (149, 138, 1024, 0, 1.1235, 0),
        ],
        [
            (149, 138, 3, 1021, 0.1511, 0),
            (148, 127, 25, 999, 0.1572, 0),
            (148, 137, 32, 992, 0.1559, 0),
        ],
        [
            (150, 144, 0, 1024, 0.1475, 0),
            (150, 142, 0, 1024, 0.1321, 0),
            (150, 143, 0, 1024, 0.1451, 0),
        ],
        [
            (144, 129, 85, 939, 0.1627, 0),
            (149, 117, 34, 990, 0.1540, 0),
            (147, 129, 227, 797, 0.1894, 0),
        ],
    ],
    [
        [
            (150, 144, 0, 1024, 0.1312, 0),
            (149, 116, 23, 980, 0.1631, 0),
            (150, 136, 0, 1024, 0.1359, 0),
        ],
        [
            (144, 116, 132, 826, 0.2011, 0),
            (145, 110, 343, 681, 0.2277, 0),
            (147, 117, 121, 875, 0.1737, 0),
        ],
        [
            (149, 145, 66, 958, 0.1743, 0),
            (149, 143, 27, 997, 0.1592, 0),
            (150, 141, 0, 1024, 0.1461, 0),
        ],
        [
            (149, 118, 45, 979, 0.1597, 0),
            (146, 118, 20, 1004, 0.1743, 0),
            (143, 117, 167, 857, 0.2031, 0),
        ],
    ],
];

/// Pinned `10 MHz` `GUARDED_070_ON25` (`on = 0.25`) `TT 25 °C` baselines
/// `[sramTT-base, lvtTT-base]`.
pub const PINNED_ON25_TT_BASE: [SweepPin; 2] = [
    (150, 134, 0, 1024, 0.1435, 0),
    (144, 119, 120, 904, 0.1854, 0),
];

/// Pinned `10 MHz` `GUARDED_070_ON25` corner sweeps (judged on `TT` margins),
/// `[extreme_corner][arch: 0=FixedBankCtrlTt, 1=RetrimmedBank]`.
pub const PINNED_ON25_CORNERS_TT: [[SweepPin; 2]; 4] = [
    [
        (150, 134, 0, 1024, 0.1315, 0),
        (150, 136, 0, 1024, 0.1248, 0),
    ],
    [
        (148, 139, 50, 974, 0.1687, 0),
        (146, 140, 115, 909, 0.2032, 0),
    ],
    [
        (150, 141, 0, 1024, 0.1497, 0),
        (150, 143, 0, 1024, 0.1297, 0),
    ],
    [
        (149, 131, 18, 1006, 0.1552, 0),
        (147, 125, 86, 938, 0.1908, 0),
    ],
];

/// Pinned `±Δτ/τ` fractional ratio sweep on `SS −40 °C` (`FixedBankCtrlTt`,
/// `SCHED_070_ON25` / `GUARDED_060`, judged on `TT` margins), `[pick][RATIO_GRID]`.
pub const PINNED_RATIO_SWEEP_SS40: [[SweepPin; 15]; 2] = [
    [
        (0, 144, 747, 54, 1.6314, 1971),
        (16, 144, 948, 76, 0.4480, 502),
        (120, 145, 403, 562, 0.2932, 103),
        (148, 147, 31, 993, 0.1655, 0),
        (150, 140, 0, 1024, 0.1307, 0),
        (150, 142, 0, 1024, 0.1498, 0),
        (150, 137, 0, 1024, 0.1299, 0),
        (150, 134, 0, 1024, 0.1315, 0),
        (149, 141, 14, 1010, 0.1563, 0),
        (150, 141, 0, 1024, 0.1120, 0),
        (149, 138, 11, 1013, 0.1558, 0),
        (148, 144, 32, 992, 0.1824, 0),
        (144, 133, 375, 495, 0.2649, 0),
        (133, 136, 475, 549, 0.3485, 0),
        (0, 141, 845, 59, 0.5227, 936),
    ],
    [
        (1, 130, 986, 38, 0.5193, 586),
        (80, 133, 644, 380, 0.4031, 744),
        (136, 138, 165, 755, 0.2298, 0),
        (148, 142, 173, 768, 0.2235, 0),
        (150, 143, 0, 1024, 0.1420, 0),
        (150, 138, 0, 1024, 0.1365, 0),
        (150, 141, 0, 1024, 0.1471, 0),
        (150, 144, 0, 1024, 0.1312, 0),
        (150, 134, 0, 1024, 0.1482, 0),
        (149, 146, 55, 969, 0.1756, 0),
        (150, 142, 0, 1024, 0.1328, 0),
        (150, 134, 0, 1024, 0.1480, 0),
        (148, 137, 2, 1022, 0.1529, 0),
        (135, 134, 232, 664, 0.2628, 0),
        (42, 133, 786, 192, 0.4505, 698),
    ],
];

/// Pinned uniform log-spaced 2-, 3-, and 4-bit LUT sweeps (`FixedBankCtrlTt`,
/// judged on `TT` margins), `[pick][bits_idx: 0=2b, 1=3b, 2=4b][extreme_corner]`.
pub const PINNED_LUT_SWEEP_TT: [[[SweepPin; 4]; 3]; 2] = [
    [
        [
            (150, 141, 0, 1024, 0.1205, 0),
            (149, 113, 8, 1016, 0.1519, 0),
            (150, 116, 0, 1024, 0.1319, 0),
            (147, 96, 81, 943, 0.1824, 0),
        ],
        [
            (150, 139, 0, 1024, 0.1381, 0),
            (150, 144, 0, 1024, 0.1476, 0),
            (150, 129, 0, 1024, 0.1284, 0),
            (147, 138, 148, 876, 0.2145, 0),
        ],
        [
            (150, 113, 0, 1024, 0.1178, 0),
            (148, 131, 110, 779, 0.2118, 0),
            (150, 140, 0, 1024, 0.1291, 0),
            (149, 127, 1, 1023, 0.1504, 0),
        ],
    ],
    [
        [
            (148, 137, 42, 982, 0.1664, 0),
            (145, 123, 256, 768, 0.1838, 0),
            (149, 139, 122, 902, 0.1888, 0),
            (148, 133, 68, 956, 0.1637, 0),
        ],
        [
            (150, 140, 0, 1024, 0.1326, 0),
            (148, 124, 55, 969, 0.1648, 0),
            (148, 109, 85, 924, 0.1729, 0),
            (147, 116, 249, 765, 0.2095, 0),
        ],
        [
            (150, 139, 0, 1024, 0.1339, 0),
            (141, 121, 199, 825, 0.1914, 0),
            (148, 137, 136, 875, 0.1904, 0),
            (138, 123, 164, 766, 0.2176, 0),
        ],
    ],
];

/// Compact corner-judgment pin `(cor_within, cor_longest, cor_max_share, cor_b1)`.
pub type CorJudgePin = (usize, usize, f64, usize);

/// Compact Part 1 live-run pin `(held, tt_judgment, cor_judgment)`.
pub type LiveTrimPin = (Option<usize>, LiveJudgePin, CorJudgePin);

/// Pinned Part 1 live `ngspice 45.2` `6,144`-cycle validation (`16` runs):
/// `(held, tt_judgment, (cor_within, cor_longest, cor_max_share, cor_b1))`.
pub const PINNED_LIVE_TRIM: [LiveTrimPin; 16] = [
    (Some(607), (1024, 0, true, 0.0730, 0), (1024, 0, 0.1241, 0)),
    (Some(2303), (1024, 0, true, 0.0861, 0), (1024, 0, 0.1352, 0)),
    (Some(2239), (1024, 0, true, 0.0587, 0), (1024, 0, 0.1329, 0)),
    (Some(575), (1024, 0, true, 0.0566, 0), (1024, 0, 0.0898, 0)),
    (Some(2431), (1024, 0, true, 0.0815, 0), (1024, 0, 0.0912, 0)),
    (Some(2431), (1024, 0, true, 0.0713, 0), (1024, 0, 0.1165, 0)),
    (Some(2463), (1024, 0, true, 0.0513, 0), (1024, 0, 0.1071, 0)),
    (Some(2495), (1024, 0, true, 0.0583, 0), (1024, 0, 0.0895, 0)),
    (Some(2431), (1024, 0, true, 0.0633, 0), (1024, 0, 0.1378, 0)),
    (Some(1823), (1024, 0, true, 0.0746, 0), (1024, 0, 0.1412, 0)),
    (
        Some(5631),
        (565, 135, true, 0.3754, 0),
        (39, 497, 0.5961, 0),
    ),
    (Some(2463), (1024, 0, true, 0.0537, 0), (1024, 0, 0.1106, 0)),
    (Some(2303), (1024, 0, true, 0.0730, 0), (1024, 0, 0.1145, 0)),
    (
        Some(5343),
        (902, 46, false, 0.2500, 0),
        (395, 520, 0.5205, 0),
    ),
    (Some(2303), (1024, 0, true, 0.0474, 0), (1024, 0, 0.1074, 0)),
    (Some(2335), (1024, 0, true, 0.1009, 0), (1024, 0, 0.1062, 0)),
];

/// Assert a [`RelockSummary`] matches a pinned [`SweepPin`].
pub fn assert_sweep_pin(got: RelockSummary, want: SweepPin, tag: &str) {
    assert_eq!(got.total, 150, "{tag} total");
    assert_eq!(got.hold_ok, want.0, "{tag} hold_ok");
    assert_eq!(got.relock_ok, want.1, "{tag} relock_ok");
    assert_eq!(got.longest_out, want.2, "{tag} longest_out");
    assert_eq!(got.min_within, want.3, "{tag} min_within");
    assert!(
        (got.max_share - want.4).abs() < 2e-4,
        "{tag} max_share: got {:.4} want {:.4}",
        got.max_share,
        want.4
    );
    assert_eq!(got.band_1st_fails, want.5, "{tag} b1");
}

/// Assert all 16 Part 1 live `ngspice 45.2` runs match [`PINNED_LIVE_TRIM`].
pub fn assert_part1_live(res: &[LiveTrimResult]) {
    assert_eq!(res.len(), PINNED_LIVE_TRIM.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_TRIM).enumerate() {
        let tag = format!("p1-live run={i:02} ({})", g.spec.label);
        assert_eq!(g.held, w.0, "{tag} held");
        assert_eq!(g.tt.0, w.1.0, "{tag} TT within");
        assert_eq!(g.tt.1, w.1.1, "{tag} TT longest");
        assert_eq!(g.tt.2, w.1.2, "{tag} TT relock_ok");
        assert!((g.tt.3 - w.1.3).abs() < 2e-4, "{tag} TT max_share");
        assert_eq!(g.tt.4, w.1.4, "{tag} TT b1");
        assert_eq!(g.corner.0, w.2.0, "{tag} COR within");
        assert_eq!(g.corner.1, w.2.1, "{tag} COR longest");
        assert!((g.corner.3 - w.2.2).abs() < 2e-4, "{tag} COR max_share");
        assert_eq!(g.corner.4, w.2.3, "{tag} COR b1");
    }
}

/// Replay and assert all Part 1 deterministic envelope-model sweeps (architecture
/// comparison, outlier trajectory, `GUARDED_070_ON25` baselines/corners, `±Δτ/τ`
/// ratio cliff, and 2/3/4-bit log-spaced LUT sweeps).
pub fn verify_part1_deterministic(taus: &[[CornerTau; 5]; 2], workers: usize) {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let stage = Stage::of_data().unwrap();
    for pick in 0..2 {
        let tau_tt = taus[pick][0].tau_s;
        for ci in 0..EXTREME_CORNERS.len() {
            let tau_c = taus[pick][ci + 1].tau_s;
            let cdev = corner_device(pick, PINNED_CORNER_SETS[pick][ci]);
            for (ai, arch) in [
                TrimArch::FixedBankCtrlTt,
                TrimArch::FixedBankCtrlEst,
                TrimArch::RetrimmedBank,
            ]
            .into_iter()
            .enumerate()
            {
                let (tt_s, _) = sweep_arch(
                    arch,
                    pick,
                    (tau_tt, tau_c, tau_c),
                    None,
                    (&tt_devs[pick], &cdev),
                    workers,
                );
                assert_sweep_pin(
                    tt_s,
                    PINNED_TRIM_ARCH_TT[pick][ci][ai],
                    &format!("p1.1 p={pick} ci={ci} a={ai}"),
                );
            }
        }
    }
    let (tau_tt0, tau_ss0) = (taus[0][0].tau_s, taus[0][1].tau_s);
    let (d_tt0, d_ss0, d_lvt0) = (
        design_for_tau(0, tau_tt0),
        design_for_tau(0, tau_ss0),
        design_for_tau(0, stage.tau),
    );
    let out_sd = model_seed("model453", CASES[2].name, 1);
    let tr_base = trace_model_run(
        (&d_ss0, tau_ss0),
        (&d_ss0, tau_ss0),
        &CASES[2],
        0.25,
        (&LOOP, &Schedule::Guarded(GUARDED_070, WEIGHTS_070)),
        out_sd,
        &ms::SRAM_070,
    );
    let tr_on25 = trace_model_run(
        (&d_ss0, tau_ss0),
        (&d_ss0, tau_ss0),
        &CASES[2],
        0.25,
        (&LOOP, &SCHED_070_ON25),
        out_sd,
        &ms::SRAM_070,
    );
    assert_eq!((tr_base.held, tr_base.within), (Some(671), 0));
    assert!((tr_base.window_max_share[5] - 1.1235).abs() < 2e-4);
    assert_eq!((tr_on25.held, tr_on25.within), (Some(2495), 1024));
    assert!((tr_on25.window_max_share[5] - 0.0472).abs() < 2e-4);
    let (tt_sram, _) = sweep_model_custom(
        (&d_tt0, tau_tt0),
        (&d_tt0, tau_tt0),
        (&LOOP, &SCHED_070_ON25),
        (&ms::SRAM_070, &ms::SRAM_070),
        workers,
    );
    let (tt_lvt, _) = sweep_model_custom(
        (&d_lvt0, stage.tau),
        (&d_lvt0, stage.tau),
        (&LOOP, &SCHED_070_ON25),
        (&ms::SRAM_070, &ms::SRAM_070),
        workers,
    );
    assert_sweep_pin(tt_sram, PINNED_ON25_TT_BASE[0], "on25 sramTT");
    assert_sweep_pin(tt_lvt, PINNED_ON25_TT_BASE[1], "on25 lvtTT");
    for ci in 0..EXTREME_CORNERS.len() {
        let tau_c = taus[0][ci + 1].tau_s;
        let cdev = corner_device(0, PINNED_CORNER_SETS[0][ci]);
        for (ai, arch) in [TrimArch::FixedBankCtrlTt, TrimArch::RetrimmedBank]
            .into_iter()
            .enumerate()
        {
            let (tt_s, _) = sweep_arch(
                arch,
                0,
                (tau_tt0, tau_c, tau_c),
                Some(SCHED_070_ON25),
                (&ms::SRAM_070, &cdev),
                workers,
            );
            assert_sweep_pin(
                tt_s,
                PINNED_ON25_CORNERS_TT[ci][ai],
                &format!("on25 ci={ci} a={ai}"),
            );
        }
    }
    for pick in 0..2 {
        let (tau_tt, tau_min, tau_max) = (
            taus[pick][0].tau_s,
            taus[pick][4].tau_s,
            taus[pick][1].tau_s,
        );
        let cdev0 = corner_device(pick, PINNED_CORNER_SETS[pick][0]);
        let sc = (pick == 0).then_some(SCHED_070_ON25);
        for (ri, &r) in RATIO_GRID.iter().enumerate() {
            let (tt_s, _) = sweep_arch(
                TrimArch::FixedBankCtrlTt,
                pick,
                (tau_tt, tau_max * r, tau_max),
                sc,
                (&tt_devs[pick], &cdev0),
                workers,
            );
            assert_sweep_pin(
                tt_s,
                PINNED_RATIO_SWEEP_SS40[pick][ri],
                &format!("ratio p={pick} r={r}"),
            );
        }
        for (bi, bits) in [2u32, 3, 4].into_iter().enumerate() {
            let lut = LogTauLut::new(bits, tau_min, tau_max);
            for ci in 0..EXTREME_CORNERS.len() {
                let tau_c = taus[pick][ci + 1].tau_s;
                let cdev = corner_device(pick, PINNED_CORNER_SETS[pick][ci]);
                let (_, tau_est, _) = lut.quantize(tau_c);
                let (tt_s, _) = sweep_arch(
                    TrimArch::FixedBankCtrlTt,
                    pick,
                    (tau_tt, tau_est, tau_c),
                    sc,
                    (&tt_devs[pick], &cdev),
                    workers,
                );
                assert_sweep_pin(
                    tt_s,
                    PINNED_LUT_SWEEP_TT[pick][bi][ci],
                    &format!("lut p={pick} b={bits} ci={ci}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part1_pinned_trim_lut_and_live_invariants() {
        // ON25 eliminates the 10 MHz SS -40 C outlier on both FixedBankCtrlTt and RetrimmedBank
        // with zero sramTT-base TT 25 C regression.
        assert_eq!(PINNED_ON25_TT_BASE[0].0, 150);
        assert_eq!(PINNED_ON25_CORNERS_TT[0][0].0, 150);
        assert_eq!(PINNED_ON25_CORNERS_TT[0][1].0, 150);
        assert_eq!(PINNED_ON25_CORNERS_TT[0][0].2, 0);
        assert_eq!(PINNED_ON25_CORNERS_TT[0][1].2, 0);
        // Exact [-40%, +35%] (10 MHz) and [-30%, +40%] (1 MHz) pass windows on SS -40 C.
        for row in &PINNED_RATIO_SWEEP_SS40[0][3..=11] {
            assert!(row.0 >= 148);
            assert!(row.2 <= 32);
            assert_eq!(row.5, 0);
        }
        for row in &PINNED_RATIO_SWEEP_SS40[1][4..=12] {
            assert!(row.0 >= 148);
            assert!(row.2 <= 55);
            assert_eq!(row.5, 0);
        }
        // Outside edges degrade/collapse on both picks.
        assert!(PINNED_RATIO_SWEEP_SS40[0][0].0 == 0 && PINNED_RATIO_SWEEP_SS40[0][14].0 == 0);
        assert!(PINNED_RATIO_SWEEP_SS40[1][0].0 <= 1 && PINNED_RATIO_SWEEP_SS40[1][14].0 < 50);
        // 3-bit LUT restores 1 MHz SS -40 C to 150/150 (longest = 0) and holds >= 147/150 (b1 = 0)
        // across all 4 corners (593/600 total; FF 125 C has longest = 249 vs 2-bit SS 125 C 256).
        assert!(PINNED_LUT_SWEEP_TT[1][0][1].2 > 100);
        assert_eq!(PINNED_LUT_SWEEP_TT[1][1][0].0, 150);
        assert_eq!(PINNED_LUT_SWEEP_TT[1][1][0].2, 0);
        for (ci, row) in PINNED_LUT_SWEEP_TT[1][1].iter().enumerate() {
            assert!(row.0 >= 147 && row.5 == 0, "1M 3b ci={ci}: {row:?}");
            if ci < 3 {
                assert!(row.2 <= 85, "1M 3b ci={ci}: {row:?}");
            }
        }
        // Live 16-run matrix: all 14 inside-boundary runs hold 1024/1024 on BOTH TT and COR;
        // both -55% outside-cliff runs (10, 13) fail live.
        for (i, row) in PINNED_LIVE_TRIM.iter().enumerate() {
            if i == 10 || i == 13 {
                assert!(row.1.0 < 1024 && row.2.0 < 500);
            } else {
                assert_eq!(row.1.0, 1024, "live run {i} TT");
                assert_eq!(row.2.0, 1024, "live run {i} COR");
            }
        }
    }
}
