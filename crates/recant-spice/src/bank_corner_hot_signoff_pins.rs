//! Pinned deterministic and live `ngspice 45.2` BSIM-CMG OSDI tables for
//! issue #1601 (Refs #586) Part 3 (`125 °C` hot closure completion):
//! - **Part 3.1 (`10 MHz SS/FF 125 °C` true-`k3` parity, closes `#1580` M2):**
//!   Re-judging on Part 2A's true sub-percent `k3` (`0.7% / 0.9%`) lifts
//!   `FixedBankCtrlTt` `SCHED_070_HOT` (`σ = 0.5 mV`) model hold to `137/150`
//!   exact / `142/150` `C_nom`-3b LUT on `SS 125 °C` and `140/150` exact /
//!   `142/150` `C_nom`-3b LUT on `FF 125 °C` (`284/300 = 94.7%`), and lifts
//!   live `ngspice 45.2` to **`6/6` `1024/1024`** (`3/3 SS + 3/3 FF` parity,
//!   including `#1580`'s `SS trim` `960 -> 1024` and new `SS d286m` `1024/1024`).
//! - **Part 3.2 (`1 MHz 0.60 V 125 °C` `offset = 0` deadband ablation):**
//!   In the `ff = 0.0` model grid (`PINNED_1M_DEADBAND_FF0`), nonzero offsets
//!   (`0.1–1.0 mV`) actually hold `120–121/150` at low/zero noise because
//!   `ff = 0` starts locked on the `4` drift cases and a deadband freezes them
//!   there, whereas `offset = 0, σ = 0` drops to `0/150` as sign-LMS dithers;
//!   at `ff = ±0.25`, hold is `0–3/150` across all noisy `(offset, σ > 0)` and
//!   `0–30/150` at `σ = 0`. Live `ngspice 45.2` on `CASES[2]` (`trim`, whose
//!   trim offset is uncancelled by `ff = 0`) shows zeroing comparator offset
//!   unlocks `#1580`'s frozen deadband (`0/1024`, `k3 = 0.1192%` -> `934/1024`
//!   TRUE / `728/1024` LIN2, `k3 = 0.0263%/0.0601%` at `offset = 0, σ = 0,
//!   ff = 0`), yet still hits the irreducible sign-LMS limit-cycle floor
//!   (`757/1024` at `σ=0.5 mV, ff=0` and `748/1024` at `σ=0.25 mV, ff=+0.25`,
//!   with pinned `bank_slow_cost` `Δη` in [`PINNED_1M_SIGMA_DELTA_ETA`]),
//!   proving `1 MHz 0.60 V 125 °C` requires operating-point derating.
//! - **Part 3.3 (`SS/FF` `1 MHz` derated operating-point characterization):**
//!   `SS 0.60 V 85 °C` (`τ = 113.133 ps`, `k3 = 0.5%`, `kept0 = 17.9439 pt`,
//!   block `G_rel >= 0.9790`, `FixedBankCtrlTt` model `6 -> 49/150`) and
//!   `SS 0.70 V 125 °C` (`τ = 37.600 ps`, `k3 = 0.6%`, `kept0 = 46.6376 pt`,
//!   block `G_rel >= 0.9867`, model `28 -> 80/150`) complete `SS/FF`
//!   characterization alongside `FF` (`38 -> 103/150`, `56 -> 103/150`). All
//!   `6/6` live `FixedBankCtrlTt` runs hold `1024/1024` on `TT` margins
//!   (`SS 85 °C trim` and `FF 85 °C d286m` hold `1024/1024` on corner margins
//!   too), while all `4/4` `d286p` runs remain open on corner margins, exiting
//!   purely on `k3` (`by_h = [0, 162..459, 0, 0, 0]`, `565–862/1024`) from `k3`
//!   post-hold creep after global hold latches (`cycle ~2,687–2,911`) under
//!   `SCHED_060_HOT`'s throttled `w_3 = 0.20` (`0.05×` step).

use crate::bank_corner_evens::CornerCStageRow;
use crate::bank_corner_hot::Derated1MhzRow;
use crate::bank_corner_hot_pins::{DeratedPin, HotModelPin, assert_hot_model_pin};
use crate::bank_corner_hot_signoff::{
    sweep_1m_deadband_ablation, sweep_10m_hot_rejudge, sweep_ff_derated_fixed_tt,
};
use crate::bank_corner_hot_signoff_run::LiveHotSignoffResult;
use crate::bank_corner_relock::CornerTau;

/// Compact Part 3.1 `10 MHz` re-judgment pin: `(ci, sig, trim, lin2_pin, true_pin, tt_hold)`.
pub type Rejudge10mPin = (usize, usize, usize, HotModelPin, HotModelPin, usize);

/// Pinned Part 3.1 `10 MHz SS/FF 125 °C` `FixedBankCtrlTt` `SCHED_070_HOT` re-judgment (`8` rows).
pub const PINNED_10M_HOT_REJUDGE: [Rejudge10mPin; 8] = [
    (
        1,
        0,
        0,
        (101, 491, 0.4111, 0.0470),
        (120, 359, 0.3523, 0.0470),
        150,
    ),
    (
        1,
        0,
        1,
        (99, 559, 0.4993, 0.0489),
        (121, 537, 0.4280, 0.0489),
        149,
    ),
    (
        1,
        1,
        0,
        (116, 278, 0.3004, 0.0397),
        (137, 227, 0.2575, 0.0397),
        150,
    ),
    (
        1,
        1,
        1,
        (127, 239, 0.3194, 0.0381),
        (142, 226, 0.2738, 0.0381),
        150,
    ),
    (
        3,
        0,
        0,
        (118, 415, 0.3430, 0.0543),
        (129, 391, 0.3049, 0.0543),
        148,
    ),
    (
        3,
        0,
        1,
        (125, 421, 0.4216, 0.0545),
        (133, 409, 0.3747, 0.0545),
        146,
    ),
    (
        3,
        1,
        0,
        (133, 443, 0.3402, 0.0479),
        (140, 428, 0.3024, 0.0479),
        148,
    ),
    (
        3,
        1,
        1,
        (138, 256, 0.2750, 0.0438),
        (142, 209, 0.2445, 0.0438),
        150,
    ),
];

/// Pinned Part 3.2 `1 MHz FF 125 °C` (`true k3 = 0.3%`) `offset × sigma` ablation at `ff = 0.0`.
pub const PINNED_1M_DEADBAND_FF0: [[HotModelPin; 4]; 5] = [
    [
        (0, 887, 0.729, 0.0595),
        (30, 983, 0.820, 0.0626),
        (121, 1024, 0.796, 0.0341),
        (120, 374, 0.200, 0.0168),
    ],
    [
        (0, 624, 0.695, 0.0534),
        (2, 411, 0.514, 0.0426),
        (120, 419, 0.466, 0.0200),
        (120, 283, 0.561, 0.0344),
    ],
    [
        (0, 540, 0.610, 0.0525),
        (0, 294, 0.501, 0.0397),
        (5, 506, 0.429, 0.0360),
        (120, 139, 0.261, 0.0162),
    ],
    [
        (0, 505, 0.612, 0.0497),
        (1, 343, 0.508, 0.0403),
        (1, 345, 0.490, 0.0380),
        (120, 49, 0.170, 0.0116),
    ],
    [
        (0, 727, 0.556, 0.0490),
        (0, 401, 0.559, 0.0418),
        (3, 508, 0.607, 0.0397),
        (0, 210, 0.304, 0.0396),
    ],
];

/// Pinned Part 3.2 `1 MHz FF 125 °C` (`true k3 = 0.3%`) `offset × sigma` ablation at `ff = ±0.25`.
pub const PINNED_1M_DEADBAND_FF25: [[HotModelPin; 4]; 5] = [
    [
        (0, 887, 0.729, 0.0634),
        (0, 1024, 1.354, 0.0731),
        (1, 1024, 0.827, 0.0801),
        (30, 1024, 0.693, 0.0893),
    ],
    [
        (0, 556, 0.852, 0.0541),
        (0, 411, 1.055, 0.0458),
        (1, 419, 0.632, 0.0484),
        (0, 433, 0.561, 0.0614),
    ],
    [
        (0, 540, 1.107, 0.0536),
        (0, 474, 0.900, 0.0420),
        (3, 297, 0.532, 0.0377),
        (0, 175, 0.330, 0.0372),
    ],
    [
        (0, 577, 0.754, 0.0499),
        (1, 674, 0.911, 0.0432),
        (2, 378, 0.505, 0.0402),
        (30, 383, 0.598, 0.0517),
    ],
    [
        (0, 727, 0.940, 0.0509),
        (0, 470, 1.005, 0.0464),
        (3, 792, 0.909, 0.0450),
        (0, 257, 0.395, 0.0441),
    ],
];

/// Pinned Part 3.2 `bank_slow_cost` `Δη` `(lo, hi)` vs baseline `σ = 1 mV, M = 32`
/// on `1 MHz FF 125 °C` (`τ = 43.1437 ps`) for finite `SIGMA_ABL_V[0..3]`
/// (`[0.50, 0.25, 0.10] mV`; `σ = 0.0` is `-inf`).
pub const PINNED_1M_SIGMA_DELTA_ETA: [(f64, f64); 3] = [
    (-0.00667, -0.01667),
    (-0.03333, -0.08333),
    (-0.22000, -0.55000),
];

/// Pinned Part 3.3 `FF` derated `FixedBankCtrlTt` `[FF 85 °C 0.60 V, FF 125 °C 0.70 V]`: `(base, ret)`.
pub const PINNED_FF_DERATED_FIXTT: [(HotModelPin, HotModelPin); 2] = [
    ((38, 618, 0.3385, 0.0715), (103, 515, 0.5858, 0.0654)),
    ((56, 448, 0.2977, 0.0709), (103, 399, 0.4163, 0.0613)),
];

/// Pinned Part 3.3 `SS` `1 MHz` derated operating points (`[SS 0.60 V 85 °C, SS 0.70 V 125 °C]`).
#[allow(clippy::approx_constant)]
pub const PINNED_SS_DERATED_1MHZ: [DeratedPin; 2] = [
    (
        113.133,
        0.15004,
        [
            (3, 2.0, 0.005),
            (5, 2.8, 0.025),
            (7, 16.1, 0.061),
            (9, 45.0, 0.200),
        ],
        0.3735,
        17.9439,
        0.4253,
        18.0550,
        [[0.979011, 0.984814], [0.982459, 0.985767]],
        (6, 712, 0.6128, 0.0745),
        (49, 651, 0.5649, 0.0627),
    ),
    (
        37.600,
        0.51000,
        [
            (3, 2.0, 0.006),
            (5, 2.9, 0.032),
            (7, 14.7, 0.069),
            (9, 45.0, 0.200),
        ],
        0.3726,
        46.6376,
        0.4221,
        46.8748,
        [[0.986682, 0.990094], [0.988739, 0.990630]],
        (28, 469, 0.5236, 0.0684),
        (80, 596, 0.5842, 0.0688),
    ),
];

/// Compact Part 3 live `ngspice 45.2` run pin:
/// `(held, (tt_w, tt_l, tt_ms), (lin2_w, lin2_l, lin2_ms), (tru_w, tru_l, tru_rel, tru_ms), (k3_rms, k3_max), by_h_k3)`.
pub type LiveHotSignoffPin = (
    Option<usize>,
    (usize, usize, f64),
    (usize, usize, f64),
    (usize, usize, bool, f64),
    (f64, f64),
    usize,
);

/// Pinned Part 3 live `ngspice 45.2` `6,144`-cycle validation (`15` runs).
pub const PINNED_LIVE_HOT_SIGNOFF: [LiveHotSignoffPin; 15] = [
    (
        Some(575),
        (1024, 0, 0.0796),
        (1024, 0, 0.0869),
        (1024, 0, false, 0.0796),
        (0.0333, 0.0695),
        0,
    ),
    (
        Some(2783),
        (1024, 0, 0.0972),
        (1024, 0, 0.1338),
        (1024, 0, false, 0.1189),
        (0.0727, 0.1071),
        0,
    ),
    (
        Some(2815),
        (1024, 0, 0.0630),
        (1024, 0, 0.0760),
        (1024, 0, true, 0.0675),
        (0.0317, 0.0608),
        0,
    ),
    (
        Some(607),
        (1024, 0, 0.0573),
        (960, 64, 0.1624),
        (1024, 0, false, 0.1392),
        (0.0478, 0.0975),
        0,
    ),
    (
        Some(2303),
        (1024, 0, 0.0607),
        (1024, 0, 0.1205),
        (1024, 0, true, 0.1033),
        (0.0394, 0.0723),
        0,
    ),
    (
        Some(2879),
        (1024, 0, 0.0787),
        (1024, 0, 0.1065),
        (1024, 0, true, 0.0913),
        (0.0340, 0.0639),
        0,
    ),
    (
        Some(511),
        (1024, 0, 0.0387),
        (728, 168, 0.3005),
        (934, 68, false, 0.2003),
        (0.0263, 0.0601),
        90,
    ),
    (
        Some(511),
        (1024, 0, 0.0767),
        (584, 184, 0.4676),
        (757, 151, false, 0.3117),
        (0.0416, 0.0935),
        267,
    ),
    (
        Some(3007),
        (1024, 0, 0.0523),
        (588, 204, 0.4223),
        (748, 168, false, 0.2815),
        (0.0378, 0.0845),
        246,
    ),
    (
        Some(575),
        (1024, 0, 0.0515),
        (1024, 0, 0.0907),
        (1024, 0, false, 0.0907),
        (0.0205, 0.0416),
        0,
    ),
    (
        Some(2719),
        (1024, 0, 0.0811),
        (791, 127, 0.2874),
        (791, 127, false, 0.2874),
        (0.0637, 0.1437),
        233,
    ),
    (
        Some(2687),
        (1024, 0, 0.1032),
        (734, 244, 0.2629),
        (734, 244, false, 0.2629),
        (0.0947, 0.1840),
        290,
    ),
    (
        Some(2751),
        (1024, 0, 0.0768),
        (1024, 0, 0.1176),
        (1024, 0, true, 0.1176),
        (0.0556, 0.0823),
        0,
    ),
    (
        Some(2783),
        (1024, 0, 0.1074),
        (565, 286, 0.3437),
        (565, 286, false, 0.3437),
        (0.0965, 0.2062),
        459,
    ),
    (
        Some(2911),
        (1024, 0, 0.0771),
        (862, 114, 0.2507),
        (862, 114, false, 0.2507),
        (0.0839, 0.2005),
        162,
    ),
];

fn assert_deadband_pin(got: crate::bank_corner_hot::HotSweepMetrics, want: HotModelPin, tag: &str) {
    assert_eq!(
        (got.cor.total, got.cor.hold_ok, got.cor.longest_out),
        (150, want.0, want.1),
        "{tag}"
    );
    assert!(
        (got.cor.max_share - want.2).abs() < 1.5e-3,
        "{tag} ms {} != {}",
        got.cor.max_share,
        want.2
    );
    assert!((got.k3_amp_rms_pct - want.3).abs() < 2e-4, "{tag} k3_rms");
}

/// Replay and assert all Part 3 deterministic sweeps (`10 MHz` re-judgment,
/// `1 MHz` offset × sigma deadband ablation, and `FF` derated `FixedBankCtrlTt`).
pub fn verify_part3_deterministic(
    taus: &[[CornerTau; 5]; 2],
    cstage: &[[CornerCStageRow; 5]; 2],
    workers: usize,
) {
    let rej = sweep_10m_hot_rejudge(taus, cstage, workers);
    assert_eq!(rej.len(), PINNED_10M_HOT_REJUDGE.len());
    for (i, (g, w)) in rej.iter().zip(&PINNED_10M_HOT_REJUDGE).enumerate() {
        assert_eq!(
            (g.corner_idx, g.sigma_idx, g.trim_idx, g.true_k3.tt.hold_ok),
            (w.0, w.1, w.2, w.5)
        );
        assert_hot_model_pin(g.lin2, w.3, &format!("s3-rej {i} lin2"));
        assert_hot_model_pin(g.true_k3, w.4, &format!("s3-rej {i} true"));
    }
    let (abl0, abl25) = sweep_1m_deadband_ablation(taus, workers);
    for oi in 0..5 {
        for si in 0..4 {
            assert_deadband_pin(
                abl0[oi][si].metrics,
                PINNED_1M_DEADBAND_FF0[oi][si],
                &format!("s3-db0 o={oi} s={si}"),
            );
            assert_deadband_pin(
                abl25[oi][si].metrics,
                PINNED_1M_DEADBAND_FF25[oi][si],
                &format!("s3-db25 o={oi} s={si}"),
            );
            let de = abl0[oi][si].energy.delta_eta_vs_base;
            if si < 3 {
                let want = PINNED_1M_SIGMA_DELTA_ETA[si];
                assert!(
                    (de.0 - want.0).abs() < 1e-5 && (de.1 - want.1).abs() < 1e-5,
                    "s3-db-eta s={si} got={de:?} want={want:?}"
                );
            } else {
                assert!(de.0.is_infinite() && de.0.is_sign_negative());
            }
        }
    }
    let ff_der = sweep_ff_derated_fixed_tt(taus, workers);
    for (i, ((gb, gr), (wb, wr))) in ff_der.iter().zip(&PINNED_FF_DERATED_FIXTT).enumerate() {
        assert_hot_model_pin(*gb, *wb, &format!("s3-ffder {i} base"));
        assert_hot_model_pin(*gr, *wr, &format!("s3-ffder {i} ret"));
    }
}

/// Assert both Part 3.3 `SS` [`Derated1MhzRow`] characterizations match [`PINNED_SS_DERATED_1MHZ`].
pub fn assert_part3_ss_derated(rows: &[Derated1MhzRow]) {
    assert_eq!(rows.len(), PINNED_SS_DERATED_1MHZ.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_SS_DERATED_1MHZ).enumerate() {
        let tag = format!("s3-ssder row={i} ({})", g.label);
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

/// Assert all `15` Part 3 live `ngspice 45.2` runs match [`PINNED_LIVE_HOT_SIGNOFF`].
pub fn assert_part3_live_hot(res: &[LiveHotSignoffResult]) {
    assert_eq!(res.len(), PINNED_LIVE_HOT_SIGNOFF.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_HOT_SIGNOFF).enumerate() {
        let tag = format!("s3-live run={i:02} ({})", g.spec.label);
        assert_eq!(g.held, w.0, "{tag} held");
        assert_eq!((g.tt.0, g.tt.1), (w.1.0, w.1.1), "{tag} TT");
        assert!((g.tt.3 - w.1.2).abs() < 2e-4, "{tag} TT ms");
        assert_eq!((g.cor_lin2.0, g.cor_lin2.1), (w.2.0, w.2.1), "{tag} LIN2");
        assert!((g.cor_lin2.3 - w.2.2).abs() < 2e-4, "{tag} LIN2 ms");
        assert_eq!(
            (g.cor_true.0, g.cor_true.1, g.cor_true.2),
            (w.3.0, w.3.1, w.3.2),
            "{tag} TRUE"
        );
        assert!((g.cor_true.3 - w.3.3).abs() < 2e-4, "{tag} TRUE ms");
        assert!((g.k3_amp_rms_pct - w.4.0).abs() < 2e-4, "{tag} k3_rms");
        assert!((g.k3_amp_max_pct - w.4.1).abs() < 2e-4, "{tag} k3_max");
        assert_eq!(g.tail_by_harm[1], w.5, "{tag} by_h_k3");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_anchor::JOINT_BLOCK_G_REL_MIN;
    use crate::bank_corner_hot::loop_energy_trade;
    use crate::bank_corner_hot_signoff::SIGMA_ABL_V;
    use crate::bank_corner_relock::{LOOP, design_for_tau};

    #[test]
    fn part3_pinned_rejudge_deadband_and_ss_ff_derating_invariants() {
        // True-k3 re-judgment lifts all 6/6 live 10 MHz SS/FF 125 C runs to 1024/1024.
        for r in &PINNED_LIVE_HOT_SIGNOFF[0..6] {
            assert_eq!((r.1.0, r.3.0, r.5), (1024, 1024, 0));
        }
        assert_eq!(PINNED_10M_HOT_REJUDGE[3].4.0, 142);
        assert_eq!(PINNED_10M_HOT_REJUDGE[7].4.0, 142);
        // Zeroing comparator offset exposes the sign-LMS limit-cycle floor (0/150 at off=0, sig=0).
        assert_eq!(PINNED_1M_DEADBAND_FF0[4][3].0, 0);
        assert_eq!(PINNED_1M_DEADBAND_FF25[4][3].0, 0);
        assert!(PINNED_LIVE_HOT_SIGNOFF[6].3.0 > 900 && PINNED_LIVE_HOT_SIGNOFF[6].3.0 < 1024);
        // Verify pinned 1 MHz FF 125 C loop_energy_trade Δη against bank_slow_cost.
        let d_ff = design_for_tau(1, 43.1437e-12);
        for (si, &want) in PINNED_1M_SIGMA_DELTA_ETA.iter().enumerate() {
            let de = loop_energy_trade(&d_ff, SIGMA_ABL_V[si], LOOP.m).delta_eta_vs_base;
            assert!(
                (de.0 - want.0).abs() < 1e-5 && (de.1 - want.1).abs() < 1e-5,
                "sig[{si}] got={de:?} want={want:?}"
            );
        }
        assert!(
            loop_energy_trade(&d_ff, SIGMA_ABL_V[3], LOOP.m)
                .delta_eta_vs_base
                .0
                .is_infinite()
        );
        // SS derated blocks stay functional with G_rel >= 0.95; all 6 live derated runs hold 1024/1024 TT.
        for r in &PINNED_SS_DERATED_1MHZ {
            for gr in r.7 {
                for v in gr {
                    assert!(v >= JOINT_BLOCK_G_REL_MIN);
                }
            }
        }
        assert!(PINNED_SS_DERATED_1MHZ[0].4 < 20.0 && PINNED_SS_DERATED_1MHZ[1].4 > 40.0);
        for r in &PINNED_LIVE_HOT_SIGNOFF[9..15] {
            assert_eq!(r.1.0, 1024);
        }
        assert_eq!(PINNED_LIVE_HOT_SIGNOFF[9].3.0, 1024);
        assert_eq!(PINNED_LIVE_HOT_SIGNOFF[12].3.0, 1024);
    }
}
