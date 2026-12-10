//! Pinned deterministic and live `ngspice 45.2` tables for issue #1601
//! (Refs #586) Part 2 (real-`C_stage(cond)` + `±15%` BEOL `τ` LUT closure):
//! - **Corner-wide `±Δτ/τ` pass windows (`FixedBankCtrlTt`, `#1580` rule:
//!   `>= 148/150`, `longest <= 55`, `b1 = 0`):** Across all `4` extreme corners
//!   (`SS/FF × {-40, 125 °C}`), ONLY `SS −40 °C` exhibits a hard `±Δτ/τ` cliff
//!   (`[-40%, +35%]` at `10 MHz`, `[-30%, +40%]` at `1 MHz`; note `1 MHz SS -40 °C`
//!   still holds `148/150, b1 = 0` at `0.60×` (`-40%`) with `longest = 173 > 55`)
//!   because its `(ωτ)²` reaches `6.57e-3–7.53e-3`. At `FF 125 °C` (`τ = 21.3`
//!   / `43.1 ps`), `(ωτ)²` is tiny and `b1 = 0` holds across the entire swept
//!   `[0.45×, 1.60×]` span (`143–149/150` at `10 MHz`, `139–149/150` at `1 MHz`),
//!   so its upper `+Δτ/τ` ceiling is `> +60%` (unresolved above `RATIO_GRID`).
//! - **300-run (`10`-set) seed-variance control (`#1580` NIT 2):** On `#1580`'s
//!   `1 MHz FF 125 °C` `C_1550` plant, `exact = 296/300`, `1550-3b = 294/300`
//!   (`l=249`), `1550-4b = 283/300` (`l=164`, `rel=242/300` vs `237/300`); on
//!   real `C_stage` across `±15%` BEOL, `C_nom`-4b scores `876/900` (`97.3%`,
//!   `l = 85–116`, matching `exact`'s `878/900`), outperforming `C_nom`-3b
//!   (`866/900`, `l = 121–222`) and `#1550`-3b (`873/900`, `l = 87–256`).
//! - **Live `ngspice 45.2` BEOL-extreme validation (`9` runs) & final on-chip
//!   LUT recommendation:** All `9/9` live runs hold `1024/1024` (`l = 0, b1 = 0`)
//!   on frozen `TT` margins (`4/4` `SS -40 °C` BEOL-high hold `1024/1024` on
//!   corner margins too; `4/4` `1 MHz FF 125 °C` BEOL-low fail corner margins
//!   at `53–434/1024` due to the `1 MHz 0.60 V 125 °C` `k3` floor). At `10 MHz`,
//!   `C_nom`-3b stays within `[-19.7%, +25.7%]` across all `±15%` BEOL states
//!   (`>= 9%` `#1580`-window headroom, `1,788/1,800` model, `2/2` live `1024/1024`
//!   TT) and is sufficient. At `1 MHz`, `C_nom`-3b pushes to `-27.03%` at
//!   `SS -40 °C` BEOL-high (`2.97%` `#1580`-window headroom to `-30%`, live
//!   `COR max_share = 0.1451` on `s16`) and `+38.34%` at `FF 125 °C` BEOL-low;
//!   **`C_nom`-4b (`16` entries)** restores `[-18.61%, +24.03%]` (`> 11%`
//!   headroom, live `SS -40 °C` BEOL-high `TT/COR max_share = 0.0561 / 0.1125`)
//!   and is recommended for `1 MHz` (or as the unified `±15%`-BEOL-robust LUT).

pub use crate::bank_corner_beol_lut::{PINNED_CORNER_RATIOS, RatioPin};
use crate::bank_corner_beol_lut::{
    sweep_beol_luts, sweep_corner_wide_ratios, sweep_ff125_300run_control,
    sweep_nit2_1580_300run_control,
};
use crate::bank_corner_beol_lut_run::LiveBeolResult;
use crate::bank_corner_evens::CornerCStageRow;
use crate::bank_corner_margins_pins::PINNED_CORNER_SETS;
use crate::bank_corner_relock::{CornerTau, RelockSummary};

/// Compact Part 2.2 BEOL LUT cell pin: `(rel_err_pct, hold_ok, relock_ok, longest, max_share, b1)`.
pub type BeolLutPin = (f64, usize, usize, usize, f64, usize);

/// Pinned Part 2.2 `72`-cell BEOL LUT matrix, `[pick][lut: 0=1550-3b, 1=cnom-3b, 2=cnom-4b][ci][beol]`.
pub const PINNED_BEOL_LUTS: [[[[BeolLutPin; 3]; 4]; 3]; 2] = [
    [
        [
            [
                (2.7, 150, 143, 0, 0.1274, 0),
                (-7.7, 150, 141, 0, 0.1332, 0),
                (-16.2, 150, 136, 0, 0.1356, 0),
            ],
            [
                (22.2, 149, 111, 79, 0.1575, 0),
                (9.8, 149, 145, 21, 0.1592, 0),
                (-0.3, 147, 134, 220, 0.1997, 0),
            ],
            [
                (21.8, 149, 139, 64, 0.1756, 0),
                (9.6, 149, 105, 30, 0.1714, 0),
                (-0.4, 150, 149, 0, 0.1218, 0),
            ],
            [
                (30.2, 144, 108, 139, 0.1991, 0),
                (17.1, 147, 122, 64, 0.1786, 0),
                (6.4, 148, 133, 151, 0.2118, 0),
            ],
        ],
        [
            [
                (-1.6, 149, 134, 4, 0.1537, 0),
                (-11.6, 150, 136, 0, 0.1458, 0),
                (-19.7, 150, 143, 0, 0.1350, 0),
            ],
            [
                (17.7, 148, 107, 31, 0.1620, 0),
                (5.8, 149, 140, 8, 0.1536, 0),
                (-4.0, 148, 123, 10, 0.1556, 0),
            ],
            [
                (17.0, 150, 142, 0, 0.1416, 0),
                (5.2, 150, 143, 0, 0.1447, 0),
                (-4.4, 149, 130, 92, 0.1869, 0),
            ],
            [
                (25.7, 150, 110, 0, 0.1443, 0),
                (13.1, 148, 139, 87, 0.2091, 0),
                (2.7, 147, 133, 63, 0.1617, 0),
            ],
        ],
        [
            [
                (4.7, 149, 115, 11, 0.1577, 0),
                (-6.0, 149, 113, 52, 0.1595, 0),
                (-14.6, 150, 137, 0, 0.1077, 0),
            ],
            [
                (10.7, 150, 137, 0, 0.1496, 0),
                (-0.5, 149, 132, 75, 0.1681, 0),
                (-9.7, 149, 113, 6, 0.1517, 0),
            ],
            [
                (10.0, 149, 113, 89, 0.1845, 0),
                (-1.0, 150, 141, 0, 0.1384, 0),
                (-10.1, 150, 114, 0, 0.1315, 0),
            ],
            [
                (18.2, 144, 127, 235, 0.2451, 0),
                (6.3, 148, 130, 86, 0.1694, 0),
                (-3.4, 148, 122, 58, 0.1726, 0),
            ],
        ],
    ],
    [
        [
            [
                (-6.6, 150, 110, 0, 0.1370, 0),
                (-16.0, 150, 138, 0, 0.1323, 0),
                (-23.8, 149, 138, 114, 0.1927, 0),
            ],
            [
                (25.4, 144, 115, 103, 0.1791, 0),
                (12.7, 146, 116, 66, 0.1745, 0),
                (2.3, 143, 124, 105, 0.2359, 0),
            ],
            [
                (24.7, 150, 125, 0, 0.1414, 0),
                (12.2, 149, 108, 1, 0.1503, 0),
                (1.9, 150, 144, 0, 0.1319, 0),
            ],
            [
                (43.4, 145, 119, 148, 0.2210, 0),
                (29.0, 143, 122, 256, 0.2243, 0),
                (17.2, 143, 118, 87, 0.1970, 0),
            ],
        ],
        [
            [
                (-10.5, 150, 137, 0, 0.1268, 0),
                (-19.6, 150, 139, 0, 0.1229, 0),
                (-27.0, 150, 137, 0, 0.1440, 0),
            ],
            [
                (20.9, 147, 118, 115, 0.1814, 0),
                (8.6, 142, 127, 202, 0.2015, 0),
                (-1.4, 145, 120, 121, 0.1960, 0),
            ],
            [
                (19.5, 148, 136, 32, 0.1585, 0),
                (7.5, 149, 114, 32, 0.1544, 0),
                (-2.3, 150, 140, 0, 0.1300, 0),
            ],
            [
                (38.3, 144, 121, 121, 0.1888, 0),
                (24.4, 146, 123, 222, 0.2026, 0),
                (13.0, 145, 117, 72, 0.1965, 0),
            ],
        ],
        [
            [
                (-0.2, 150, 139, 0, 0.1468, 0),
                (-10.3, 149, 140, 9, 0.1549, 0),
                (-18.6, 149, 134, 57, 0.1782, 0),
            ],
            [
                (8.4, 145, 118, 190, 0.2416, 0),
                (-2.7, 147, 126, 108, 0.2073, 0),
                (-11.6, 148, 116, 46, 0.1738, 0),
            ],
            [
                (7.2, 150, 136, 0, 0.1366, 0),
                (-3.6, 147, 139, 55, 0.1738, 0),
                (-12.4, 150, 111, 0, 0.1452, 0),
            ],
            [
                (24.0, 147, 122, 88, 0.1654, 0),
                (11.5, 147, 119, 85, 0.1822, 0),
                (1.3, 145, 116, 116, 0.1933, 0),
            ],
        ],
    ],
];

/// Compact `300`-run seed-variance control pin: `(hold_ok, longest, min_within, max_share, b1)`.
pub type Ctrl300Pin = (usize, usize, usize, f64, usize);

/// Pinned `10`-set (`300`-run) control at `1 MHz FF 125 °C` (`[exact, 1550-3b, cnom-3b, cnom-4b][beol]`).
pub const PINNED_FF125_300RUN: [[Ctrl300Pin; 3]; 4] = [
    [
        (294, 143, 881, 0.2151, 0),
        (290, 191, 708, 0.2417, 0),
        (294, 152, 872, 0.1803, 0),
    ],
    [
        (290, 148, 846, 0.2210, 0),
        (291, 256, 677, 0.2243, 0),
        (292, 87, 885, 0.1970, 0),
    ],
    [
        (288, 121, 903, 0.1888, 0),
        (293, 222, 610, 0.2026, 0),
        (285, 164, 798, 0.1965, 0),
    ],
    [
        (294, 88, 936, 0.1654, 0),
        (295, 85, 939, 0.1822, 0),
        (287, 116, 855, 0.2559, 0),
    ],
];

/// Pinned `#1580` NIT 2 `300`-run control on `C_1550` `1 MHz FF 125 °C` (`[exact, 1550-3b, 1550-4b]`):
/// `(hold_ok, relock_ok, longest, min_within, max_share, b1)`.
pub const PINNED_NIT2_300RUN: [(usize, usize, usize, usize, f64, usize); 3] = [
    (296, 238, 148, 876, 0.2205, 0),
    (294, 237, 249, 765, 0.2095, 0),
    (283, 242, 164, 766, 0.2176, 0),
];

/// Compact Part 2.3 live `ngspice 45.2` BEOL-extreme run pin:
/// `(code, rel_err_pct, held, (tt_w, tt_l, tt_rel, tt_ms, tt_b1), (cor_w, cor_l, cor_ms))`.
pub type LiveBeolPin = (
    usize,
    f64,
    Option<usize>,
    (usize, usize, bool, f64, usize),
    (usize, usize, f64),
);

/// Pinned Part 2.3 live `ngspice 45.2` `6,144`-cycle BEOL-extreme validation (`9` runs).
pub const PINNED_LIVE_BEOL: [LiveBeolPin; 9] = [
    (
        0,
        43.43,
        Some(2719),
        (1024, 0, true, 0.1063, 0),
        (110, 497, 0.7872),
    ),
    (
        0,
        38.34,
        Some(2815),
        (1024, 0, true, 0.0968, 0),
        (322, 359, 1.2590),
    ),
    (
        0,
        38.34,
        Some(3071),
        (1024, 0, true, 0.1020, 0),
        (53, 817, 0.5664),
    ),
    (
        0,
        24.03,
        Some(2527),
        (1024, 0, false, 0.0763, 0),
        (434, 407, 0.8957),
    ),
    (
        7,
        -27.03,
        Some(2687),
        (1024, 0, true, 0.0798, 0),
        (1024, 0, 0.1158),
    ),
    (
        7,
        -27.03,
        Some(3007),
        (1024, 0, true, 0.0681, 0),
        (1024, 0, 0.1451),
    ),
    (
        15,
        -18.61,
        Some(2463),
        (1024, 0, true, 0.0561, 0),
        (1024, 0, 0.1125),
    ),
    (
        7,
        -19.70,
        Some(2335),
        (1024, 0, true, 0.0660, 0),
        (1024, 0, 0.1495),
    ),
    (
        0,
        25.71,
        Some(2335),
        (1024, 0, true, 0.0990, 0),
        (1000, 24, 0.1574),
    ),
];

fn assert_ratio(g: RelockSummary, w: RatioPin, tag: &str) {
    assert_eq!(
        (g.total, g.hold_ok, g.longest_out, g.band_1st_fails),
        (150, w.0, w.1, w.3),
        "{tag}"
    );
    assert!(
        (g.max_share - w.2).abs() < 1.5e-3,
        "{tag} ms {} != {}",
        g.max_share,
        w.2
    );
}

/// Replay and assert all Part 2 deterministic sweeps (corner-wide `RATIO_GRID`,
/// `72`-cell BEOL LUT matrix, and `300`-run seed-variance controls).
pub fn verify_part2_deterministic(
    taus: &[[CornerTau; 5]; 2],
    cstage: &[[CornerCStageRow; 5]; 2],
    workers: usize,
) {
    let ratios = sweep_corner_wide_ratios(taus, &PINNED_CORNER_SETS, workers);
    for pick in 0..2 {
        for ci in 0..4 {
            for ri in 0..15 {
                assert_ratio(
                    ratios[pick][ci][ri],
                    PINNED_CORNER_RATIOS[pick][ci][ri],
                    &format!("s2-rat p={pick} c={ci} r={ri}"),
                );
            }
        }
    }
    let beol = sweep_beol_luts(taus, cstage, &PINNED_CORNER_SETS, workers);
    for pick in 0..2 {
        for li in 0..3 {
            for ci in 0..4 {
                for bi in 0..3 {
                    let (err, g) = beol[pick][li][ci][bi];
                    let w = PINNED_BEOL_LUTS[pick][li][ci][bi];
                    let tag = format!("s2-beol p={pick} l={li} c={ci} b={bi}");
                    assert!((err - w.0).abs() < 0.12, "{tag} err {err} != {}", w.0);
                    assert_eq!(
                        (
                            g.total,
                            g.hold_ok,
                            g.relock_ok,
                            g.longest_out,
                            g.band_1st_fails
                        ),
                        (150, w.1, w.2, w.3, w.5),
                        "{tag}"
                    );
                    assert!((g.max_share - w.4).abs() < 2e-4, "{tag} ms");
                }
            }
        }
    }
    let ctrl = sweep_ff125_300run_control(taus, cstage, &PINNED_CORNER_SETS, workers);
    for mi in 0..4 {
        for bi in 0..3 {
            let (_, g) = ctrl[mi][bi];
            let w = PINNED_FF125_300RUN[mi][bi];
            let tag = format!("s2-300 m={mi} b={bi}");
            assert_eq!(
                (
                    g.total,
                    g.hold_ok,
                    g.longest_out,
                    g.min_within,
                    g.band_1st_fails
                ),
                (300, w.0, w.1, w.2, w.4),
                "{tag}"
            );
            assert!((g.max_share - w.3).abs() < 2e-4, "{tag} ms");
        }
    }
    let nit2 = sweep_nit2_1580_300run_control(taus, &PINNED_CORNER_SETS, workers);
    for (i, (g, w)) in nit2.iter().zip(&PINNED_NIT2_300RUN).enumerate() {
        let tag = format!("s2-nit2 i={i}");
        assert_eq!(
            (
                g.total,
                g.hold_ok,
                g.relock_ok,
                g.longest_out,
                g.min_within,
                g.band_1st_fails
            ),
            (300, w.0, w.1, w.2, w.3, w.5),
            "{tag}"
        );
        assert!((g.max_share - w.4).abs() < 2e-4, "{tag} ms");
    }
}

/// Assert all `9` Part 2.3 live `ngspice 45.2` BEOL-extreme runs match [`PINNED_LIVE_BEOL`].
pub fn assert_part2_live_beol(res: &[LiveBeolResult]) {
    assert_eq!(res.len(), PINNED_LIVE_BEOL.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_BEOL).enumerate() {
        let tag = format!("s2-live-beol run={i} ({})", g.spec.label);
        assert_eq!((g.code, g.held), (w.0, w.2), "{tag} code/held");
        assert!((g.rel_err_pct - w.1).abs() < 0.05, "{tag} err");
        assert_eq!(
            (g.tt.0, g.tt.1, g.tt.2, g.tt.4),
            (w.3.0, w.3.1, w.3.2, w.3.4),
            "{tag} TT"
        );
        assert!((g.tt.3 - w.3.3).abs() < 2e-4, "{tag} TT ms");
        assert_eq!((g.corner.0, g.corner.1), (w.4.0, w.4.1), "{tag} COR");
        assert!((g.corner.3 - w.4.2).abs() < 2e-4, "{tag} COR ms");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_trim_pins::PINNED_RATIO_SWEEP_SS40;

    #[test]
    fn part2_pinned_corner_windows_beol_luts_and_live_invariants() {
        // SS -40 C ratio rows match #1580 bit-for-bit; FF 125 C has zero b1 fails across 0.45..1.60.
        for pick in 0..2 {
            for ri in 0..15 {
                assert_eq!(
                    PINNED_CORNER_RATIOS[pick][0][ri].0,
                    PINNED_RATIO_SWEEP_SS40[pick][ri].0
                );
                assert_eq!(PINNED_CORNER_RATIOS[pick][3][ri].3, 0);
            }
        }
        // All 72 BEOL LUT cells have b1 = 0; C_nom-4b cuts worst 1 MHz BEOL-extreme error well inside [-20%, +25%].
        for p in &PINNED_BEOL_LUTS {
            for l in p {
                for c in l {
                    for cell in c {
                        assert_eq!(cell.5, 0);
                    }
                }
            }
        }
        assert!(PINNED_BEOL_LUTS[1][1][0][2].0 < -26.0 && PINNED_BEOL_LUTS[1][2][0][2].0 > -19.0);
        assert!(PINNED_BEOL_LUTS[1][0][3][0].0 > 43.0 && PINNED_BEOL_LUTS[1][2][3][0].0 < 25.0);
        // All 9/9 live BEOL-extreme runs hold 1024/1024 on TT margins with b1 = 0.
        for (i, r) in PINNED_LIVE_BEOL.iter().enumerate() {
            assert_eq!((r.3.0, r.3.1, r.3.4), (1024, 0, 0), "live run {i} TT");
        }
        for i in [4, 5, 6, 7] {
            assert_eq!(PINNED_LIVE_BEOL[i].4.0, 1024, "live run {i} COR");
        }
    }
}
