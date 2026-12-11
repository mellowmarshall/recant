//! Pinned live `ngspice 45.2` BSIM-CMG OSDI tables for issue #1826 (Refs #586)
//! Part 1 (real ASAP7 `nmos_sram` + `pmos_sram` transmission-gate antipodal
//! track/hold front-end across `10` PVT/frequency decks × `C_h ∈ {10, 25, 50,
//! 100} fF`, dummy half-size switch and leaky `Flavor::Slvt` causal controls,
//! honest `bank_slow_cost` `Δη_frontend`, and `150`-run closed-loop sweeps):
//! - **Hold-capacitor charge-integral consistency & passive dissipation (`40/40` points):**
//!   `kcl_rel_err ∈ [1.51e-5, 2.71e-4]` (`< 3e-4`, checking `|∫i_cap dt − C_h Δv| / (C_h V_dd)`
//!   across `C_h`) and `min_branch_diss_fj ∈ [0.450, 6.296] fJ > 0`.
//! - **Causal controls (`1 MHz FF 125 °C 0.60 V`):**
//!   Half-size `1`-fin dummy switch reduces charge-injection step from
//!   `1.324..0.141 mV` to `0.083..0.001 mV` (`>= 15×` at `10 fF` and `>= 47×` at
//!   `100 fF` within `±2e-3 mV` pin tolerance), while the Liberty-calibrated
//!   leaky `Flavor::Slvt` mutant suffers `15×–67×` larger half-cycle droop
//!   (`601.047, 599.909, 466.373, 273.847 mV` vs `SRAM` `39.885..4.113 mV`).
//! - **Honest unbootstrapped `2`-fin `0..V_dd` `SRAM` TG `R_on_max(cold) × I_off(hot)`
//!   Pareto wall (disclosed & pinned; `nfin = 2` fixed, not swept):**
//!   Residual even-to-odd leakage stays `<= 0.4514 mV` across all `40` points
//!   (`<= 0.3516 mV` at `C_h* = 25 fF`), confirming antipodal switches preserve
//!   even-ripple rejection. However, mid-ramp `SS -40 °C` tracking lag
//!   (`41.221..109.228 mV` at `10 MHz`, `33.576..79.655 mV` at `1 MHz`) paired
//!   with `FF 125 °C` half-cycle droop (`4.232..0.445 mV` at `10 MHz`,
//!   `39.885..4.113 mV` at `1 MHz`) yields a geometric-mean error
//!   `sqrt(trk_mid_cold * drp_half_hot)` of `6.97–13.21 mV` (`10 MHz 0.70 V`,
//!   ~`2×` across `C_h`), `18.10–36.59 mV` (`1 MHz 0.60 V`, ~`2×` across `C_h`),
//!   and `5.15–5.36 mV` (`1 MHz 0.60 V 85 °C`, nearly flat across `C_h`),
//!   collapsing `150`-run closed-loop hold to `0/150` on `9/10` decks (`1/150`
//!   on `1M-SS85-060V 10 fF`).
//!   Minimax `C_h* = 25 fF` (`CH_STAR_IDX = 1`) minimizes worst derated `TT
//!   max_share` (`0.7475` vs `1.7018 / 0.8574 / 1.4730`) with `σ_kTC_diff <=
//!   0.332 mV < 0.50 mV` and `E_th = 21.548 fJ` (`10 MHz`) / `15.732 fJ`
//!   (`1 MHz`), yielding `Δη_mode_fe = (-0.001508, -0.002120)` (`10 MHz σ=1mV`)
//!   and `(-0.003315, -0.006648)` (`1 MHz σ=0.5mV`).
//!   Model disclosures: (1) `e_gate_fj` integrates `.net()` on PWL gate sources
//!   (adiabatic ramp/RC dissipation `0.013–0.028 fJ`; a non-adiabatic CMOS clock
//!   buffer adds `~C_g V²` ~ `1 fJ/cycle`), (2) `kT/C` noise is drawn independently
//!   per strobe `j` (ignoring `j`/`j+4` hold-cap correlation, up to `√2` variance
//!   understatement), and (3) mitigations include gate-bootstrapped switches,
//!   low-leakage stacked T-switches, and per-corner strobe-timing trim (for
//!   cold mid-ramp lag).

use crate::bank_corner_even_signoff_pins::RippleModelPin;
use crate::bank_corner_relock::RelockSummary;
use crate::bank_corner_th::{FrontendEnergyRow, TH_CAPS_FF, ThDeckResult, ktc_noise_v};
use crate::bank_corner_th_sweep::ThCapSweepRow;

/// Pinned Part 1 BSIM-CMG T/H voltage metrics per `(deck 0..10, C_h 0..4)`:
/// `[track_flat_mv, track_mid_mv, qinj_max_mv, droop_half_mv, droop_dc_mv, even_to_odd_mv, dc_bias_mv]`.
pub const PINNED_TH_VOLTS: [[[f64; 7]; 4]; 10] = [
    [
        [0.001, 18.317, 1.299, 0.099, 0.180, 0.0816, -0.183],
        [0.002, 38.241, 0.543, 0.039, 0.071, 0.0124, -0.598],
        [0.004, 59.872, 0.276, 0.019, 0.035, 0.0584, -0.688],
        [0.007, 87.520, 0.139, 0.010, 0.018, 0.1008, -0.359],
    ],
    [
        [0.002, 41.221, 1.021, 0.051, 0.089, 0.0102, -1.959],
        [0.004, 63.949, 0.423, 0.020, 0.036, 0.1369, -2.375],
        [0.006, 84.119, 0.214, 0.010, 0.018, 0.1743, -2.134],
        [0.011, 109.228, 0.108, 0.005, 0.009, 0.1745, -1.435],
    ],
    [
        [0.001, 8.612, 1.790, 4.232, 7.578, 0.0611, -0.835],
        [0.002, 20.876, 0.754, 1.716, 3.152, 0.0566, -0.228],
        [0.004, 38.931, 0.384, 0.871, 1.596, 0.0565, 0.175],
        [0.007, 67.888, 0.194, 0.445, 0.803, 0.0488, 0.665],
    ],
    [
        [0.000, 5.323, 0.927, 0.699, 1.277, 0.2243, -0.273],
        [0.000, 14.664, 0.383, 0.278, 0.510, 0.3516, -0.729],
        [0.001, 27.871, 0.193, 0.139, 0.255, 0.2556, -1.522],
        [0.001, 44.727, 0.097, 0.069, 0.127, 0.0519, -2.359],
    ],
    [
        [0.000, 33.576, 0.706, 0.324, 0.567, 0.1870, -2.676],
        [0.000, 52.298, 0.289, 0.130, 0.227, 0.0377, -3.838],
        [0.001, 65.909, 0.146, 0.065, 0.113, 0.1124, -4.337],
        [0.002, 79.655, 0.073, 0.032, 0.057, 0.1426, -4.522],
    ],
    [
        [0.000, 1.444, 1.324, 39.885, 54.069, 0.3517, -3.164],
        [0.000, 3.626, 0.552, 16.194, 22.655, 0.1665, -2.590],
        [0.001, 7.295, 0.280, 8.158, 12.288, 0.0983, -1.731],
        [0.001, 14.454, 0.141, 4.113, 6.741, 0.0847, -1.146],
    ],
    [
        [0.000, 3.401, 0.868, 4.948, 8.244, 0.0836, -1.117],
        [0.000, 8.913, 0.356, 1.995, 3.536, 0.1717, -0.676],
        [0.001, 18.174, 0.179, 1.006, 1.813, 0.2188, -0.828],
        [0.002, 33.713, 0.090, 0.510, 0.918, 0.1540, -1.370],
    ],
    [
        [0.000, 1.948, 1.245, 7.798, 13.078, 0.1075, -1.740],
        [0.000, 4.972, 0.519, 3.145, 5.826, 0.0899, -0.875],
        [0.001, 10.137, 0.263, 1.583, 3.034, 0.1387, -0.626],
        [0.001, 19.876, 0.132, 0.800, 1.550, 0.1521, -0.740],
    ],
    [
        [0.000, 1.519, 1.231, 26.145, 34.714, 0.2814, -2.973],
        [0.000, 3.783, 0.508, 10.556, 14.847, 0.1427, -1.924],
        [0.001, 7.526, 0.257, 5.305, 8.292, 0.0799, -1.137],
        [0.002, 14.787, 0.129, 2.668, 4.416, 0.0602, -0.579],
    ],
    [
        [0.000, 0.861, 1.783, 41.205, 57.946, 0.4514, -3.300],
        [0.000, 2.144, 0.752, 16.720, 24.281, 0.1988, -2.727],
        [0.001, 4.286, 0.383, 8.412, 13.101, 0.1184, -1.778],
        [0.001, 8.553, 0.193, 4.230, 7.205, 0.0772, -1.003],
    ],
];

/// Pinned Part 1 BSIM-CMG T/H noise, energy & KCL metrics per `(deck 0..10, C_h 0..4)`:
/// `[sigma_ktc_diff_mv, e_gate_fj, e_sample_fj, kcl_rel_err, min_branch_diss_fj]`.
pub const PINNED_TH_ENERGY_KCL: [[[f64; 5]; 4]; 10] = [
    [
        [0.454, 0.021, 8.604, 1.95e-4, 0.609],
        [0.287, 0.021, 21.527, 1.27e-4, 1.507],
        [0.203, 0.021, 43.324, 9.55e-5, 3.004],
        [0.143, 0.021, 87.691, 7.07e-5, 6.002],
    ],
    [
        [0.401, 0.020, 8.609, 1.64e-4, 0.608],
        [0.254, 0.020, 21.576, 1.03e-4, 1.507],
        [0.179, 0.020, 43.464, 8.27e-5, 3.005],
        [0.127, 0.021, 88.056, 6.54e-5, 6.005],
    ],
    [
        [0.524, 0.025, 8.760, 2.19e-4, 0.637],
        [0.332, 0.025, 21.642, 9.15e-5, 1.556],
        [0.234, 0.025, 43.340, 7.27e-5, 3.054],
        [0.166, 0.025, 87.468, 7.45e-5, 6.051],
    ],
    [
        [0.454, 0.019, 6.317, 1.88e-4, 0.450],
        [0.287, 0.019, 15.714, 7.71e-5, 1.114],
        [0.203, 0.019, 31.432, 3.89e-5, 2.213],
        [0.143, 0.019, 63.034, 1.95e-5, 4.409],
    ],
    [
        [0.401, 0.013, 6.312, 1.59e-4, 0.450],
        [0.254, 0.014, 15.748, 6.52e-5, 1.111],
        [0.179, 0.014, 31.546, 3.28e-5, 2.212],
        [0.127, 0.014, 63.331, 1.65e-5, 4.414],
    ],
    [
        [0.524, 0.020, 7.362, 1.84e-4, 0.555],
        [0.332, 0.022, 16.850, 7.60e-5, 1.227],
        [0.234, 0.022, 32.565, 3.85e-5, 2.361],
        [0.166, 0.022, 64.035, 1.93e-5, 4.680],
    ],
    [
        [0.497, 0.020, 6.445, 1.46e-4, 0.462],
        [0.314, 0.020, 15.841, 5.98e-5, 1.139],
        [0.222, 0.020, 31.560, 3.01e-5, 2.254],
        [0.157, 0.020, 63.192, 1.51e-5, 4.451],
    ],
    [
        [0.497, 0.018, 6.562, 2.64e-4, 0.471],
        [0.314, 0.018, 15.949, 1.09e-4, 1.142],
        [0.222, 0.018, 31.621, 5.48e-5, 2.277],
        [0.157, 0.018, 63.087, 2.75e-5, 4.487],
    ],
    [
        [0.524, 0.028, 9.389, 1.43e-4, 0.689],
        [0.332, 0.028, 22.215, 5.92e-5, 1.604],
        [0.234, 0.028, 43.559, 2.99e-5, 3.153],
        [0.166, 0.028, 86.375, 1.81e-5, 6.270],
    ],
    [
        [0.524, 0.024, 9.905, 2.71e-4, 0.740],
        [0.332, 0.025, 22.803, 1.11e-4, 1.652],
        [0.234, 0.026, 44.156, 5.63e-5, 3.182],
        [0.166, 0.026, 86.864, 2.83e-5, 6.296],
    ],
];

/// Pinned causal control branch metrics on deck `5` (`1 MHz FF 125 °C 0.60 V`):
/// `[dummy_qinj_hi_mv, dummy_qinj_max_mv, dummy_droop_half_mv, slvt_droop_half_mv, slvt_droop_dc_mv]`.
pub const PINNED_TH_CONTROLS: [[f64; 5]; 4] = [
    [0.083, 0.083, 27.973, 601.047, 6.729],
    [0.014, 0.014, 12.580, 599.909, 259.929],
    [0.004, 0.004, 6.828, 466.373, 395.955],
    [0.001, 0.001, 3.574, 273.847, 392.325],
];

/// Pinned Part 1 `bank_slow_cost` `Δη_frontend` (`16` rows:
/// `(pick ∈ {0,1} × σ ∈ {1.0, 0.5} mV × C_h ∈ {10, 25, 50, 100} fF)`):
/// `[th_fj, tot_lo_fj, tot_hi_fj, de_mode_fe_lo, de_mode_fe_hi, de_base_lo, de_base_hi]`.
pub const PINNED_FRONTEND_ENERGY: [[f64; 7]; 16] = [
    [
        8.625, 66.125, 143.625, -0.000848, -0.001460, -0.000848, -0.001460,
    ],
    [
        21.548, 79.048, 156.548, -0.001508, -0.002120, -0.001508, -0.002120,
    ],
    [
        43.345, 100.845, 178.345, -0.002620, -0.003232, -0.002620, -0.003232,
    ],
    [
        87.713, 145.213, 222.713, -0.004883, -0.005496, -0.004883, -0.005496,
    ],
    [
        8.625, 186.125, 443.625, -0.002073, -0.004522, -0.006971, -0.016767,
    ],
    [
        21.548, 199.048, 456.548, -0.002732, -0.005181, -0.007630, -0.017426,
    ],
    [
        43.345, 220.845, 478.345, -0.003844, -0.006293, -0.008742, -0.018538,
    ],
    [
        87.713, 265.213, 522.713, -0.006108, -0.008557, -0.011006, -0.020802,
    ],
    [
        6.336, 63.836, 141.336, -0.000996, -0.001829, -0.000996, -0.001829,
    ],
    [
        15.732, 73.232, 150.732, -0.001648, -0.002481, -0.001648, -0.002481,
    ],
    [
        31.451, 88.951, 166.451, -0.002740, -0.003573, -0.002740, -0.003573,
    ],
    [
        63.052, 120.552, 198.052, -0.004934, -0.005768, -0.004934, -0.005768,
    ],
    [
        6.336, 183.836, 441.336, -0.002662, -0.005996, -0.009329, -0.022662,
    ],
    [
        15.732, 193.232, 450.732, -0.003315, -0.006648, -0.009981, -0.023315,
    ],
    [
        31.451, 208.951, 466.451, -0.004406, -0.007740, -0.011073, -0.024406,
    ],
    [
        63.052, 240.552, 498.052, -0.006601, -0.009934, -0.013268, -0.026601,
    ],
];

/// Pinned Part 1 `150`-run `Antipodal` envelope sweeps across all `10` decks:
/// `[deck][0=ideal, 1..=4=C_h(10,25,50,100 fF)][0=TT, 1=COR]`.
pub const PINNED_TH_CAP_SWEEPS: [[[RippleModelPin; 2]; 5]; 10] = [
    [
        [(150, 0, 0.1456, 0), (150, 0, 0.1456, 0)],
        [(0, 1024, 0.8243, 153600), (0, 1024, 0.8243, 153600)],
        [(0, 1024, 1.4420, 153600), (0, 1024, 1.4420, 153600)],
        [(0, 1024, 2.1744, 153600), (0, 1024, 2.1744, 153600)],
        [(0, 1024, 3.2561, 153600), (0, 1024, 3.2561, 153600)],
    ],
    [
        [(150, 0, 0.1279, 0), (86, 288, 0.2897, 0)],
        [(0, 1024, 1.3402, 153600), (0, 1024, 1.3402, 153600)],
        [(0, 1024, 2.0685, 153600), (0, 1024, 2.0685, 153600)],
        [(0, 1024, 2.8246, 153600), (0, 1024, 2.8246, 153600)],
        [(0, 1024, 3.8497, 153600), (0, 1024, 3.8497, 153600)],
    ],
    [
        [(150, 0, 0.1363, 0), (146, 183, 0.2294, 0)],
        [(0, 1024, 0.3816, 153550), (0, 1024, 0.4920, 153550)],
        [(0, 1024, 0.9003, 153600), (0, 1024, 1.1340, 153600)],
        [(0, 1024, 1.4790, 153600), (0, 1024, 1.8974, 153600)],
        [(0, 1024, 2.5896, 153600), (0, 1024, 3.2411, 153600)],
    ],
    [
        [(146, 205, 0.1910, 0), (146, 205, 0.1910, 0)],
        [(0, 1024, 0.3401, 126331), (0, 1024, 0.3401, 126331)],
        [(0, 1024, 0.7295, 153600), (0, 1024, 0.7295, 153600)],
        [(0, 1024, 1.1873, 153600), (0, 1024, 1.1873, 153600)],
        [(0, 1024, 1.7772, 153600), (0, 1024, 1.7772, 153600)],
    ],
    [
        [(150, 0, 0.1312, 0), (123, 144, 0.2374, 0)],
        [(0, 1024, 1.2304, 153600), (0, 1024, 1.1689, 153600)],
        [(0, 1024, 1.8021, 153600), (0, 1024, 1.7120, 153600)],
        [(0, 1024, 2.2920, 153600), (0, 1024, 2.1814, 153600)],
        [(0, 1024, 2.8968, 153600), (0, 1024, 2.7519, 153600)],
    ],
    [
        [(144, 131, 0.1851, 0), (0, 978, 0.9489, 0)],
        [(0, 1024, 1.7766, 153600), (0, 1024, 15.3970, 153600)],
        [(0, 1024, 0.8129, 153600), (0, 1024, 7.0449, 153600)],
        [(0, 1024, 0.4562, 153552), (0, 1024, 3.9534, 153552)],
        [(0, 1024, 0.7665, 153600), (0, 1024, 2.3325, 153600)],
    ],
    [
        [(150, 0, 0.1296, 0), (130, 413, 0.4545, 0)],
        [(1, 1024, 0.2261, 59), (0, 1024, 1.1246, 59)],
        [(0, 1024, 0.4682, 153600), (0, 1024, 0.7850, 153600)],
        [(0, 1024, 0.8574, 153600), (0, 1024, 1.1636, 153600)],
        [(0, 1024, 1.4730, 153600), (0, 1024, 1.9991, 153600)],
    ],
    [
        [(150, 0, 0.1199, 0), (145, 82, 0.1839, 0)],
        [(0, 1024, 0.3628, 43664), (0, 1024, 1.3477, 43664)],
        [(0, 1024, 0.2858, 107957), (0, 1024, 0.9599, 107957)],
        [(0, 1024, 0.5337, 153600), (0, 1024, 0.6760, 153600)],
        [(0, 1024, 0.9566, 153600), (0, 1024, 1.2117, 153600)],
    ],
    [
        [(150, 0, 0.1161, 0), (138, 366, 0.3809, 0)],
        [(0, 1024, 1.0352, 153600), (0, 1024, 4.4859, 153600)],
        [(0, 1024, 0.4979, 86131), (0, 1024, 2.1574, 86131)],
        [(0, 1024, 0.3312, 153401), (0, 1024, 1.2447, 153401)],
        [(0, 1024, 0.6671, 153600), (0, 1024, 0.8741, 153600)],
    ],
    [
        [(150, 0, 0.1271, 0), (138, 525, 0.4132, 0)],
        [(0, 1024, 1.7018, 153600), (0, 1024, 5.5308, 153600)],
        [(0, 1024, 0.7475, 153600), (0, 1024, 2.4295, 153600)],
        [(0, 1024, 0.4569, 7096), (0, 1024, 1.4849, 7096)],
        [(0, 1024, 0.3841, 153440), (0, 1024, 1.0663, 153440)],
    ],
];

/// Assert all `10` Part 1 BSIM-CMG T/H decks (`40` `(deck, C_h)` points + `4`
/// causal controls) match pins, analytical `kT/C`, KCL, and passive dissipation.
pub fn assert_part1_th_decks(decks: &[ThDeckResult; 10]) {
    for (di, d) in decks.iter().enumerate() {
        for (ci, (m, &cap_ff)) in d.caps.iter().zip(&TH_CAPS_FF).enumerate() {
            let (v, e) = (PINNED_TH_VOLTS[di][ci], PINNED_TH_ENERGY_KCL[di][ci]);
            let tag = format!("p1-th[{di}:{}][c={cap_ff:.0}]", d.spec.label);
            assert_eq!(m.cap_ff, cap_ff, "{tag}");
            assert!((m.track_flat_mv - v[0]).abs() < 2e-3, "{tag} trk_f");
            assert!((m.track_mid_mv - v[1]).abs() < 2e-3, "{tag} trk_m");
            assert!((m.qinj_max_mv - v[2]).abs() < 2e-3, "{tag} qi");
            assert!((m.droop_half_mv - v[3]).abs() < 2e-3, "{tag} drp_h");
            assert!((m.droop_dc_mv - v[4]).abs() < 2e-3, "{tag} drp_dc");
            assert!((m.even_to_odd_mv - v[5]).abs() < 2e-4, "{tag} ev2o");
            assert!((m.dc_bias_mv - v[6]).abs() < 2e-3, "{tag} dc");
            let (s1, s2, _) = ktc_noise_v(d.spec.cond.temp, cap_ff * 1e-15);
            assert!((m.sigma_ktc_mv - s1 * 1e3).abs() < 1e-9, "{tag} ktc1");
            assert!((m.sigma_ktc_diff_mv - s2 * 1e3).abs() < 1e-9, "{tag} ktc2");
            assert!((m.sigma_ktc_diff_mv - e[0]).abs() < 2e-3, "{tag} ktc_pin");
            assert!((m.e_gate_fj - e[1]).abs() < 2e-3, "{tag} eg");
            assert!((m.e_sample_fj - e[2]).abs() < 2e-3, "{tag} es");
            assert!(
                m.kcl_rel_err < 3e-4 && (m.kcl_rel_err - e[3]).abs() < 5e-6,
                "{tag} kcl"
            );
            assert!(
                m.min_branch_diss_fj > 0.0 && (m.min_branch_diss_fj - e[4]).abs() < 2e-3,
                "{tag} diss"
            );
        }
        if di == 5 {
            let cs = d.controls.expect("deck 5 causal controls");
            for (ci, (g, w)) in cs.iter().zip(&PINNED_TH_CONTROLS).enumerate() {
                let main = d.caps[ci];
                let tag = format!("p1-ctrl[c={:.0}]", g.cap_ff);
                assert!((g.dummy_qinj_hi_mv - w[0]).abs() < 2e-3, "{tag} dq_hi");
                assert!((g.dummy_qinj_max_mv - w[1]).abs() < 2e-3, "{tag} dq_mx");
                assert!((g.dummy_droop_half_mv - w[2]).abs() < 2e-3, "{tag} d_drp");
                assert!((g.slvt_droop_half_mv - w[3]).abs() < 2e-3, "{tag} s_drp");
                assert!((g.slvt_droop_dc_mv - w[4]).abs() < 2e-3, "{tag} s_dc");
                assert!(g.dummy_qinj_max_mv < 0.1 * main.qinj_max_mv, "{tag} dummy");
                assert!(
                    g.slvt_droop_half_mv > 10.0 * main.droop_half_mv,
                    "{tag} slvt"
                );
            }
        } else {
            assert!(d.controls.is_none());
        }
    }
}

/// Assert all `16` Part 1 [`FrontendEnergyRow`] rows match [`PINNED_FRONTEND_ENERGY`].
pub fn assert_part1_th_energy(rows: &[FrontendEnergyRow]) {
    assert_eq!(rows.len(), PINNED_FRONTEND_ENERGY.len());
    for (i, (g, w)) in rows.iter().zip(&PINNED_FRONTEND_ENERGY).enumerate() {
        let tag = format!("p1-en[{i}]");
        assert_eq!(g.pick, i / 8, "{tag} pick");
        assert!((g.sigma_mv - if (i / 4) % 2 == 0 { 1.0 } else { 0.5 }).abs() < 1e-9);
        assert_eq!(g.cap_ff, TH_CAPS_FF[i % 4], "{tag} cap");
        assert!((g.th_fj - w[0]).abs() < 2e-3, "{tag} th");
        assert!((g.total_fj.0 - w[1]).abs() < 2e-3, "{tag} tot0");
        assert!((g.total_fj.1 - w[2]).abs() < 2e-3, "{tag} tot1");
        assert!((g.delta_eta_mode_fe.0 - w[3]).abs() < 2e-6, "{tag} dfe0");
        assert!((g.delta_eta_mode_fe.1 - w[4]).abs() < 2e-6, "{tag} dfe1");
        assert!((g.delta_eta_vs_base.0 - w[5]).abs() < 2e-6, "{tag} db0");
        assert!((g.delta_eta_vs_base.1 - w[6]).abs() < 2e-6, "{tag} db1");
    }
}

fn assert_rm(got: RelockSummary, want: RippleModelPin, tag: &str) {
    assert_eq!(
        (got.total, got.hold_ok, got.longest_out, got.band_1st_fails),
        (150, want.0, want.1, want.3),
        "{tag}"
    );
    assert!((got.max_share - want.2).abs() < 2e-4, "{tag} ms");
}

/// Assert all `10 × 5` Part 1 [`ThCapSweepRow`] summaries match [`PINNED_TH_CAP_SWEEPS`].
pub fn assert_part1_th_sweeps(rows: &[ThCapSweepRow; 10]) {
    for (di, (g, w)) in rows.iter().zip(&PINNED_TH_CAP_SWEEPS).enumerate() {
        assert_eq!(g.deck_idx, di);
        assert_rm(g.ideal.0, w[0][0], &format!("p1-sw[{di}] id TT"));
        assert_rm(g.ideal.1, w[0][1], &format!("p1-sw[{di}] id COR"));
        for ci in 0..4 {
            assert_rm(
                g.by_cap[ci].0,
                w[ci + 1][0],
                &format!("p1-sw[{di}][{ci}] TT"),
            );
            assert_rm(
                g.by_cap[ci].1,
                w[ci + 1][1],
                &format!("p1-sw[{di}][{ci}] COR"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_th::CH_STAR_IDX;

    #[test]
    fn part1_pinned_th_causal_controls_pareto_cliff_and_ch_star_invariants() {
        for ci in 0..4 {
            let main = PINNED_TH_VOLTS[5][ci];
            let ctrl = PINNED_TH_CONTROLS[ci];
            assert!(ctrl[1] < 0.1 * main[2]);
            assert!(ctrl[3] > 10.0 * main[3]);
            let gm_10m = (PINNED_TH_VOLTS[1][ci][1] * PINNED_TH_VOLTS[2][ci][3]).sqrt();
            let gm_1m = (PINNED_TH_VOLTS[4][ci][1] * PINNED_TH_VOLTS[5][ci][3]).sqrt();
            let gm_85 = (PINNED_TH_VOLTS[6][ci][1] * PINNED_TH_VOLTS[7][ci][3]).sqrt();
            assert!(gm_10m > 6.5 && gm_1m > 18.0 && gm_85 > 5.0);
        }
        let worst_der_tt = |ci: usize| {
            (6..10)
                .map(|di| PINNED_TH_CAP_SWEEPS[di][ci + 1][0].2)
                .fold(0.0f64, f64::max)
        };
        let best = worst_der_tt(CH_STAR_IDX);
        for ci in 0..4 {
            if ci != CH_STAR_IDX {
                assert!(best < worst_der_tt(ci));
            }
        }
        for di in 0..10 {
            assert!(PINNED_TH_VOLTS[di][CH_STAR_IDX][5] <= 0.36);
            assert!(PINNED_TH_ENERGY_KCL[di][CH_STAR_IDX][0] < 0.35);
            for ek in &PINNED_TH_ENERGY_KCL[di] {
                assert!(ek[3] < 3e-4);
                assert!(ek[4] > 0.4);
            }
        }
    }
}
