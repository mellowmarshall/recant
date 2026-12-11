//! Pinned live `ngspice 45.2` BSIM-CMG OSDI tables for issue #1826 (Refs #586)
//! Part 3 (direct `7/7` zero-proxy `CORNER_EVEN_POLICY`, replacing `#1625`/
//! `#1815`'s bounding-corner proxy):
//! - **Exact worst-rail (`r5`) `[V_2, V_4, V_6]` complex phasors (`7` breaching
//!   vectors):**
//!   Confirms `#1815`'s bounding-corner proxy was strictly non-bounding on
//!   `10M SS 125 °C Code(169)` (`|V_2| = 1.503 > 1.499 mV`) and `1M FF -40 °C
//!   Code(169)` (`|V| = [1.231, 0.621, 0.243] > [1.230, 0.594, 0.232] mV`);
//!   worst-`|V_2|` rail `r5` matches `PINNED_CORNER_EVENS` `|V_2|` & `|V_6|`
//!   on all `7/7` vectors (`|V_4|` matches on `5/7`, and is `1.085 <= 1.176 mV`
//!   / `0.987 <= 1.070 mV` on `1M FF 125 °C` where `|V_4|` peaks on another rail).
//! - **`5` new direct live `ngspice 45.2` `6,144`-cycle `Antipodal` `1×` runs**
//!   at each previously proxy-only vector's own corner `τ(cond)` and own
//!   phasors (`10M-SS125-c169`, `1M-SS125-c169`, `1M-SS125-c0`, `1M-FFm40-c169`,
//!   `1M-FF125-c0`):
//!   All `5/5` hold `1024/1024, l = 0, rel = true, b1 = 0` on frozen `TT`
//!   margins (`ms = 0.0669–0.0813`) with steady-tail ripple tracking
//!   `0.308%–0.522%` (`< 1%`); on corner margins, `10M-SS125-c169` and
//!   `1M-FFm40-c169` hold `1024/1024`, while `1M-SS125-c169`/`c0` hold
//!   `79/1024` (`l = 592, ms = 0.9893`) and `1M-FF125-c0` holds `282/1024`
//!   (`l = 493, ms = 0.4750`).
//! - **Direct `7/7` `CORNER_EVEN_POLICY` verdicts (ideal direct, T/H `3/7` own + `4/7` surrogate):**
//!   Pairing `#1815`'s `2` direct vectors (`1M-SSm40-c169`, `1M-FF125-c169`)
//!   with these `5` new direct vectors yields **`7/7` strictly direct (zero-proxy)
//!   `admissible = true`** under ideal `Antipodal` (`0× -> 1×` holds out of `150`:
//!   `150 -> 150`, `150 -> 150`, `148 -> 148`, `148 -> 148`, `149 -> 149`,
//!   `144 -> 144`, `144 -> 144`; all `b1 = 0`, all `own_live_tail_trk <= 5.2956e-3 < 1%`),
//!   and honestly **`0/7` `admissible = false`** (`0/150` at `0×` and `1×`,
//!   `b1 = 153600`, evaluated against `tt_0x_ideal`) for the unbootstrapped
//!   `2`-fin `SRAM` T/H switch (`C_h* = 25 fF`, using own-corner T/H decks on
//!   `3/7` vectors and surrogate hot/cold T/H decks on `4/7`).

use crate::bank::Cx;
use crate::bank_corner_direct_policy::{
    DIRECT_BREACH_SPECS, DirectEvenVector, DirectLiveEvenResult, DirectPolicyRow,
};

/// Compact worst-rail even-phasor pin `(vec_idx, worst_rail, [(re, im); 3])`.
pub type DirectPhasorPin = (usize, usize, [(f64, f64); 3]);

/// Pinned exact worst-rail (`r5`) `[V_2, V_4, V_6]` `(re, im)` volt phasors for
/// all `7` breaching vectors in [`DIRECT_BREACH_SPECS`] order:
/// `(vec_idx, worst_rail, [(re, im); 3])`.
pub const PINNED_DIRECT_EVEN_PHASORS: [DirectPhasorPin; 7] = [
    (
        0,
        5,
        [
            (-1.170_811e-3, -3.770_352e-4),
            (5.406_702e-4, 2.471_121e-4),
            (-2.032_724e-4, -1.121_012e-4),
        ],
    ),
    (
        1,
        5,
        [
            (-1.441_834e-3, -4.250_012e-4),
            (7.620_928e-4, 3.187_759e-4),
            (-2.981_038e-4, -1.347_882e-4),
        ],
    ),
    (
        2,
        5,
        [
            (-1.404_088e-3, -3.894_796e-4),
            (7.411_170e-4, 4.187_432e-4),
            (-2.911_507e-4, -1.461_106e-4),
        ],
    ),
    (
        3,
        5,
        [
            (-1.279_811e-3, 2.471_303e-4),
            (7.370_879e-4, 4.309_687e-5),
            (-2.794_991e-4, -3.424_274e-6),
        ],
    ),
    (
        4,
        5,
        [
            (-1.159_661e-3, -4.132_197e-4),
            (5.519_788e-4, 2.840_426e-4),
            (-2.040_160e-4, -1.325_577e-4),
        ],
    ),
    (
        5,
        5,
        [
            (-1.510_593e-3, -4.217_337e-4),
            (9.292_686e-4, 5.605_098e-4),
            (-3.210_526e-4, -1.720_401e-4),
        ],
    ),
    (
        6,
        5,
        [
            (-1.497_201e-3, 3.078_269e-4),
            (9.843_886e-4, 7.536_888e-5),
            (-3.235_159e-4, -9.452_839e-6),
        ],
    ),
];

/// Compact pin for one of the `5` new direct live `ngspice 45.2` `Antipodal` `1×` runs:
/// `(vec_idx, held, tail_trk, full_trk, band, (tt_w, tt_l, tt_rel, tt_ms, tt_b1), (cor_w, cor_l, cor_ms, cor_b1))`.
pub type DirectLivePin = (
    usize,
    Option<usize>,
    f64,
    f64,
    f64,
    (usize, usize, bool, f64, usize),
    (usize, usize, f64, usize),
);

/// Pinned `5` new direct live `ngspice 45.2` `6,144`-cycle `Antipodal` `1×` runs.
pub const PINNED_DIRECT_LIVE5: [DirectLivePin; 5] = [
    (
        1,
        Some(2527),
        4.1517e-3,
        6.9565e-2,
        0.00498,
        (1024, 0, true, 0.0681, 0),
        (1024, 0, 0.0956, 0),
    ),
    (
        2,
        Some(2399),
        4.2410e-3,
        6.0006e-2,
        0.00761,
        (1024, 0, true, 0.0813, 0),
        (79, 592, 0.9893, 0),
    ),
    (
        3,
        Some(2399),
        4.9443e-3,
        6.9931e-2,
        0.00700,
        (1024, 0, true, 0.0813, 0),
        (79, 592, 0.9893, 0),
    ),
    (
        4,
        Some(2431),
        5.2161e-3,
        8.0052e-2,
        0.00499,
        (1024, 0, true, 0.0669, 0),
        (1024, 0, 0.0669, 0),
    ),
    (
        6,
        Some(2655),
        3.0840e-3,
        6.0409e-2,
        0.00631,
        (1024, 0, true, 0.0809, 0),
        (282, 493, 0.4750, 0),
    ),
];

/// Compact direct `7/7` zero-proxy policy pin:
/// `(vec_idx, (id_0x, id_1x, id_b1, id_adm), (fe_0x, fe_1x, fe_b1, fe_adm), own_trk)`.
pub type DirectPolicyPin = (
    usize,
    (usize, usize, usize, bool),
    (usize, usize, usize, bool),
    f64,
);

/// Pinned direct `7/7` zero-proxy `CORNER_EVEN_POLICY` table (ideal `Antipodal`
/// `7/7` vs unbootstrapped `2`-fin `SRAM` T/H `C_h* = 25 fF` `0/7`).
pub const PINNED_DIRECT_POLICY_7OF7: [DirectPolicyPin; 7] = [
    (0, (150, 150, 0, true), (0, 0, 153600, false), 5.2956e-3),
    (1, (150, 150, 0, true), (0, 0, 153600, false), 4.1517e-3),
    (2, (148, 148, 0, true), (0, 0, 153600, false), 4.2410e-3),
    (3, (148, 148, 0, true), (0, 0, 153600, false), 4.9443e-3),
    (4, (149, 149, 0, true), (0, 0, 153600, false), 5.2161e-3),
    (5, (144, 144, 0, true), (0, 0, 153600, false), 2.7387e-3),
    (6, (144, 144, 0, true), (0, 0, 153600, false), 3.0840e-3),
];

/// Assert all `7` extracted [`DirectEvenVector`] phasors match [`PINNED_DIRECT_EVEN_PHASORS`].
pub fn assert_part3_direct_vectors(vecs: &[DirectEvenVector; 7]) {
    for (i, (g, w)) in vecs.iter().zip(&PINNED_DIRECT_EVEN_PHASORS).enumerate() {
        let tag = format!("p3-vec[{i}:{}]", DIRECT_BREACH_SPECS[i].label);
        assert_eq!((g.vec_idx, g.worst_rail), (w.0, w.1), "{tag}");
        for q in 0..3 {
            let want = Cx::new(w.2[q].0, w.2[q].1);
            assert!((g.phasors[q] - want).abs() < 2e-8, "{tag} q={q}");
        }
    }
}

/// Assert all `5` direct live `ngspice 45.2` runs match [`PINNED_DIRECT_LIVE5`].
pub fn assert_part3_direct_live5(res: &[DirectLiveEvenResult; 5]) {
    for (i, (g, w)) in res.iter().zip(&PINNED_DIRECT_LIVE5).enumerate() {
        let tag = format!("p3-live[{i}:{}]", DIRECT_BREACH_SPECS[w.0].label);
        assert_eq!((g.vec_idx, g.held), (w.0, w.1), "{tag} meta");
        assert!(
            g.tail_track_err_max < 0.01 && (g.tail_track_err_max - w.2).abs() < 2e-5,
            "{tag} tail_trk"
        );
        assert!((g.full_track_err_max - w.3).abs() < 2e-4, "{tag} full_trk");
        assert!((g.tail_max_band - w.4).abs() < 2e-5, "{tag} band");
        assert_eq!(
            (g.tt.0, g.tt.1, g.tt.2, g.tt.4),
            (w.5.0, w.5.1, w.5.2, w.5.4),
            "{tag} TT"
        );
        assert!((g.tt.3 - w.5.3).abs() < 2e-4, "{tag} TT ms");
        assert_eq!(
            (g.cor.0, g.cor.1, g.cor.4),
            (w.6.0, w.6.1, w.6.3),
            "{tag} COR"
        );
        assert!((g.cor.3 - w.6.2).abs() < 2e-4, "{tag} COR ms");
    }
}

/// Assert all `7` direct zero-proxy [`DirectPolicyRow`] rows match [`PINNED_DIRECT_POLICY_7OF7`].
pub fn assert_part3_direct_7of7_policy(rows: &[DirectPolicyRow; 7]) {
    for (i, (g, w)) in rows.iter().zip(&PINNED_DIRECT_POLICY_7OF7).enumerate() {
        let tag = format!("p3-pol[{i}:{}]", DIRECT_BREACH_SPECS[i].label);
        assert_eq!(g.vec_idx, w.0, "{tag}");
        assert_eq!(
            (
                g.tt_0x_ideal.hold_ok,
                g.tt_1x_ideal.hold_ok,
                g.tt_1x_ideal.band_1st_fails,
                g.verdict_ideal.admissible,
            ),
            w.1,
            "{tag} ideal"
        );
        assert_eq!(
            (
                g.tt_0x_fe.hold_ok,
                g.tt_1x_fe.hold_ok,
                g.tt_1x_fe.band_1st_fails,
                g.verdict_frontend.admissible,
            ),
            w.2,
            "{tag} fe25fF"
        );
        assert!(
            g.own_live_tail_trk < 0.01 && (g.own_live_tail_trk - w.3).abs() < 2e-5,
            "{tag} trk"
        );
        assert!(
            g.verdict_ideal.admissible
                && g.verdict_ideal.tt_budget_unchanged
                && g.verdict_ideal.seeds_ok
                && g.verdict_ideal.block_functional
                && g.verdict_ideal.block_g_ok
                && g.verdict_ideal.slow_loop_immune
                && g.verdict_ideal.ripple_fidelity_ok,
            "{tag} ideal verdict flags"
        );
        assert!(
            !g.verdict_frontend.admissible && !g.verdict_frontend.slow_loop_immune,
            "{tag} fe verdict flags"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_antipodal_pins::PINNED_LIVE_ANTIPODAL_SLOW;
    use crate::bank_corner_even_signoff_pins::{PINNED_MULTISEED_EVENS, pinned_worst_even_cx};
    use crate::bank_corner_evens_pins::PINNED_CORNER_EVENS;

    #[test]
    fn part3_direct_7of7_phasors_cross_check_and_non_bounding_proxy_proof() {
        let p_ev = pinned_worst_even_cx();
        for (i, &(vi, rail, ph)) in PINNED_DIRECT_EVEN_PHASORS.iter().enumerate() {
            assert_eq!((vi, rail), (i, 5));
            let sp = DIRECT_BREACH_SPECS[i];
            let ms = PINNED_MULTISEED_EVENS[i];
            assert_eq!((sp.pick, sp.corner_idx, sp.leaky_code0), (ms.0, ms.1, ms.2));
            let ce = PINNED_CORNER_EVENS
                .iter()
                .find(|r| r.0 == sp.pick && r.1 == sp.corner_idx && r.2 == sp.leaky_code0)
                .unwrap();
            for q in 0..3 {
                let mv = Cx::new(ph[q].0, ph[q].1).abs() * 1e3;
                if q == 0 || q == 2 || i < 5 {
                    assert!((mv - ce.4[q]).abs() < 1.5e-3, "vec {i} q={q}");
                } else {
                    assert!(mv <= ce.4[q] + 1.5e-3, "vec {i} q={q}");
                }
            }
        }
        let v_10m_ss125 = Cx::new(
            PINNED_DIRECT_EVEN_PHASORS[1].2[0].0,
            PINNED_DIRECT_EVEN_PHASORS[1].2[0].1,
        )
        .abs();
        assert!(v_10m_ss125 > p_ev[0][1][0].abs());
        for q in 0..3 {
            let v_ffm40 = Cx::new(
                PINNED_DIRECT_EVEN_PHASORS[4].2[q].0,
                PINNED_DIRECT_EVEN_PHASORS[4].2[q].1,
            )
            .abs();
            assert!(v_ffm40 > p_ev[1][0][q].abs());
        }
        assert_eq!(
            PINNED_DIRECT_POLICY_7OF7[0].3,
            PINNED_LIVE_ANTIPODAL_SLOW[3].1
        );
        assert_eq!(
            PINNED_DIRECT_POLICY_7OF7[5].3,
            PINNED_LIVE_ANTIPODAL_SLOW[4].1
        );
        for (slot, row) in PINNED_DIRECT_LIVE5.iter().enumerate() {
            assert_eq!(row.5.0, 1024);
            assert!(row.5.2 && row.5.4 == 0 && row.2 < 0.01);
            assert_eq!(PINNED_DIRECT_POLICY_7OF7[row.0].3, row.2);
            assert_eq!(DIRECT_BREACH_SPECS[row.0].new_live_idx, Some(slot));
        }
        assert!(
            PINNED_DIRECT_POLICY_7OF7
                .iter()
                .all(|r| r.1.3 && r.1.2 == 0)
        );
        assert!(
            PINNED_DIRECT_POLICY_7OF7
                .iter()
                .all(|r| !r.2.3 && r.2.2 > 0)
        );
    }
}
