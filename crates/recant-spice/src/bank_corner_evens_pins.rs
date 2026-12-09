//! Pinned live `ngspice 45.2` BSIM-CMG OSDI tables for issue #1562 (Refs #586)
//! Part 3 (`#1550` modeling disclosures):
//! - Part 3A: Live corner `C_stage(cond)` (`tgate_cap::max_over_swing` across
//!   all `5` `BOUNDING_CORNERS` × `2` picks = `30` `.ac` runs) combining active
//!   corner `c_device(cond, V_dd)` (`0.0300..0.0411 fF`) + SRAM TT Liberty
//!   `c_gates` (`0.2900 fF` vs LVT `0.3216 fF`) + ASAP7 median metal wire
//!   `c_metal` (`0.6712 fF`). Real nominal corner `C_stage(cond)` spans
//!   `0.9911..1.0023 fF` (`−4.36%..−3.28%` vs `#1550`'s fixed `1.036296 fF` LVT
//!   TT data, `< ±0.63%` across corners around SRAM TT). Adding BEOL `±15%`
//!   wire spread expands `C_stage(cond)` to `0.8905..1.1029 fF`
//!   (`−14.07%..+6.43%` vs `#1550`, `±10.7%` around SRAM TT). Alone, this sits
//!   inside Part 1's `[−40%, +35%]` (`10 MHz`) and `[−30%, +40%]` (`1 MHz`) trim
//!   windows. Combined with 3-bit LUT quantization error, `10 MHz` stays inside
//!   (`1.131 × 1.0363 / 0.8910 = 1.315`, `+31.5% <= +35%`), whereas `1 MHz FF 125 °C`
//!   (`code 0` `+24.5%` LUT + BEOL-low `0.8994 fF` vs `#1550`'s `1.0363 fF`) reaches
//!   `1.434` (`+43.4% > +40%`), requiring either a 4-bit LUT or centering the
//!   3-bit LUT on real `C_nom` (`0.995 fF` -> `+37.7% <= +40%`).
//! - Part 3B: True corner-derived even-trap vectors (`TrappedEnv::model_evens`
//!   on corner `Ctx::new_at` at `after_waves = 0` + corner `measure_corner_switch`
//!   on `CORNER_SAFE_BANK`) across all `8` extreme corner-pick pairs (`trimmed`
//!   `Code(169)`) plus `2` leaky `Code(0)` states at `1 MHz SS/FF 125 °C`.
//!   **Cell budget breach (pinned):** `7/10` vectors exceed `FROZEN_EVEN_BUDGET`
//!   (`[0.50, 0.45]×` own `2°` cost): `10 MHz SS 125 °C` (`0.6372× > 0.50×`) and
//!   all `6` `1 MHz` rows (`0.6662×, 1.4433×, 1.7962×, 0.7283×, 0.7638×, 1.3557×
//!   > 0.45×`; `3/6` exceed `1.0×`). Parts 1 and 2 continue judging slow-loop hold
//!   against `Device.even = FROZEN_EVEN_BUDGET`. All `10` cases stay block-functional
//!   (`used = 0.3846..0.4286`) with `#142` `G_rel >= 0.998202` (`<= 0.180%` drop,
//!   strictly inside `<= 1.0%`; slight `G_rel > 1.0` on cold/`Code(0)` evens —
//!   `lo` up to `1.000875`, `hi` up to `1.001594` — is single-seed `ramp/40`
//!   `Random` noise, not a real gain), while disclosing that `1 MHz 125 °C` sits
//!   on the high-leakage `kept0 = 51.31 / 63.72 pt` baseline with inherited rescued
//!   `Each == Shared` `η`, and that open-loop block `G_rel` holds `η` fixed
//!   (omitting `Code(0)`'s `17.4–39.9 Ω` switch-leakage loss already measured
//!   coupled in `#1489`).

use crate::bank_corner_evens::{CornerCStageRow, CornerEvenRow};
use crate::bank_trap_cap::CapCode;

/// Pinned Part 3A live corner `C_stage(cond)` rows
/// `[c_device_ff, c_gates_ff, c_metal_ff, c_nom_ff, c_beol_lo_ff, c_beol_hi_ff, tau_real_ps]`,
/// `[pick][BOUNDING_CORNERS]`.
pub const PINNED_CORNER_C_STAGE: [[[f64; 7]; 5]; 2] = [
    [
        [0.0349, 0.2900, 0.6712, 0.9960, 0.8954, 1.0967, 46.0051],
        [0.0311, 0.2900, 0.6712, 0.9922, 0.8916, 1.0929, 146.8879],
        [0.0305, 0.2900, 0.6712, 0.9917, 0.8910, 1.0923, 35.9814],
        [0.0411, 0.2900, 0.6712, 1.0023, 0.9016, 1.1029, 75.5432],
        [0.0400, 0.2900, 0.6712, 1.0012, 0.9005, 1.1018, 20.5928],
    ],
    [
        [0.0341, 0.2900, 0.6712, 0.9952, 0.8945, 1.0959, 185.1803],
        [0.0305, 0.2900, 0.6712, 0.9916, 0.8909, 1.0923, 1371.7880],
        [0.0300, 0.2900, 0.6712, 0.9911, 0.8905, 1.0918, 73.8391],
        [0.0399, 0.2900, 0.6712, 1.0011, 0.9004, 1.1017, 662.6764],
        [0.0389, 0.2900, 0.6712, 1.0001, 0.8994, 1.1007, 41.6353],
    ],
];

/// Compact pinned Part 3B row tuple:
/// `(pick, corner_idx, leaky_code0, code, max_v_mv, worst_ph, cell_scr_x, cell_3200_x, blk_used, kept0_pt, kept_ev_pt, g_rel)`.
pub type CornerEvenPin = (
    usize,
    usize,
    bool,
    CapCode,
    [f64; 3],
    usize,
    f64,
    f64,
    f64,
    f64,
    f64,
    [[f64; 2]; 2],
);

const C169: CapCode = CapCode::Code(169);
const C0: CapCode = CapCode::Code(0);

/// Pinned Part 3B live `ngspice 45.2` true corner-derived even-trap table (`10` rows:
/// `8` `trimmed(Code(169))` across `EXTREME_CORNERS × 2 picks` + `2` leaky `Code(0)`
/// at `1 MHz SS/FF 125 °C`).
pub const PINNED_CORNER_EVENS: [CornerEvenPin; 10] = [
    (
        0,
        0,
        false,
        C169,
        [1.478, 0.748, 0.304],
        1,
        0.2598,
        0.2645,
        0.4107,
        1.5274,
        1.5216,
        [[1.000142, 1.001038], [1.000805, 1.001314]],
    ),
    (
        1,
        0,
        false,
        C169,
        [1.230, 0.594, 0.232],
        2,
        0.6683,
        0.6662,
        0.4123,
        3.0626,
        3.0577,
        [[0.999448, 1.000059], [0.999873, 1.000210]],
    ),
    (
        0,
        1,
        false,
        C169,
        [1.503, 0.826, 0.327],
        2,
        0.6374,
        0.6372,
        0.4094,
        8.8058,
        8.8084,
        [[0.998672, 0.999093], [0.998790, 0.999129]],
    ),
    (
        1,
        1,
        false,
        C169,
        [1.457, 0.851, 0.326],
        2,
        1.4433,
        1.4433,
        0.4191,
        51.3079,
        51.3215,
        [[0.998202, 0.999151], [0.998202, 0.999151]],
    ),
    (
        1,
        1,
        true,
        C0,
        [1.303, 0.738, 0.280],
        6,
        1.7963,
        1.7962,
        0.3852,
        51.3079,
        51.2567,
        [[1.000105, 1.000658], [1.000105, 1.000658]],
    ),
    (
        0,
        2,
        false,
        C169,
        [1.473, 0.777, 0.316],
        2,
        0.4261,
        0.4225,
        0.4154,
        1.4028,
        1.3953,
        [[1.000019, 1.001236], [1.000875, 1.001594]],
    ),
    (
        1,
        2,
        false,
        C169,
        [1.231, 0.621, 0.243],
        2,
        0.7320,
        0.7283,
        0.4153,
        4.4664,
        4.4613,
        [[0.999143, 0.999774], [0.999490, 0.999889]],
    ),
    (
        0,
        3,
        false,
        C169,
        [1.499, 0.901, 0.337],
        2,
        0.4923,
        0.4920,
        0.4134,
        12.9566,
        12.9517,
        [[0.999104, 0.999677], [0.999178, 0.999700]],
    ),
    (
        1,
        3,
        false,
        C169,
        [1.568, 1.176, 0.364],
        6,
        0.7638,
        0.7638,
        0.4286,
        63.7200,
        63.6485,
        [[0.998364, 1.000139], [0.998364, 1.000139]],
    ),
    (
        1,
        3,
        true,
        C0,
        [1.529, 1.070, 0.324],
        6,
        1.3559,
        1.3557,
        0.3846,
        63.7200,
        63.5835,
        [[1.000538, 1.001573], [1.000538, 1.001573]],
    ),
];

/// Assert all 10 Part 3A [`CornerCStageRow`] measurements match pinned values.
pub fn assert_part3a_c_stage(rows: &[[CornerCStageRow; 5]; 2]) {
    for pick in 0..2 {
        for ci in 0..5 {
            let g = rows[pick][ci];
            let [cd, cg, cm, cnom, clo, chi, tr] = PINNED_CORNER_C_STAGE[pick][ci];
            let tag = format!("p3a p={pick} ci={ci}");
            assert!((g.c_device_ff - cd).abs() < 2e-4, "{tag} c_dev");
            assert!((g.c_gates_ff - cg).abs() < 2e-4, "{tag} c_gates");
            assert!((g.c_metal_ff - cm).abs() < 2e-4, "{tag} c_metal");
            assert!((g.c_stage_nom_ff - cnom).abs() < 2e-4, "{tag} c_nom");
            assert!((g.c_stage_beol_lo_ff - clo).abs() < 2e-4, "{tag} c_lo");
            assert!((g.c_stage_beol_hi_ff - chi).abs() < 2e-4, "{tag} c_hi");
            assert!((g.tau_real_ps - tr).abs() < 2e-4, "{tag} tau_real_ps");
        }
    }
}

/// Assert all 10 Part 3B [`CornerEvenRow`] measurements match pinned values.
pub fn assert_part3b_evens(rows: &[CornerEvenRow]) {
    assert_eq!(rows.len(), PINNED_CORNER_EVENS.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_CORNER_EVENS).enumerate() {
        let tag = format!("p3b row={i}");
        assert_eq!(
            (g.pick, g.corner_idx, g.leaky_code0, g.code),
            (w.0, w.1, w.2, w.3),
            "{tag}"
        );
        let got_v = [g.max_v2_mv, g.max_v4_mv, g.max_v6_mv];
        for (a, b) in got_v.into_iter().zip(w.4) {
            assert!((a - b).abs() < 2e-3, "{tag} maxV {got_v:?} != {:?}", w.4);
        }
        assert_eq!(g.worst_ph, w.5, "{tag} worst_ph");
        assert!((g.cell_screen_x - w.6).abs() < 2e-4, "{tag} cell_screen_x");
        assert!((g.cell_3200_x - w.7).abs() < 2e-4, "{tag} cell_3200_x");
        assert!(
            g.block_nom.functional && g.block_evens.functional,
            "{tag} functional"
        );
        assert!((g.block_evens.used - w.8).abs() < 2e-4, "{tag} blk used");
        assert!((g.block_nom.kept_pt - w.9).abs() < 2e-4, "{tag} kept0");
        assert!((g.block_evens.kept_pt - w.10).abs() < 2e-4, "{tag} kept_ev");
        for (gr, wr) in g.block_evens.g_rel.iter().zip(&w.11) {
            for (x, y) in gr.iter().zip(wr) {
                assert!(
                    (x - y).abs() < 2e-6,
                    "{tag} g_rel {:?} != {:?}",
                    g.block_evens.g_rel,
                    w.11
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_anchor::EVEN_BLOCK_G_DROP_MAX;
    use crate::bank_corner_evens::fixed_stage_metal_f;
    use crate::bank_trace::Stage;

    #[test]
    fn part3_pinned_c_stage_and_true_corner_even_invariants() {
        let stage_ref = Stage::of_data().unwrap();
        let c_m = fixed_stage_metal_f().unwrap() * 1e15;
        for rows in &PINNED_CORNER_C_STAGE {
            let tt_nom = rows[0][3];
            for &[cd, cg, cm, cnom, clo, chi, _] in rows {
                assert!((cm - c_m).abs() < 2e-4);
                assert!((cd + cg + cm - cnom).abs() < 3e-4);
                assert!((cd + cg + 0.85 * cm - clo).abs() < 3e-4);
                assert!((cd + cg + 1.15 * cm - chi).abs() < 3e-4);
                // Nominal C_stage varies < 0.7% across corners around SRAM TT and sits 3-4.5% below LVT TT data.
                assert!((cnom / tt_nom - 1.0).abs() < 0.007);
                let rel_1550 = cnom / (stage_ref.c * 1e15) - 1.0;
                assert!(rel_1550 < -0.03 && rel_1550 > -0.046);
                // Even with BEOL +/-15% wire spread, C_stage shift stays well inside Part 1's [-30%, +35%] trim window.
                assert!(clo / (stage_ref.c * 1e15) - 1.0 > -0.15);
                assert!(chi / (stage_ref.c * 1e15) - 1.0 < 0.07);
            }
        }
        let mut cell_breaches = 0usize;
        for row in &PINNED_CORNER_EVENS {
            assert!(row.8 < 0.5);
            if row.7 > crate::bank_anchor::FROZEN_EVEN_BUDGET[row.0] {
                cell_breaches += 1;
            }
            for r in row.11 {
                for v in r {
                    assert!(v >= 1.0 - EVEN_BLOCK_G_DROP_MAX, "even G_rel {v} < 0.99");
                }
            }
            // 1 MHz 125 C rows inherit Each == Shared rescued eta and high-leakage kept0 > 50 pt.
            if row.0 == 1 && (row.1 == 1 || row.1 == 3) {
                assert_eq!(row.11[0], row.11[1]);
                assert!(row.9 > 50.0);
            }
        }
        // 7/10 true corner even vectors exceed FROZEN_EVEN_BUDGET (10 MHz SS 125 C + all 6 1 MHz rows).
        assert_eq!(cell_breaches, 7);
    }
}
