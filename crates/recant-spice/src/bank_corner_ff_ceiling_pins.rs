//! Pinned deterministic and live `ngspice 45.2` BSIM-CMG OSDI tables for
//! issue #1731 (Refs #586) Part 3 (`FF 125 °C` upper `+Δτ/τ` ceiling
//! resolution, `FixedBankCtrlTt`, `MODEL_SETS` = `150` runs/pt):
//! - **Strict `#1580` pass ceiling (`>= 148/150, longest <= 55, b1 = 0`):**
//!   On `FF 125 °C`, both picks only satisfy `longest <= 55` at `r = 1.00×`
//!   (`149/150, l = 18` at `10 MHz`; `149/150, l = 45` at `1 MHz` in
//!   `PINNED_CORNER_RATIOS`) before finite-sample seed tails lift `longest`
//!   above `55` at `r >= 1.10×`. Across `[1.00×..2.00×]` (`10 MHz`), hold stays
//!   `>= 143/150` (`143/150` at `1.50×` in `PINNED_CORNER_RATIOS`; `147/146` at
//!   `1.60×/2.00×`); across `[1.00×..3.00×]` (`1 MHz`), hold stays `>= 139/150`
//!   (`139/150` at `1.35×` in `PINNED_CORNER_RATIOS`; `142/145/144` at
//!   `1.60×/2.00×/3.00×`).
//! - **Grid-resolved `150`-run `b1 == 0` threshold and `ω_9 τ_est` scaling:**
//!   - `10 MHz FF 125 °C` (`τ_plant = 21.3152 ps`): last `b1 == 0` grid point is
//!     `r = 3.10×` (`τ_est = 66.08 ps`, `ω_9 τ_est = 0.03737`,
//!     `Δ(ω_9 τ)² = 1.251e-3`, `114/150`); first `b1 > 0` grid point is `r = 3.20×`
//!     (`b1 = 1`, `106/150`); first `0/150` collapse is `r = 5.00×`
//!     (`ω_9 τ_est = 0.06027`, `Δ(ω_9 τ)² = 3.487e-3`, `b1 = 84,109`), hitting
//!     total `b1 = 153,600` saturation at `r >= 6.00×` (`ω_9 τ_est >= 0.07232`).
//!   - `1 MHz FF 125 °C` (`τ_plant = 43.1437 ps`): last `b1 == 0` grid point is
//!     `r = 8.75×` (`τ_est = 377.51 ps`, `ω_9 τ_est = 0.02135`,
//!     `Δ(ω_9 τ)² = 4.498e-4`, `100/150`); first `b1 > 0` grid point is `r = 9.00×`
//!     (`b1 = 286`, `95/150`); first `0/150` collapse is `r = 15.00×`
//!     (`ω_9 τ_est = 0.03660`, `Δ(ω_9 τ)² = 1.333e-3`, `b1 = 3,531`), hitting
//!     total `b1 = 153,600` saturation at `r >= 25.00×` (`ω_9 τ_est >= 0.06099`).
//!   - Both picks saturate `b1 = 153,600` at comparable `ω_9 τ_est ≈ 0.061–0.072`
//!     (`Δ(ω_9 τ)² ≈ 3.71e-3–5.09e-3`), strictly below the `SS -40 °C` ratio
//!     (`7.20× / 33.20×`), proving a single `SS -40 °C`-fixed controller
//!     collapses `0/150, b1 = 153,600` on `FF 125 °C`.
//! - **Live `ngspice 45.2` `6,144`-cycle boundary runs (`4` runs):**
//!   Inside-cliff runs survive with `b1 = 0` (`10M 3.10×`: `922/1024, l = 90,
//!   ms = 0.1683`; `1M 8.75×`: `1024/1024, l = 0, rel = false, ms = 0.0950`),
//!   while outside-cliff runs collapse (`10M 5.00×`: `0/1024, held = None,
//!   ms = 7.0047, b1 = 923`; `1M 15.00×`: `102/1024, l = 505, ms = 0.7985` TT /
//!   `0/1024, ms = 10.3801` COR; note `rel = true` on both outside runs reflects
//!   `tail(...).lock` checking `1.0×` full margin near the end of the `6,144`-cycle
//!   record, e.g. `lock = Some((6043, 0, None))` on `10M 5.00×`, not joint-share lock).

use crate::bank_corner_beol_lut::RatioPin;
use crate::bank_corner_ff_ceiling::{FfCeilingPoint, LiveFfCeilingResult};

/// Pinned `10 MHz FF 125 °C` upper ratio sweep (`14` points matching `FF_CEIL_GRID_10M`).
pub const PINNED_FF_CEIL_10M: [RatioPin; 14] = [
    (147, 121, 0.1776, 0),
    (146, 143, 0.1719, 0),
    (138, 215, 0.3501, 0),
    (120, 740, 0.4705, 0),
    (114, 896, 0.5160, 0),
    (106, 917, 0.6485, 1),
    (89, 1008, 0.7127, 33),
    (70, 1024, 1.0636, 80),
    (6, 1024, 1.6207, 1623),
    (0, 1024, 8.0149, 84109),
    (0, 1024, 26.4199, 153600),
    (0, 1024, 46.5340, 153600),
    (0, 1024, 61.0015, 153600),
    (0, 1024, 98.1160, 153600),
];

/// Pinned `1 MHz FF 125 °C` upper ratio sweep (`17` points matching `FF_CEIL_GRID_1M`).
pub const PINNED_FF_CEIL_1M: [RatioPin; 17] = [
    (142, 132, 0.2401, 0),
    (145, 106, 0.1941, 0),
    (144, 242, 0.2451, 0),
    (139, 226, 0.2078, 0),
    (134, 411, 0.2709, 0),
    (122, 695, 0.5282, 0),
    (117, 349, 0.3361, 0),
    (100, 680, 0.4469, 0),
    (95, 1024, 0.5765, 286),
    (85, 1024, 0.4603, 252),
    (74, 1024, 0.7892, 222),
    (38, 1024, 1.3192, 1140),
    (0, 1024, 3.4583, 3531),
    (0, 1024, 9.9645, 128849),
    (0, 1024, 26.9621, 153600),
    (0, 1024, 50.3097, 153600),
    (0, 1024, 73.1982, 153600),
];

/// Compact Part 3 live `ngspice 45.2` boundary pin:
/// `(held, (tt_w, tt_l, tt_rel, tt_ms, tt_b1), (cor_w, cor_l, cor_ms, cor_b1))`.
pub type LiveFfCeilPin = (
    Option<usize>,
    (usize, usize, bool, f64, usize),
    (usize, usize, f64, usize),
);

/// Pinned Part 3 live `ngspice 45.2` `6,144`-cycle boundary runs (`4` runs).
pub const PINNED_LIVE_FF_CEIL: [LiveFfCeilPin; 4] = [
    (
        Some(4799),
        (922, 90, true, 0.1683, 0),
        (477, 354, 0.3044, 0),
    ),
    (None, (0, 1024, true, 7.0047, 923), (0, 1024, 14.8850, 923)),
    (
        Some(4191),
        (1024, 0, false, 0.0950, 0),
        (224, 333, 0.9187, 0),
    ),
    (
        Some(5759),
        (102, 505, true, 0.7985, 0),
        (0, 1024, 10.3801, 0),
    ),
];

fn assert_ff_rows(got: &[FfCeilingPoint], want: &[RatioPin], tag: &str) {
    assert_eq!(got.len(), want.len(), "{tag} len");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert_eq!(
            (
                g.tt.total,
                g.tt.hold_ok,
                g.tt.longest_out,
                g.tt.band_1st_fails
            ),
            (150, w.0, w.1, w.3),
            "{tag}[{i}] r={}",
            g.ratio
        );
        let tol = (w.2 * 1e-3).max(2e-4);
        assert!(
            (g.tt.max_share - w.2).abs() < tol,
            "{tag}[{i}] ms {} != {}",
            g.tt.max_share,
            w.2
        );
    }
}

/// Assert both `10 MHz` and `1 MHz` `FF 125 °C` upper-ceiling sweeps match pins.
pub fn assert_part3_ff_ceiling_model(r10: &[FfCeilingPoint], r1: &[FfCeilingPoint]) {
    assert_ff_rows(r10, &PINNED_FF_CEIL_10M, "r3-10m");
    assert_ff_rows(r1, &PINNED_FF_CEIL_1M, "r3-1m");
}

/// Assert all `4` Part 3 live `ngspice 45.2` boundary runs match [`PINNED_LIVE_FF_CEIL`].
pub fn assert_part3_live_ff_ceiling(res: &[LiveFfCeilingResult]) {
    assert_eq!(res.len(), PINNED_LIVE_FF_CEIL.len());
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_FF_CEIL).enumerate() {
        let tag = format!("r3-live[{i}] ({})", g.spec.label);
        assert_eq!(g.held, w.0, "{tag} held");
        assert_eq!(
            (g.tt.0, g.tt.1, g.tt.2, g.tt.4),
            (w.1.0, w.1.1, w.1.2, w.1.4),
            "{tag} TT"
        );
        assert!(
            (g.tt.3 - w.1.3).abs() < (w.1.3 * 1e-3).max(2e-4),
            "{tag} TT ms"
        );
        assert_eq!(
            (g.corner.0, g.corner.1, g.corner.4),
            (w.2.0, w.2.1, w.2.3),
            "{tag} COR"
        );
        assert!(
            (g.corner.3 - w.2.2).abs() < (w.2.2 * 1e-3).max(2e-4),
            "{tag} COR ms"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_ff_ceiling::{FF_CEIL_GRID_1M, FF_CEIL_GRID_10M, omega9_tau_metrics};
    use crate::bank_corner_relock_pins::PINNED_CORNER_TAUS;

    #[test]
    fn part3_ff_ceiling_cliffs_dimensionless_invariants_and_live_collapse() {
        // Exact b1 == 0 survival cliff: 3.10x -> 3.20x (10 MHz) and 8.75x -> 9.00x (1 MHz).
        assert_eq!((FF_CEIL_GRID_10M[4], FF_CEIL_GRID_10M[5]), (3.1, 3.2));
        assert!(PINNED_FF_CEIL_10M[..=4].iter().all(|r| r.3 == 0));
        assert!(PINNED_FF_CEIL_10M[5..].iter().all(|r| r.3 > 0));
        assert_eq!((FF_CEIL_GRID_1M[7], FF_CEIL_GRID_1M[8]), (8.75, 9.0));
        assert!(PINNED_FF_CEIL_1M[..=7].iter().all(|r| r.3 == 0));
        assert!(PINNED_FF_CEIL_1M[8..].iter().all(|r| r.3 > 0));
        // SS -40 C ratio (7.20x / 33.20x) collapses 0/150 with b1 = 153,600 on both picks.
        assert_eq!(
            (PINNED_FF_CEIL_10M[11].0, PINNED_FF_CEIL_10M[11].3),
            (0, 153600)
        );
        assert_eq!(
            (PINNED_FF_CEIL_1M[15].0, PINNED_FF_CEIL_1M[15].3),
            (0, 153600)
        );
        // First full b1 = 153,600 saturation: 6.00x (10 MHz, idx 10) vs 25.00x (1 MHz, idx 14).
        assert_eq!(
            (PINNED_FF_CEIL_10M[10].3, PINNED_FF_CEIL_1M[14].3),
            (153600, 153600)
        );
        let tau10 = PINNED_CORNER_TAUS[0][4][4] * 1e-12;
        let tau1 = PINNED_CORNER_TAUS[1][4][4] * 1e-12;
        let (w10, _, dw10) = omega9_tau_metrics(10e6, tau10, tau10 * 6.0);
        let (w1, _, dw1) = omega9_tau_metrics(1e6, tau1, tau1 * 25.0);
        assert!((w10 - 0.07232).abs() < 1e-4 && (w1 - 0.06099).abs() < 1e-4);
        assert!(dw10 > 5.0e-3 && dw1 > 3.7e-3 && w10 / w1 < 1.25);
        // Live boundary contrast: inside-cliff runs survive with b1 == 0; outside runs collapse.
        assert!(PINNED_LIVE_FF_CEIL[0].1.0 >= 900 && PINNED_LIVE_FF_CEIL[0].1.4 == 0);
        assert!(PINNED_LIVE_FF_CEIL[1].1.0 == 0 && PINNED_LIVE_FF_CEIL[1].1.4 > 500);
        assert!(PINNED_LIVE_FF_CEIL[2].1.0 == 1024 && PINNED_LIVE_FF_CEIL[2].1.4 == 0);
        assert!(PINNED_LIVE_FF_CEIL[3].1.0 < 200 && PINNED_LIVE_FF_CEIL[3].2.0 == 0);
    }
}
