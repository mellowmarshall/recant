//! Issue #1601 (Refs #586) Part 3 deterministic sign-off models:
//! 1. True Part 2A `k3` (`0.7%/0.9%` at `10 MHz`, `0.2%/0.3%` at `1 MHz`)
//!    re-judgment of `10 MHz SS/FF 125 °C` (`FixedBankCtrlTt`, `SCHED_070_HOT`,
//!    `σ ∈ {1.0, 0.5} mV`, exact & `C_nom` LUT), closing `#1580` M2.
//! 2. `1 MHz 0.60 V 125 °C` chopped-comparator `offset = 0` deadband ablation:
//!    `offset ∈ {1.0, 0.5, 0.25, 0.1, 0.0} mV` × `σ_comp ∈ {0.5, 0.25, 0.1, 0.0} mV`
//!    (`ff = 0.0` & `±0.25`, judged on true `k3 = 0.3%`) paired with `bank_slow_cost` `Δη`.
//! 3. `SS/FF` `1 MHz` derated `FixedBankCtrlTt` slow-loop model comparison and
//!    `FF 85 °C d286p` trajectory diagnosis.

use crate::asap7::Flavor;
use crate::bank_anchor::PRIMARY_JOINT_SHARE;
use crate::bank_corner_beol_lut::LutSpec;
use crate::bank_corner_evens::CornerCStageRow;
use crate::bank_corner_hot::{
    HotSweepMetrics, LOOP_SIG05, LoopEnergyTrade, SCHED_060_HOT, SCHED_070_HOT, design_at,
    loop_energy_trade,
};
use crate::bank_corner_hot_pins::{PINNED_DERATED_1MHZ, PINNED_K3_SLOPES};
use crate::bank_corner_margins_pins::PINNED_CORNER_SETS;
use crate::bank_corner_relock::{CornerTau, LOOP, MODEL_SETS, corner_device, design_for_tau};
use crate::bank_corner_signoff_model::sweep_hot_fast;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::Slow;

/// The `2` new `SS` `1 MHz` derated operating points closing full `SS/FF` parity:
/// `(label, corner, temp_c, vdd_v)`.
pub const DERATED_SS_SPECS: [(&str, &str, f64, f64); 2] = [
    ("1M-SS-0.60V-85C", "SS", 85.0, 0.60),
    ("1M-SS-0.70V-125C", "SS", 125.0, 0.70),
];

/// Comparator offset grid for Part 3.2 deadband ablation, V.
pub const OFFSET_GRID_V: [f64; 5] = [1.0e-3, 0.5e-3, 0.25e-3, 0.1e-3, 0.0];

/// Comparator noise grid for Part 3.2 deadband ablation, V.
pub const SIGMA_ABL_V: [f64; 4] = [0.5e-3, 0.25e-3, 0.1e-3, 0.0];

/// Corner margin [`Set`] table updated with `#1580` Part 2A's true sub-percent
/// `k3` amplitude margins (`0.7%/0.9%` at `10 MHz SS/FF 125 °C`, `0.2%/0.3%` at
/// `1 MHz SS/FF 125 °C`). Cold corners remain unchanged.
pub fn true_k3_corner_sets() -> [[Set; 4]; 2] {
    let mut sets = PINNED_CORNER_SETS;
    for row in &PINNED_K3_SLOPES {
        let (pick, ci, true_k3_pct) = (row.0, row.1, row.9);
        sets[pick][ci][0].2 = ms::round1(true_k3_pct) / 100.0;
    }
    sets
}

/// One cell of the Part 3.1 `10 MHz 125 °C` true-`k3` re-judgment matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hot10mRejudgeCell {
    /// Extreme corner index (`1`: `SS 125 °C`, `3`: `FF 125 °C`).
    pub corner_idx: usize,
    /// `0`: `σ = 1.0 mV`, `1`: `σ = 0.5 mV`.
    pub sigma_idx: usize,
    /// `0`: exact `tau_c` (`#1550` plant), `1`: `C_nom`-3b LUT (real `C_nom` plant).
    pub trim_idx: usize,
    /// Metrics judged on `#1550`'s `lin2` corner set (`0.6% / 0.8%`).
    pub lin2: HotSweepMetrics,
    /// Metrics judged on Part 2A's true sub-percent `k3` set (`0.7% / 0.9%`).
    pub true_k3: HotSweepMetrics,
}

/// Re-evaluate `10 MHz SS/FF 125 °C` (`FixedBankCtrlTt`, `SCHED_070_HOT`,
/// `σ ∈ {1.0, 0.5} mV`, exact & `C_nom`-3b LUT) on both `lin2` and true `k3` sets.
pub fn sweep_10m_hot_rejudge(
    taus: &[[CornerTau; 5]; 2],
    cstage: &[[CornerCStageRow; 5]; 2],
    workers: usize,
) -> Vec<Hot10mRejudgeCell> {
    let true_sets = true_k3_corner_sets();
    let d_tt_1550 = design_for_tau(0, taus[0][0].tau_s);
    let d_tt_real = design_for_tau(0, cstage[0][0].tau_real_ps * 1e-12);
    let mut out = Vec::with_capacity(8);
    for ci in [1usize, 3] {
        let lin_dev = corner_device(0, PINNED_CORNER_SETS[0][ci]);
        let tru_dev = corner_device(0, true_sets[0][ci]);
        let tau_1550 = taus[0][ci + 1].tau_s;
        let tau_real = cstage[0][ci + 1].tau_real_ps * 1e-12;
        let (_, tau_lut) = LutSpec::Cnom3b.quantize_corner(0, ci, taus, cstage);
        for (si, sl) in [LOOP, LOOP_SIG05].into_iter().enumerate() {
            for (ti, (d_tt, tau_est, tau_plt)) in [
                (&d_tt_1550, tau_1550, tau_1550),
                (&d_tt_real, tau_lut, tau_real),
            ]
            .into_iter()
            .enumerate()
            {
                let lin2 = sweep_hot_fast(
                    (d_tt, tau_est),
                    (d_tt, tau_plt),
                    (&sl, &SCHED_070_HOT, 0.25),
                    (&ms::SRAM_070, &lin_dev),
                    &MODEL_SETS,
                    workers,
                );
                let true_k3 = sweep_hot_fast(
                    (d_tt, tau_est),
                    (d_tt, tau_plt),
                    (&sl, &SCHED_070_HOT, 0.25),
                    (&ms::SRAM_070, &tru_dev),
                    &MODEL_SETS,
                    workers,
                );
                out.push(Hot10mRejudgeCell {
                    corner_idx: ci,
                    sigma_idx: si,
                    trim_idx: ti,
                    lin2,
                    true_k3,
                });
            }
        }
    }
    out
}

/// One cell of the Part 3.2 `1 MHz FF 125 °C` offset × sigma deadband ablation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeadbandAblationCell {
    /// Comparator offset, V.
    pub offset_v: f64,
    /// Comparator input noise σ, V.
    pub sigma_v: f64,
    /// Feed-forward error (`0.0` or `0.25`).
    pub ff_err: f64,
    /// Metrics judged on Part 2A true `k3 = 0.3%` (`1 MHz FF 125 °C`).
    pub metrics: HotSweepMetrics,
    /// Paired `bank_slow_cost` energy / `Δη` trade at `sigma_v`.
    pub energy: LoopEnergyTrade,
}

/// Sweep `OFFSET_GRID_V` × `SIGMA_ABL_V` at `ff = 0.0` and `ff = 0.25` on
/// `1 MHz FF 125 °C` (`0.60 V`, `GUARDED_060`, judged on true `k3 = 0.3%`).
pub fn sweep_1m_deadband_ablation(
    taus: &[[CornerTau; 5]; 2],
    workers: usize,
) -> (
    [[DeadbandAblationCell; 4]; 5],
    [[DeadbandAblationCell; 4]; 5],
) {
    let true_sets = true_k3_corner_sets();
    let tau_ff = taus[1][4].tau_s;
    let d_ff = design_for_tau(1, tau_ff);
    let cdev = corner_device(1, true_sets[1][3]);
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let trades: [LoopEnergyTrade; 4] = SIGMA_ABL_V.map(|sig| loop_energy_trade(&d_ff, sig, LOOP.m));
    let run_grid = |ff_err: f64| {
        std::array::from_fn(|oi| {
            let offset_v = OFFSET_GRID_V[oi];
            std::array::from_fn(|si| {
                let sigma_v = SIGMA_ABL_V[si];
                let sl = Slow {
                    offset: offset_v,
                    noise: sigma_v,
                    ..LOOP
                };
                let metrics = sweep_hot_fast(
                    (&d_ff, tau_ff),
                    (&d_ff, tau_ff),
                    (&sl, &sc1, ff_err),
                    (&ms::SRAM_060, &cdev),
                    &MODEL_SETS,
                    workers,
                );
                DeadbandAblationCell {
                    offset_v,
                    sigma_v,
                    ff_err,
                    metrics,
                    energy: trades[si],
                }
            })
        })
    };
    (run_grid(0.0), run_grid(0.25))
}

/// Evaluate `FixedBankCtrlTt` `150`-run model hold on `#1580`'s `FF` derated
/// operating points (`FF 0.60 V 85 °C` and `FF 0.70 V 125 °C`) under
/// `(LOOP, GUARDED_060)` and `(LOOP_SIG05, SCHED_060_HOT)`.
pub fn sweep_ff_derated_fixed_tt(
    taus: &[[CornerTau; 5]; 2],
    workers: usize,
) -> [(HotSweepMetrics, HotSweepMetrics); 2] {
    let tau_tt = taus[1][0].tau_s;
    let sc_base = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let eval = |idx: usize, vdd: f64, lbl: &'static str| {
        let tau_c = PINNED_DERATED_1MHZ[idx].0 * 1e-12;
        let set = PINNED_DERATED_1MHZ[idx].2;
        let d_tt = design_at(lbl, 1e6, vdd, tau_tt);
        let cdev = Device {
            flavor: Flavor::Sram,
            vdd,
            set,
            joint: PRIMARY_JOINT_SHARE,
            worst: 0.0,
            even: crate::bank_anchor::FROZEN_EVEN_BUDGET[1],
        };
        let base = sweep_hot_fast(
            (&d_tt, tau_c),
            (&d_tt, tau_c),
            (&LOOP, &sc_base, 0.25),
            (&ms::SRAM_060, &cdev),
            &MODEL_SETS,
            workers,
        );
        let ret = sweep_hot_fast(
            (&d_tt, tau_c),
            (&d_tt, tau_c),
            (&LOOP_SIG05, &SCHED_060_HOT, 0.25),
            (&ms::SRAM_060, &cdev),
            &MODEL_SETS,
            workers,
        );
        (base, ret)
    };
    [
        eval(0, 0.60, "1M-FF85-fixTT"),
        eval(2, 0.70, "1M-FF125-070V-fixTT"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn true_k3_sets_and_fixed_tt_resonator_vdd_invariance() {
        let s = true_k3_corner_sets();
        assert!((s[0][1][0].2 - 0.007).abs() < 1e-12);
        assert!((s[0][3][0].2 - 0.009).abs() < 1e-12);
        assert!((s[1][1][0].2 - 0.002).abs() < 1e-12);
        assert!((s[1][3][0].2 - 0.003).abs() < 1e-12);
        // Cold corners remain untouched.
        assert_eq!(s[0][0], PINNED_CORNER_SETS[0][0]);
        assert_eq!(s[1][2], PINNED_CORNER_SETS[1][2]);
        // Physical LiNbO3 resonator geometry (C0, Cm, Lm, Rm) is invariant to Vdd at fixed f & tau_tt.
        let d60 = design_at("1M-060", 1e6, 0.60, 192.8237e-12);
        let d70 = design_at("1M-070", 1e6, 0.70, 192.8237e-12);
        assert_eq!(d60.res.len(), d70.res.len());
        for (a, b) in d60.res.iter().zip(&d70.res) {
            assert!((a.c0 - b.c0).abs() < 1e-24);
            assert!((a.lm - b.lm).abs() < 1e-18);
            assert!((a.rm - b.rm).abs() < 1e-12);
        }
    }
}
