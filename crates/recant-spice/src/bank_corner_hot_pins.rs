//! Pinned deterministic and live `ngspice 45.2` BSIM-CMG OSDI tables for issue
//! #1562 (Refs #586) Part 2 (Failure Mode 2 closure at `125 °C`):
//! - Part 2A: Signed sub-percent `k3` `cell_steady` amplitude slopes (`±0.2%`,
//!   `±0.5%`, `±1.0%`, `±2.0%`, `tick/3200`, `AFTER = 1`) prove first-order
//!   linear leakage dominance (`ΔE/D` flips sign with `±a_3`, `c1 = +0.126..+0.731
//!   pt/%`) vs the quadratic/even `±2°` phase unit (`+2° ≈ -2°` within `0.11%`).
//!   Positive quadratic curvature `c2 > 0` made `#1550`'s `±2%` linear
//!   interpolation underestimate true sub-percent `k3` margins by `16.8–17.6%`:
//!   `10 MHz SS/FF 125 °C` widen from `0.6% / 0.8%` to `0.7% / 0.9%`
//!   (`0.7213% / 0.9046%`), and `1 MHz SS/FF 125 °C` widen from `0.2% / 0.2%`
//!   to `0.2% / 0.3%` (`0.2065% / 0.2756%`) — still leaving `1 MHz 125 °C`
//!   `0.15×` joint `k3` budget (`0.031% / 0.041%`) below the slow-loop floor.
//! - Part 2B: Slow-loop physical floor + `bank_slow_cost` comparator energy
//!   (`∝ 1/σ²`, model sweeps use a corner-matched bank): on `10 MHz 125 °C`,
//!   minimal retune `SCHED_070_HOT` (`on = 0.25`, `w_3 = 0.25`) + `σ_comp =
//!   0.50 mV` (`+96..+240 fJ/cycle/rail`, `Δη = -0.00490..-0.01224`) lifts
//!   corner-margin hold from `15/150` to `124/150` (`SS 125 °C`) and `66/150`
//!   to `141/150` (`FF 125 °C`). On `1 MHz 125 °C`, `σ ∈ {1.0..0.0} mV`
//!   stays `<= 1/150` (`0.10 mV` costs `3.2–8.0 pJ/cycle`, `Δη = -0.22..-0.55`).
//! - Part 2C: `1 MHz` operating-point derating (`FF 0.60 V 85 °C`, `FF 0.65 V
//!   125 °C`, `FF 0.70 V 125 °C`) recovers `k3` margin to `0.7% / 0.4% / 0.8%`
//!   and lifts retuned slow-loop hold from `0/150` to `98/150`, `24/150`, and
//!   `106/150` (with `85 °C` also cutting 8-phase block `kept0` from `63.72 pt`
//!   to `26.38 pt`, whereas `0.65/0.70 V` at `125 °C` stays high-leakage at
//!   `61.16 / 58.52 pt`; block design uses `Stage::of_data().tau` while slow-loop
//!   sweeps use derated `tau_s`).
//! - Part 2D: Live `ngspice 45.2` `6,144`-cycle validation (`10` runs; `10 MHz`
//!   runs use fixed-`TT` bank `FixedBankCtrlTt`) measures `4/5` `10 MHz 125 °C`
//!   retuned runs at `1024/1024` against `#1550` `lin2` pins (`3/3` `FF 125 °C`,
//!   `1/2` `SS 125 °C`; the `SS` trim run gets `960/1024`, `max_share = 0.1624`,
//!   `k3_max = 0.0975%`; re-judging on Part 2A's true set was not run), observes
//!   `1 MHz FF 125 °C` failing live at `ff = 0.0` (`323/1024` at `σ=0.5 mV`, and
//!   `0/1024` at noiseless `σ=0.0 mV`, `k3_rms = k3_max = 0.1192%`, consistent
//!   with a `1 mV` chopped-comparator offset deadband; no `offset = 0` control),
//!   and measures live partial recovery on `1 MHz` `85 °C` (`trim: 1024/1024`,
//!   `d286p: 344/1024`) and `0.70 V 125 °C` (`d286p: 922/1024, l = 52`).

use crate::bank_corner_hot::{
    Derated1MhzRow, HotSweepMetrics, K3SlopeRow, LOOP_SIG05, LiveHotResult, SCHED_070_HOT,
    SIGMA_GRID_V, sweep_hot_model,
};
use crate::bank_corner_margins_pins::PINNED_CORNER_SETS;
use crate::bank_corner_relock::{CornerTau, LOOP, corner_device, design_for_tau};
use crate::bank_margins::{self as ms, Set};
use crate::bank_settle::{GUARDED_060, GUARDED_070, Schedule, WEIGHTS_060, WEIGHTS_070};
use crate::bank_slow::Slow;

/// Compact pinned Part 2A sub-percent `k3` slope tuple:
/// `(pick, ci, two_deg_pt, neg_two_deg_pt, rises_pt, c1, c2, lin_res, quad_res, true_k3, lin2_k3)`.
pub type K3SlopePin = (
    usize,
    usize,
    f64,
    f64,
    [f64; 8],
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
);

/// Pinned Part 2A live `ngspice 45.2` sub-percent `k3` slopes (`4` rows).
pub const PINNED_K3_SLOPES: [K3SlopePin; 4] = [
    (
        0,
        1,
        0.10303,
        0.10314,
        [
            -0.1669, -0.1030, -0.0565, -0.0240, 0.0258, 0.0679, 0.1473, 0.3360,
        ],
        0.12553,
        0.02121,
        0.08494,
        0.00132,
        0.7213,
        0.6133,
    ),
    (
        1,
        1,
        0.14092,
        0.14097,
        [
            -1.0931, -0.6032, -0.3162, -0.1307, 0.1363, 0.3513, 0.7379, 1.5957,
        ],
        0.67162,
        0.06311,
        0.25243,
        0.00527,
        0.2065,
        0.1766,
    ),
    (
        0,
        3,
        0.18007,
        0.18015,
        [
            -0.2019, -0.1318, -0.0738, -0.0316, 0.0345, 0.0915, 0.2009, 0.4670,
        ],
        0.16695,
        0.03322,
        0.13306,
        0.00194,
        0.9046,
        0.7713,
    ),
    (
        1,
        3,
        0.20789,
        0.20791,
        [
            -1.1644, -0.6500, -0.3424, -0.1419, 0.1486, 0.3839, 0.8098, 1.7628,
        ],
        0.73115,
        0.07512,
        0.30050,
        0.00602,
        0.2756,
        0.2359,
    ),
];

/// Compact pinned Part 2B hot sweep summary: `(cor_hold, cor_long, cor_max_share, k3_rms_pct)`.
pub type HotModelPin = (usize, usize, f64, f64);

/// Pinned Part 2B `σ_comp` sweep (`[1.0, 0.5, 0.25, 0.10, 0.0] mV`, `M=32`, `ff=0.25`,
/// baseline guarded schedules) on `[10M SS125, 10M FF125, 1M SS125, 1M FF125]`.
pub const PINNED_HOT_SIGMA_SWEEP: [[HotModelPin; 5]; 4] = [
    [
        (15, 371, 0.3334, 0.0614),
        (33, 276, 0.2975, 0.0528),
        (35, 516, 0.3854, 0.0584),
        (51, 945, 0.4380, 0.0609),
        (30, 343, 0.2237, 0.0593),
    ],
    [
        (66, 459, 0.4025, 0.0674),
        (88, 233, 0.2643, 0.0578),
        (90, 325, 0.2831, 0.0608),
        (71, 505, 0.3109, 0.0707),
        (60, 1024, 0.1760, 0.0730),
    ],
    [
        (0, 1024, 1.6631, 0.0712),
        (0, 1024, 1.2778, 0.0611),
        (0, 1024, 1.2848, 0.0663),
        (1, 1024, 1.6199, 0.0813),
        (0, 1024, 0.9437, 0.1085),
    ],
    [
        (0, 1024, 1.4876, 0.0760),
        (0, 1024, 1.0934, 0.0634),
        (0, 1024, 2.0305, 0.0731),
        (0, 1024, 1.2410, 0.0801),
        (0, 1024, 1.0398, 0.0893),
    ],
];

/// Pinned Part 2B `10 MHz` hot-retune recovery (`SCHED_070_HOT`: `on=0.25, w3=0.25`)
/// at `[σ=1.0 mV, σ=0.50 mV]` on `[SS 125 °C, FF 125 °C]`.
pub const PINNED_HOT_10M_RETUNE: [[HotModelPin; 2]; 2] = [
    [(91, 448, 0.3573, 0.0481), (124, 325, 0.2856, 0.0383)],
    [(115, 559, 0.2769, 0.0558), (141, 351, 0.2543, 0.0419)],
];

/// Compact pinned Part 2C `1 MHz` derated operating-point tuple:
/// `(tau_ps, two_deg_pt, set, nom_used, nom_kept0_pt, jcor_used, jcor_kept_pt, g_rel, base_model, ret_model)`.
pub type DeratedPin = (
    f64,
    f64,
    Set,
    f64,
    f64,
    f64,
    f64,
    [[f64; 2]; 2],
    HotModelPin,
    HotModelPin,
);

/// Pinned Part 2C `1 MHz` derated operating points (`[FF 0.60V 85C, FF 0.65V 125C, FF 0.70V 125C]`).
pub const PINNED_DERATED_1MHZ: [DeratedPin; 3] = [
    (
        61.334,
        0.27358,
        [
            (3, 2.0, 0.007),
            (5, 3.0, 0.036),
            (7, 14.1, 0.067),
            (9, 45.0, 0.200),
        ],
        0.3729,
        26.3791,
        0.4220,
        26.5481,
        [[0.980350, 0.985688], [0.983544, 0.986546]],
        (45, 555, 0.3386, 0.0704),
        (98, 506, 0.4792, 0.0639),
    ),
    (
        29.247,
        0.40547,
        [
            (3, 2.0, 0.004),
            (5, 2.8, 0.024),
            (7, 16.2, 0.059),
            (9, 45.0, 0.200),
        ],
        0.3721,
        61.1605,
        0.4231,
        61.3575,
        [[0.990667, 0.993219], [0.992210, 0.993618]],
        (1, 666, 0.8305, 0.0731),
        (24, 579, 0.9539, 0.0738),
    ),
    (
        21.315,
        0.70628,
        [
            (3, 2.0, 0.008),
            (5, 3.1, 0.040),
            (7, 13.7, 0.072),
            (9, 45.0, 0.200),
        ],
        0.3721,
        58.5206,
        0.4211,
        58.8561,
        [[0.986810, 0.989926], [0.988693, 0.990414]],
        (69, 304, 0.3249, 0.0677),
        (106, 446, 0.4567, 0.0636),
    ),
];

/// Compact pinned Part 2D live `ngspice 45.2` run tuple:
/// `(held, (tt_within, tt_long, tt_ms), (cor_within, cor_long, cor_rel, cor_ms), (k3_rms, k3_max))`.
pub type LiveHotPin = (
    Option<usize>,
    (usize, usize, f64),
    (usize, usize, bool, f64),
    (f64, f64),
);

/// Pinned Part 2D live `ngspice 45.2` `6,144`-cycle validation (`10` runs).
pub const PINNED_LIVE_HOT: [LiveHotPin; 10] = [
    (
        Some(575),
        (1024, 0, 0.0796),
        (1024, 0, false, 0.0869),
        (0.0333, 0.0695),
    ),
    (
        Some(2783),
        (1024, 0, 0.0972),
        (1024, 0, false, 0.1338),
        (0.0727, 0.1071),
    ),
    (
        Some(2815),
        (1024, 0, 0.0630),
        (1024, 0, true, 0.0760),
        (0.0317, 0.0608),
    ),
    (
        Some(607),
        (1024, 0, 0.0573),
        (960, 64, false, 0.1624),
        (0.0478, 0.0975),
    ),
    (
        Some(2303),
        (1024, 0, 0.0607),
        (1024, 0, true, 0.1205),
        (0.0394, 0.0723),
    ),
    (
        Some(511),
        (1024, 0, 0.0657),
        (323, 541, false, 0.8541),
        (0.0787, 0.1708),
    ),
    (
        Some(511),
        (1024, 0, 0.0781),
        (0, 1024, true, 0.5958),
        (0.1192, 0.1192),
    ),
    (
        Some(575),
        (1024, 0, 0.0729),
        (1024, 0, false, 0.0973),
        (0.0307, 0.0681),
    ),
    (
        Some(2943),
        (1024, 0, 0.1103),
        (344, 338, false, 0.4097),
        (0.1734, 0.2868),
    ),
    (
        Some(2975),
        (1024, 0, 0.0609),
        (922, 52, false, 0.1913),
        (0.0716, 0.1530),
    ),
];

/// Assert a [`HotSweepMetrics`] matches a pinned [`HotModelPin`].
pub fn assert_hot_model_pin(got: HotSweepMetrics, want: HotModelPin, tag: &str) {
    assert_eq!(got.cor.total, 150, "{tag} total");
    assert_eq!(got.cor.hold_ok, want.0, "{tag} hold_ok");
    assert_eq!(got.cor.longest_out, want.1, "{tag} longest_out");
    assert!(
        (got.cor.max_share - want.2).abs() < 2e-4,
        "{tag} max_share: got {:.4} want {:.4}",
        got.cor.max_share,
        want.2
    );
    assert!(
        (got.k3_amp_rms_pct - want.3).abs() < 2e-4,
        "{tag} k3_rms: got {:.4} want {:.4}",
        got.k3_amp_rms_pct,
        want.3
    );
}

/// Assert all 4 Part 2A [`K3SlopeRow`] measurements match [`PINNED_K3_SLOPES`].
pub fn assert_part2a_slopes(rows: &[K3SlopeRow]) {
    assert_eq!(rows.len(), PINNED_K3_SLOPES.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_K3_SLOPES).enumerate() {
        let tag = format!("p2a row={i}");
        assert_eq!((g.pick, g.corner_idx), (w.0, w.1), "{tag}");
        assert!((g.two_deg_pt - w.2).abs() < 2e-5, "{tag} two_deg");
        assert!((g.neg_two_deg_pt - w.3).abs() < 2e-5, "{tag} neg_two_deg");
        for (a, b) in g.rises_pt.into_iter().zip(w.4) {
            assert!(
                (a - b).abs() < 2e-4,
                "{tag} rises {:?} != {:?}",
                g.rises_pt,
                w.4
            );
        }
        assert!((g.slope_c1_pt_per_pct - w.5).abs() < 2e-5, "{tag} c1");
        assert!((g.quad_c2_pt_per_pct2 - w.6).abs() < 2e-5, "{tag} c2");
        assert!((g.lin_max_resid_pt - w.7).abs() < 2e-5, "{tag} lin_res");
        assert!((g.quad_max_resid_pt - w.8).abs() < 2e-5, "{tag} quad_res");
        assert!((g.true_k3_margin_pct - w.9).abs() < 2e-4, "{tag} true_k3");
        assert!((g.lin2_k3_margin_pct - w.10).abs() < 2e-4, "{tag} lin2_k3");
    }
}

/// Assert all 3 Part 2C [`Derated1MhzRow`] measurements match [`PINNED_DERATED_1MHZ`].
pub fn assert_part2c_derated(rows: &[Derated1MhzRow]) {
    assert_eq!(rows.len(), PINNED_DERATED_1MHZ.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_DERATED_1MHZ).enumerate() {
        let tag = format!("p2c row={i} ({})", g.label);
        assert!((g.tau_ps - w.0).abs() < 2e-3, "{tag} tau_ps");
        assert!((g.two_deg_pt - w.1).abs() < 2e-5, "{tag} two_deg");
        for (gs, ws) in g.set.iter().zip(&w.2) {
            assert_eq!(gs.0, ws.0, "{tag} k");
            assert!(
                (gs.1 - ws.1).abs() < 1e-9 && (gs.2 - ws.2).abs() < 1e-9,
                "{tag} set"
            );
        }
        assert!(
            g.nom_functional && g.block_nom.functional && g.block_jcor.functional,
            "{tag}"
        );
        assert!((g.block_nom.used - w.3).abs() < 2e-4, "{tag} nom used");
        assert!((g.block_nom.kept_pt - w.4).abs() < 2e-4, "{tag} nom kept0");
        assert!((g.block_jcor.used - w.5).abs() < 2e-4, "{tag} jcor used");
        assert!((g.block_jcor.kept_pt - w.6).abs() < 2e-4, "{tag} jcor kept");
        for (gr, wr) in g.block_jcor.g_rel.iter().zip(&w.7) {
            for (x, y) in gr.iter().zip(wr) {
                assert!((x - y).abs() < 2e-6, "{tag} g_rel");
            }
        }
        assert_hot_model_pin(g.model, w.8, &format!("{tag} base"));
        assert_hot_model_pin(g.model_retuned, w.9, &format!("{tag} ret"));
    }
}

/// Assert all 10 Part 2D live `ngspice 45.2` runs match [`PINNED_LIVE_HOT`].
pub fn assert_part2d_live(res: &[LiveHotResult]) {
    assert_eq!(res.len(), PINNED_LIVE_HOT.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_HOT).enumerate() {
        let tag = format!("p2d-live run={i:02} ({})", g.spec.label);
        assert_eq!(g.held, w.0, "{tag} held");
        assert_eq!((g.tt.0, g.tt.1), (w.1.0, w.1.1), "{tag} TT");
        assert!((g.tt.3 - w.1.2).abs() < 2e-4, "{tag} TT ms");
        assert_eq!(
            (g.corner.0, g.corner.1, g.corner.2),
            (w.2.0, w.2.1, w.2.2),
            "{tag} COR"
        );
        assert!((g.corner.3 - w.2.3).abs() < 2e-4, "{tag} COR ms");
        assert!((g.k3_amp_rms_pct - w.3.0).abs() < 2e-4, "{tag} k3_rms");
        assert!((g.k3_amp_max_pct - w.3.1).abs() < 2e-4, "{tag} k3_max");
    }
}

/// Replay and assert all Part 2B deterministic `σ_comp` and `10 MHz` hot-retune sweeps.
pub fn verify_part2b_deterministic(taus: &[[CornerTau; 5]; 2], workers: usize) {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let base_sc = [
        Schedule::Guarded(GUARDED_070, WEIGHTS_070),
        Schedule::Guarded(GUARDED_060, WEIGHTS_060),
    ];
    for (ri, (pick, ci)) in [(0, 1), (0, 3), (1, 1), (1, 3)].into_iter().enumerate() {
        let tau_c = taus[pick][ci + 1].tau_s;
        let d_c = design_for_tau(pick, tau_c);
        let cdev = corner_device(pick, PINNED_CORNER_SETS[pick][ci]);
        for (si, &sig) in SIGMA_GRID_V.iter().enumerate() {
            let sl = Slow { noise: sig, ..LOOP };
            let got = sweep_hot_model(
                (&d_c, tau_c),
                (&d_c, tau_c),
                (&sl, &base_sc[pick], 0.25),
                (&tt_devs[pick], &cdev),
                workers,
            );
            assert_hot_model_pin(
                got,
                PINNED_HOT_SIGMA_SWEEP[ri][si],
                &format!("p2b sig ri={ri} si={si}"),
            );
        }
        if pick == 0 {
            let hi = usize::from(ci == 3);
            for (si, sl) in [LOOP, LOOP_SIG05].into_iter().enumerate() {
                let got = sweep_hot_model(
                    (&d_c, tau_c),
                    (&d_c, tau_c),
                    (&sl, &SCHED_070_HOT, 0.25),
                    (&tt_devs[0], &cdev),
                    workers,
                );
                assert_hot_model_pin(
                    got,
                    PINNED_HOT_10M_RETUNE[hi][si],
                    &format!("p2b 10m ret hi={hi} si={si}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_anchor::JOINT_BLOCK_G_REL_MIN;

    #[test]
    fn part2_pinned_slopes_floor_derating_and_live_invariants() {
        // First-order linear leakage dominates k3 at 125 C: negative amp lowers E, positive raises E,
        // quadratic curvature makes true sub-percent k3 16-18% wider than +/-2% linear interp.
        for row in &PINNED_K3_SLOPES {
            assert!(row.4[0] < 0.0 && row.4[3] < 0.0 && row.4[4] > 0.0 && row.4[7] > 0.0);
            assert!(row.5 > 0.1 && row.6 > 0.0 && row.8 < 0.05 * row.7);
            let ratio = row.9 / row.10;
            assert!(ratio > 1.16 && ratio < 1.18, "ratio={ratio}");
        }
        // 10 MHz retune lifts SS/FF 125 C hold substantially (124/150 SS, 141/150 FF);
        // 1 MHz 125 C stays <= 1/150 across all sigma.
        assert_eq!(PINNED_HOT_10M_RETUNE[0][1].0, 124);
        assert_eq!(PINNED_HOT_10M_RETUNE[1][1].0, 141);
        for row in &PINNED_HOT_SIGMA_SWEEP[2..] {
            for pt in row {
                assert!(pt.0 <= 1, "1 MHz 125 C unexpectedly held: {pt:?}");
            }
        }
        // Derating widens 1 MHz k3 margin and keeps 8-phase block G_rel >= 0.95.
        assert!(PINNED_DERATED_1MHZ[0].4 < 30.0 && PINNED_DERATED_1MHZ[1].4 > 55.0);
        for row in &PINNED_DERATED_1MHZ {
            for gr in row.7 {
                for v in gr {
                    assert!(v >= JOINT_BLOCK_G_REL_MIN);
                }
            }
        }
        // Live 10 MHz FF 125 C retuned holds 3/3 at 1024/1024; 1 MHz FF 125 C ff=0 fails even at sigma=0.
        for row in &PINNED_LIVE_HOT[0..3] {
            assert_eq!(row.2.0, 1024);
        }
        assert!(PINNED_LIVE_HOT[5].2.0 < 400 && PINNED_LIVE_HOT[6].2.0 == 0);
        assert_eq!(PINNED_LIVE_HOT[7].2.0, 1024);
    }
}
