//! Pinned deterministic and live `ngspice 45.2` BSIM-CMG OSDI tables for
//! issue #1731 (Refs #586) Part 1 (antipodal odd-harmonic strobing + `2×`-area
//! 8-point-mean DC comparator, lifting `CORNER_EVEN_POLICY` from `0/7` to `7/7`
//! while keeping `#663`'s `FROZEN_EVEN_BUDGET = [0.50, 0.45]×` intact):
//! - **DC rectification contrast (`4` worst-rail corner even vectors):**
//!   A 2-point antipodal sum `0.5 * (v(θ) + v(θ + π))` leaves `k = 2, 4, 6`
//!   uncancelled, biasing a 1-bit DC comparator by its skewed median
//!   `-0.54863..-0.74376 mV` at `1×` (`-1.09725..-1.48752 mV` at `2×`),
//!   whereas the 8-point full-cycle mean `(1/8) Σ_{j=0..7} v(θ_j)` cancels
//!   `k ∈ {1, 2, 3, 4, 5, 6, 7, 9}` to `<= 1.110e-16 V` (`< 1e-15 V`).
//! - **`2×`-area DC comparator (`DC_COMP_AREA = 2`) and `bank_slow_cost` `Δη`:**
//!   Pinned in [`PINNED_DC_AREA_ABLATION`] (replayed in `run_part1`): a `1×`
//!   DC comparator (`9` shots) suffers a `1/150` `5.842 mV` underdamped DC
//!   integrator ringing outlier on `1 MHz SS -40 °C 1×` (`149/150, b1 = 299`;
//!   `299/300, b1 = 299`), whereas `DC_COMP_AREA = 2` (`offset/√2, noise/√2`,
//!   charged as `STROBES + 2 = 10` unit comparator equivalents in
//!   `Cost::per_cycle_mode`, `+25%` comparator energy; unmodeled half-cycle
//!   track/hold switches, hold-cap `kT/C`, and differential reference circuits
//!   are disclosed) cuts `300`-run max DC excursion to `1.289 mV`
//!   (`300/300 b1 = 0`) at `Δη_mode = -0.000408..-0.001020` (`10 MHz`) /
//!   `-0.000556..-0.001389` (`1 MHz`) at `σ = 1.0 mV`, and `-0.001633..-0.004082`
//!   (`10 MHz`, `Δη_vs_base = -0.006531..-0.016327`) / `-0.002222..-0.005556`
//!   (`1 MHz`, `Δη_vs_base = -0.008889..-0.022222`) at `σ = 0.5 mV`.
//! - **Deterministic `150`-run sweeps (`0×/1×/2×`), `0×` trade-offs & `TT 25 °C`:**
//!   `Antipodal` achieves `0`-run hold drop and `b1 = 0` from `0×` to `1×` on
//!   all `4` corners (`150/150`, `150/150`, `150/150`, `144/144` vs `#1625`'s
//!   `SingleEnded` collapse to `7, 1, 45, 0 / 150`), and holds `150/150, l = 0,
//!   b1 = 0` even at `2×` on `10M SS -40`, `10M FF 125`, and `1M SS -40`
//!   (`1M FF 125 2×` keeps identical odd `ms = 0.1851` while the additive
//!   `5.78 mV` `2×` peak reaches `87.6%` of `6.60 mV` `WAVE_MARGIN`).
//!   *No-ripple (`0×`) trade-off vs `#1625` `SingleEnded`*: because `Antipodal`
//!   accumulates `32` DC comparator decisions per `M = 32` update instead of
//!   `SingleEnded`'s `256`, `0×` hold softens slightly on `1M FF 125 TT`
//!   (`149 l=45 -> 144 l=131`), `1M SS -40 COR` (`130 -> 123`), `10M SS -40 COR`
//!   (`l=175 -> 288`), and `TT 25 °C 1 MHz` (`147 l=44 -> 146 l=205`).
//! - **Live `ngspice 45.2` (`6` runs) and `CORNER_EVEN_POLICY` `7/7`:**
//!   All `4/4` `1×` runs hold `1024/1024, l = 0, rel = true, b1 = 0` on `TT`
//!   margins (`3/4` also `1024/1024` on corner margins; `10M FF 125` holds
//!   `1024/1024` on both `TT` and `COR` even at `2×`), with steady-tail ripple
//!   tracking `0.137%–0.631%` (`< 1%`), lifting all **`7/7`** breaching vectors
//!   from `PINNED_MULTISEED_EVENS` (via conservative bounding-corner proxy) to
//!   `admissible = true`.

use crate::bank_corner_antipodal::{AntipodalEnergyRow, DcRectContrast};
use crate::bank_corner_antipodal_dc::DcAreaAblationRow;
use crate::bank_corner_even_policy::CornerEvenVerdict;
use crate::bank_corner_even_signoff_pins::{LiveEvenSlowPin, RippleModelPin};
use crate::bank_corner_even_slow_run::{EvenRippleModelRow, LiveEvenSlowResult};
use crate::bank_corner_relock::RelockSummary;

/// Compact Part 1 DC rectification contrast pin:
/// `(pick, ci, sum_median_1x_mv, sum_median_2x_mv, min_1x_mv, max_1x_mv, rms_1x_mv)`.
pub type DcContrastPin = (usize, usize, f64, f64, f64, f64, f64);

/// Pinned Part 1 DC rectification contrast across `[10M SS-40, 10M FF125, 1M SS-40, 1M FF125]`.
pub const PINNED_DC_RECT_CONTRAST: [DcContrastPin; 4] = [
    (0, 0, -0.65150, -1.30301, -1.0053, 2.3898, 1.19096),
    (0, 3, -0.74376, -1.48752, -1.1196, 2.6104, 1.25934),
    (1, 0, -0.54863, -1.09725, -0.8503, 1.9644, 0.97985),
    (1, 3, -0.74293, -1.48585, -1.1790, 2.8922, 1.37298),
];

/// Compact Part 1 `bank_slow_cost` `Antipodal` energy pin:
/// `(pick, sigma_mv, ct_v2_pj, delta_comp_fj, delta_eta_mode, delta_eta_vs_base)`.
pub type AntipodalEnergyPin = (usize, f64, f64, (f64, f64), (f64, f64), (f64, f64));

/// Pinned Part 1 `bank_slow_cost` `Antipodal` (`10` vs `8` unit shots, `+25%`
/// comparator energy) `Δη` across `[10M σ=1mV, 10M σ=0.5mV, 1M σ=1mV, 1M σ=0.5mV]`.
pub const PINNED_ANTIPODAL_ENERGY: [AntipodalEnergyPin; 4] = [
    (
        0,
        1.0,
        19.6000,
        (8.0, 20.0),
        (-0.000408, -0.001020),
        (-0.000408, -0.001020),
    ),
    (
        0,
        0.5,
        19.6000,
        (32.0, 80.0),
        (-0.001633, -0.004082),
        (-0.006531, -0.016327),
    ),
    (
        1,
        1.0,
        14.4000,
        (8.0, 20.0),
        (-0.000556, -0.001389),
        (-0.000556, -0.001389),
    ),
    (
        1,
        0.5,
        14.4000,
        (32.0, 80.0),
        (-0.002222, -0.005556),
        (-0.008889, -0.022222),
    ),
];

/// Pinned Part 1 `150`-run `StrobeMode::Antipodal` even-ripple model sweeps
/// (`[0×, 1×, 2×]`) on `[10M SS-40, 10M FF125, 1M SS-40, 1M FF125]`: `(tt, cor)`.
pub const PINNED_ANTIPODAL_MODEL: [([RippleModelPin; 3], [RippleModelPin; 3]); 4] = [
    (
        [
            (150, 0, 0.1279, 0),
            (150, 0, 0.1279, 0),
            (150, 0, 0.1279, 0),
        ],
        [
            (86, 288, 0.2897, 0),
            (86, 288, 0.2897, 0),
            (86, 288, 0.2897, 0),
        ],
    ),
    (
        [
            (150, 0, 0.1363, 0),
            (150, 0, 0.1363, 0),
            (150, 0, 0.1363, 0),
        ],
        [
            (146, 183, 0.2294, 0),
            (146, 183, 0.2294, 0),
            (146, 183, 0.2294, 0),
        ],
    ),
    (
        [
            (150, 0, 0.1312, 0),
            (150, 0, 0.1312, 0),
            (150, 0, 0.1312, 0),
        ],
        [
            (123, 144, 0.2374, 0),
            (123, 144, 0.2374, 0),
            (123, 144, 0.2374, 0),
        ],
    ),
    (
        [
            (144, 131, 0.1851, 0),
            (144, 131, 0.1851, 0),
            (1, 289, 0.1851, 25342),
        ],
        [
            (0, 978, 0.9489, 0),
            (0, 978, 0.9489, 0),
            (0, 978, 0.9489, 25342),
        ],
    ),
];

/// Compact Part 1 `DC_COMP_AREA` (`1×` vs `2×`) ablation pin:
/// `(area, hold_150, b1_150, hold_300, b1_300, max_dc_excursion_mv)`.
pub type DcAreaPin = (usize, usize, usize, usize, usize, f64);

/// Pinned Part 1 `DC_COMP_AREA ∈ {1, 2}` ablation on `1 MHz SS -40 °C 1×`.
pub const PINNED_DC_AREA_ABLATION: [DcAreaPin; 2] =
    [(1, 149, 299, 299, 299, 5.842), (2, 150, 0, 300, 0, 1.289)];

/// Pinned Part 1 `TT 25 °C` (`0×`) regression (`[(SingleEnded, Antipodal); 2]`
/// for `[10 MHz, 1 MHz]`).
pub const PINNED_ANTIPODAL_TT_REG: [(RippleModelPin, RippleModelPin); 2] = [
    ((150, 0, 0.1435, 0), (150, 0, 0.1456, 0)),
    ((147, 44, 0.1662, 0), (146, 205, 0.1910, 0)),
];

/// Pinned Part 1 live `ngspice 45.2` `6,144`-cycle `Antipodal` even-ripple runs
/// (`6` runs matching `live_even_slow_matrix()`).
pub const PINNED_LIVE_ANTIPODAL_SLOW: [LiveEvenSlowPin; 6] = [
    (
        Some(2367),
        6.3137e-3,
        7.4504e-2,
        0.00490,
        (1024, 0, 0.0741, 0),
        (1024, 0, 0.1319, 0),
    ),
    (
        Some(2815),
        4.0085e-3,
        6.7513e-2,
        0.00540,
        (1024, 0, 0.0745, 0),
        (1024, 0, 0.0904, 0),
    ),
    (
        Some(2815),
        2.0042e-3,
        3.3758e-2,
        0.00929,
        (1024, 0, 0.0745, 0),
        (1024, 0, 0.0904, 0),
    ),
    (
        Some(2335),
        5.2956e-3,
        8.3583e-2,
        0.00537,
        (1024, 0, 0.0468, 0),
        (1024, 0, 0.0998, 0),
    ),
    (
        Some(2655),
        2.7387e-3,
        5.3677e-2,
        0.00657,
        (1024, 0, 0.0809, 0),
        (282, 493, 0.4750, 0),
    ),
    (
        Some(2655),
        1.3689e-3,
        2.6840e-2,
        0.01158,
        (802, 201, 0.0809, 222),
        (282, 493, 0.4750, 222),
    ),
];

/// Assert [`DcRectContrast`] rows match [`PINNED_DC_RECT_CONTRAST`] and `< 1e-15 V` 8-pt mean.
pub fn assert_part1_dc_contrast(rows: &[DcRectContrast; 4]) {
    for (i, (g, w)) in rows.iter().zip(&PINNED_DC_RECT_CONTRAST).enumerate() {
        let tag = format!("r1-dc[{i}]");
        assert_eq!((g.pick, g.corner_idx), (w.0, w.1), "{tag}");
        assert!((g.sum_median_1x_mv - w.2).abs() < 2e-5, "{tag} med1x");
        assert!((g.sum_median_2x_mv - w.3).abs() < 2e-5, "{tag} med2x");
        assert!((g.sum_minmax_1x_mv.0 - w.4).abs() < 2e-4, "{tag} min1x");
        assert!((g.sum_minmax_1x_mv.1 - w.5).abs() < 2e-4, "{tag} max1x");
        assert!((g.sum_rms_1x_mv - w.6).abs() < 2e-5, "{tag} rms1x");
        assert!(g.mean8_max_err_1x_v < 1e-15, "{tag} mean8_1x");
        assert!(g.mean8_max_err_2x_v < 1e-15, "{tag} mean8_2x");
    }
}

/// Assert [`AntipodalEnergyRow`] trades match [`PINNED_ANTIPODAL_ENERGY`].
pub fn assert_part1_energy(rows: &[AntipodalEnergyRow; 4]) {
    for (i, (g, w)) in rows.iter().zip(&PINNED_ANTIPODAL_ENERGY).enumerate() {
        let tag = format!("r1-energy[{i}]");
        assert_eq!(g.pick, w.0, "{tag}");
        assert!((g.sigma_v * 1e3 - w.1).abs() < 1e-9, "{tag} sig");
        assert!((g.ct_v2_pj - w.2).abs() < 2e-4, "{tag} ct_v2");
        assert!((g.delta_comp_fj.0 - w.3.0).abs() < 1e-6, "{tag} dc_lo");
        assert!((g.delta_comp_fj.1 - w.3.1).abs() < 1e-6, "{tag} dc_hi");
        assert!((g.delta_eta_mode.0 - w.4.0).abs() < 2e-6, "{tag} de_mode0");
        assert!((g.delta_eta_mode.1 - w.4.1).abs() < 2e-6, "{tag} de_mode1");
        assert!(
            (g.delta_eta_vs_base.0 - w.5.0).abs() < 2e-6,
            "{tag} de_base0"
        );
        assert!(
            (g.delta_eta_vs_base.1 - w.5.1).abs() < 2e-6,
            "{tag} de_base1"
        );
    }
}

fn assert_rm_pin(got: RelockSummary, want: RippleModelPin, tag: &str) {
    assert_eq!(
        (got.total, got.hold_ok, got.longest_out, got.band_1st_fails),
        (150, want.0, want.1, want.3),
        "{tag}"
    );
    assert!((got.max_share - want.2).abs() < 2e-4, "{tag} ms");
}

/// Assert `DC_COMP_AREA ∈ {1, 2}` ablation rows match [`PINNED_DC_AREA_ABLATION`].
pub fn assert_part1_dc_area_ablation(rows: &[DcAreaAblationRow; 2]) {
    for (g, w) in rows.iter().zip(&PINNED_DC_AREA_ABLATION) {
        assert_eq!(
            (g.area, g.hold_150, g.b1_150, g.hold_300, g.b1_300),
            (w.0, w.1, w.2, w.3, w.4),
            "r1-dc-area {}x",
            w.0
        );
        assert!(
            (g.max_dc_excursion_mv - w.5).abs() < 2e-3,
            "r1-dc-area {}x max_dc {} != {}",
            w.0,
            g.max_dc_excursion_mv,
            w.5
        );
    }
}

/// Assert `Antipodal` model sweeps and `TT 25 °C` regression match pins.
pub fn assert_part1_antipodal_model(
    rows: &[EvenRippleModelRow],
    tt_reg: &[(RelockSummary, RelockSummary); 2],
) {
    assert_eq!(rows.len(), PINNED_ANTIPODAL_MODEL.len());
    for (i, (g, (wt, wc))) in rows.iter().zip(&PINNED_ANTIPODAL_MODEL).enumerate() {
        for s in 0..3 {
            assert_rm_pin(g.tt[s], wt[s], &format!("r1-mod[{i}] s={s} TT"));
            assert_rm_pin(g.cor[s], wc[s], &format!("r1-mod[{i}] s={s} COR"));
        }
    }
    for (p, ((gse, gap), (wse, wap))) in tt_reg.iter().zip(&PINNED_ANTIPODAL_TT_REG).enumerate() {
        assert_rm_pin(*gse, *wse, &format!("r1-tt[{p}] SE"));
        assert_rm_pin(*gap, *wap, &format!("r1-tt[{p}] AP"));
    }
}

/// Assert all `6` Part 1 live `ngspice 45.2` `Antipodal` runs match pins.
pub fn assert_part1_live_antipodal(res: &[LiveEvenSlowResult]) {
    assert_eq!(res.len(), PINNED_LIVE_ANTIPODAL_SLOW.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_ANTIPODAL_SLOW).enumerate() {
        let tag = format!("r1-live[{i}] ({})", g.spec.label);
        let tail_mx = g.tail_track_err.into_iter().fold(0.0f64, f64::max);
        let full_mx = g.track_err.into_iter().fold(0.0f64, f64::max);
        assert_eq!(g.held, w.0, "{tag} held");
        assert!(tail_mx < 0.01 && (tail_mx - w.1).abs() < 2e-5, "{tag} trk");
        assert!((full_mx - w.2).abs() < 2e-4, "{tag} full_trk");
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

/// Assert all `7/7` `CORNER_EVEN_POLICY` verdicts pass admissibility cleanly.
pub fn assert_part1_policy_7of7(verdicts: &[CornerEvenVerdict; 7]) {
    for (i, v) in verdicts.iter().enumerate() {
        assert!(
            v.admissible
                && v.tt_budget_unchanged
                && v.seeds_ok
                && v.block_functional
                && v.block_g_ok
                && v.slow_loop_immune
                && v.ripple_fidelity_ok,
            "r1-policy[{i}] failed: {v:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_antipodal::{
        antipodal_energy_trades, measure_dc_rectification_contrast, worst_even_phasors_pinned,
    };
    use crate::bank_corner_even_policy::{
        CORNER_EVEN_POLICY, CornerEvenEvidence, check_corner_even_admissible,
    };
    use crate::bank_corner_even_signoff_pins::PINNED_MULTISEED_EVENS;
    use crate::bank_corner_g::BOUNDING_CORNERS;
    use crate::bank_corner_relock::CornerTau;
    use crate::bank_corner_relock_pins::PINNED_CORNER_TAUS;
    use crate::bank_trace::Stage;

    fn pinned_taus() -> [[CornerTau; 5]; 2] {
        let c_stage = Stage::of_data().unwrap().c;
        std::array::from_fn(|pick| {
            std::array::from_fn(|ci| {
                let [rmin, rmid, rmax, vin, tau_ps] = PINNED_CORNER_TAUS[pick][ci];
                CornerTau {
                    pick,
                    cond: BOUNDING_CORNERS[ci],
                    r_on_min_ohm: rmin,
                    r_on_mid_ohm: rmid,
                    r_on_max_ohm: rmax,
                    v_in_worst_v: vin,
                    c_stage_f: c_stage,
                    tau_s: tau_ps * 1e-12,
                }
            })
        })
    }

    #[test]
    fn part1_antipodal_dc_contrast_energy_and_7of7_policy_invariants() {
        let taus = pinned_taus();
        let worst_ev = worst_even_phasors_pinned();
        assert_part1_dc_contrast(&measure_dc_rectification_contrast(&taus, &worst_ev));
        assert_part1_energy(&antipodal_energy_trades(&taus));
        // Zero drop from 0x to 1x and b1 == 0 on all 4 corners under Antipodal.
        for (tt, _) in &PINNED_ANTIPODAL_MODEL {
            assert_eq!(tt[0].0, tt[1].0);
            assert_eq!(tt[1].3, 0);
        }
        // All 4 live 1x runs hold 1024/1024 TT with b1 == 0 and tail_trk < 1%.
        for idx in [0usize, 1, 3, 4] {
            let r = PINNED_LIVE_ANTIPODAL_SLOW[idx];
            assert!(r.1 < 0.01 && r.4.0 == 1024 && r.4.3 == 0);
        }
        // All 7/7 breaching vectors from PINNED_MULTISEED_EVENS pass CornerEvenPolicy.
        let verdicts: [CornerEvenVerdict; 7] = std::array::from_fn(|idx| {
            let m = PINNED_MULTISEED_EVENS[idx];
            let block_seeds =
                std::array::from_fn::<_, 3, _>(|s| (true, [[m.6[s]; 2], [m.7[s]; 2]]));
            let row_idx = m.0 * 2 + usize::from(!m.1.is_multiple_of(2));
            let trk = if m.0 == 0 {
                PINNED_LIVE_ANTIPODAL_SLOW[0]
                    .1
                    .max(PINNED_LIVE_ANTIPODAL_SLOW[1].1)
            } else {
                PINNED_LIVE_ANTIPODAL_SLOW[3]
                    .1
                    .max(PINNED_LIVE_ANTIPODAL_SLOW[4].1)
            };
            check_corner_even_admissible(
                &CORNER_EVEN_POLICY,
                &CornerEvenEvidence {
                    block_seeds: &block_seeds,
                    slow_hold_0x: PINNED_ANTIPODAL_MODEL[row_idx].0[0].0,
                    slow_hold_1x: PINNED_ANTIPODAL_MODEL[row_idx].0[1].0,
                    slow_b1_1x: PINNED_ANTIPODAL_MODEL[row_idx].0[1].3,
                    live_ripple_track_err: trk,
                },
            )
        });
        assert_part1_policy_7of7(&verdicts);
    }
}
