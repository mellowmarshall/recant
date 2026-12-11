//! Pinned deterministic and live `ngspice 45.2` BSIM-CMG OSDI tables for
//! issue #1826 (Refs #586) Part 2 (exact `rel = false` cycle-span root-cause
//! diagnosis without modifying `tail().lock`, plus `6` live `6,144`-cycle
//! `Antipodal` + `SCHED_060_DERATED` + `LOOP_SIG05_PELGROM` validation runs):
//! - **`rel = false` root-cause decomposition (`SE` vs `AP`, `150` runs × `4`
//!   derated corners):**
//!   `tail().lock` records the first `M = 32`-cycle window inside `1.0×` full
//!   corner margins (`0.50%–0.70%` `k3` on derated corners vs `2.0%` at `TT`)
//!   and sets `rel = false` on any later `1.0×` exit. On `SingleEnded`
//!   (`520/600` hold, matching `PINNED_DERATED_STAGE_B[7]`), `421` holding
//!   runs have `rel = false` (`177` strictly pre-hold acquiring excursions +
//!   `244` immediate post-hold ringdowns; `363/421 = 86.2%` strictly `k3`-only).
//!   On `Antipodal` (`551/600` hold, matching `PINNED_DERATED_ANTIPODAL`),
//!   `451` holding runs have `rel = false` (`184` pre-only + `267` post-also;
//!   `399/451 = 88.5%` strictly `k3`-only).
//! - **Live `ngspice 45.2` `0.60 V 85 °C` ideal `Antipodal` (`4` runs):**
//!   `1M-FF85-060V-ap-d286p` closes `#1815`'s `925/1024` slip to `1024/1024`
//!   AND `rel = true` (`ms = 0.1008, k3_max = 0.0705% <= 0.105%`).
//!   `1M-FF85-060V-ap-trim` proves the `rel = false` mechanism live: `trim`
//!   starts inside `1.0×` (`first_lock = Some(0)`), exits `k3`-only for `224`
//!   pre-hold + `496` post-hold cycles ending at `last_out = Some(1228)`, then
//!   holds `4,915` spotless cycles (`1024/1024`, `ms = 0.1157, k3_max = 0.0810%`).
//!   `1M-SS85-060V-ap-trim` (`707/1024, l = 317, rel = false, pre = 286, post = 0,
//!   k3_max = 0.1009%`) and `1M-SS85-060V-ap-d286p` (`967/1024, l = 57,
//!   rel = true, k3_max = 0.0885%`) honestly remain marginal on `SS 85 °C`'s
//!   `0.075%` (`0.095 mV`) `k3` joint limit.
//! - **Live `ngspice 45.2` combined worst-case stress (`2` runs: `1×` even
//!   ripple + Part 1 measured BSIM-CMG `FrontEndPerturb(C_h* = 25 fF)`):**
//!   Both `1M-SS85-060V-comb-d286p` (`TT 0/1024 ms = 0.4651` vs Part 1 envelope
//!   model `0.4682`, `0.7%` match; `COR ms = 0.6312, k3_max = 0.1588%`) and
//!   `1M-FF125-070V-comb-d286p` (`TT 0/1024 ms = 0.6567, COR ms = 2.1343,
//!   k3_max = 1.7074%`) maintain `< 0.24%` even-ripple tracking (`trk <=
//!   2.3955e-3`) while directly confirming Part 1's unbootstrapped `SRAM` T/H
//!   tracking/droop cliff in live SPICE.

use crate::bank_corner_combined::{LiveCombinedResult, RelockDiagSummary, RelockSpan};
use crate::bank_slow::StrobeMode;

/// Pinned deterministic `150`-run `rel = false` span diagnosis across
/// `[SE 0..4, AP 4..8]` (`4` derated corners each):
/// `[hold_ok, rel_true, hold_ok_rel_false, pre_only, post_also, k3_only, max_pre, max_post, max_cont]`.
pub const PINNED_DERATED_RELOCK_DIAG: [[usize; 9]; 8] = [
    [116, 8, 111, 46, 65, 94, 456, 1064, 1166],
    [141, 36, 107, 38, 69, 90, 406, 1052, 1058],
    [126, 21, 108, 48, 60, 100, 372, 1311, 1200],
    [137, 50, 95, 45, 50, 79, 452, 819, 819],
    [130, 12, 118, 51, 67, 106, 390, 923, 923],
    [145, 40, 106, 46, 60, 94, 474, 1026, 1026],
    [138, 18, 124, 48, 76, 112, 414, 997, 1010],
    [138, 37, 103, 39, 64, 87, 501, 1026, 1026],
];

/// Compact Part 2 live `ngspice 45.2` combined-stress pin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveCombinedPin {
    /// First held cycle.
    pub held: Option<usize>,
    /// Max steady-tail even-ripple tracking error.
    pub tail_trk: f64,
    /// Frozen `TT` `(within, longest, max_share, b1)`.
    pub tt: (usize, usize, f64, usize),
    /// Corner `(within, longest, rel, max_share, b1)`.
    pub cor: (usize, usize, bool, f64, usize),
    /// Exact corner `rel = false` span decomposition.
    pub span: RelockSpan,
    /// Tail `k3` amplitude `(rms_pct, max_pct)`.
    pub k3_pct: (f64, f64),
    /// Per-harmonic tail exit counts `[k1, k3, k5, k7, k9]`.
    pub tail_by_harm: [usize; 5],
}

/// Pinned Part 2 `6` live `ngspice 45.2` `6,144`-cycle `Antipodal` runs.
pub const PINNED_LIVE_COMBINED: [LiveCombinedPin; 6] = [
    LiveCombinedPin {
        held: Some(639),
        tail_trk: 0.0,
        tt: (1024, 0, 0.0599, 0),
        cor: (707, 317, false, 0.2018, 0),
        span: RelockSpan {
            first_lock: Some(0),
            total_out: 286,
            pre_held_out: 286,
            post_held_out: 0,
            max_cont_out: 154,
            last_out_cycle: Some(461),
            out_by_harm: [0, 286, 0, 0, 0],
        },
        k3_pct: (0.0622, 0.1009),
        tail_by_harm: [0, 317, 0, 0, 0],
    },
    LiveCombinedPin {
        held: Some(2751),
        tail_trk: 0.0,
        tt: (1024, 0, 0.0657, 0),
        cor: (967, 57, true, 0.1770, 0),
        span: RelockSpan {
            first_lock: Some(1957),
            total_out: 0,
            pre_held_out: 0,
            post_held_out: 0,
            max_cont_out: 0,
            last_out_cycle: None,
            out_by_harm: [0, 0, 0, 0, 0],
        },
        k3_pct: (0.0344, 0.0885),
        tail_by_harm: [0, 57, 0, 0, 0],
    },
    LiveCombinedPin {
        held: Some(703),
        tail_trk: 0.0,
        tt: (1024, 0, 0.0513, 0),
        cor: (1024, 0, false, 0.1157, 0),
        span: RelockSpan {
            first_lock: Some(0),
            total_out: 720,
            pre_held_out: 224,
            post_held_out: 496,
            max_cont_out: 496,
            last_out_cycle: Some(1228),
            out_by_harm: [0, 720, 0, 0, 0],
        },
        k3_pct: (0.0404, 0.0810),
        tail_by_harm: [0, 0, 0, 0, 0],
    },
    LiveCombinedPin {
        held: Some(2719),
        tail_trk: 0.0,
        tt: (1024, 0, 0.0660, 0),
        cor: (1024, 0, true, 0.1008, 0),
        span: RelockSpan {
            first_lock: Some(1905),
            total_out: 0,
            pre_held_out: 0,
            post_held_out: 0,
            max_cont_out: 0,
            last_out_cycle: None,
            out_by_harm: [0, 0, 0, 0, 0],
        },
        k3_pct: (0.0442, 0.0705),
        tail_by_harm: [0, 0, 0, 0, 0],
    },
    LiveCombinedPin {
        held: Some(2751),
        tail_trk: 2.3955e-3,
        tt: (0, 1024, 0.4651, 1024),
        cor: (0, 1024, false, 0.6312, 1024),
        span: RelockSpan {
            first_lock: None,
            total_out: 0,
            pre_held_out: 0,
            post_held_out: 0,
            max_cont_out: 0,
            last_out_cycle: None,
            out_by_harm: [0, 0, 0, 0, 0],
        },
        k3_pct: (0.1104, 0.1588),
        tail_by_harm: [0, 1024, 1024, 161, 1024],
    },
    LiveCombinedPin {
        held: Some(2751),
        tail_trk: 2.2014e-3,
        tt: (0, 1024, 0.6567, 1024),
        cor: (0, 1024, false, 2.1343, 1024),
        span: RelockSpan {
            first_lock: None,
            total_out: 0,
            pre_held_out: 0,
            post_held_out: 0,
            max_cont_out: 0,
            last_out_cycle: None,
            out_by_harm: [0, 0, 0, 0, 0],
        },
        k3_pct: (1.6580, 1.7074),
        tail_by_harm: [0, 1024, 1024, 1024, 0],
    },
];

/// Assert deterministic `rel = false` span diagnosis matches [`PINNED_DERATED_RELOCK_DIAG`].
pub fn assert_part2_relock_diag(rows: &[RelockDiagSummary; 8]) {
    for (i, (g, w)) in rows.iter().zip(&PINNED_DERATED_RELOCK_DIAG).enumerate() {
        let mode = if i < 4 {
            StrobeMode::SingleEnded
        } else {
            StrobeMode::Antipodal
        };
        assert_eq!((g.corner_idx, g.mode), (i % 4, mode), "p2-diag[{i}] meta");
        assert_eq!(
            [
                g.hold_ok,
                g.rel_true,
                g.hold_ok_rel_false,
                g.pre_only_runs,
                g.post_also_runs,
                g.k3_only_runs,
                g.max_pre_out,
                g.max_post_out,
                g.max_cont_out,
            ],
            *w,
            "p2-diag[{i}]"
        );
    }
}

/// Assert all `6` live Part 2 `ngspice 45.2` runs match [`PINNED_LIVE_COMBINED`].
pub fn assert_part2_live_combined(res: &[LiveCombinedResult; 6]) {
    for (i, (g, w)) in res.iter().zip(&PINNED_LIVE_COMBINED).enumerate() {
        let tag = format!("p2-live[{i}:{}]", g.spec.label);
        assert_eq!(g.held, w.held, "{tag} held");
        assert!(
            (g.tail_track_err_max - w.tail_trk).abs() < 2e-5,
            "{tag} trk"
        );
        assert_eq!(
            (g.tt.0, g.tt.1, g.tt.4),
            (w.tt.0, w.tt.1, w.tt.3),
            "{tag} TT"
        );
        assert!((g.tt.3 - w.tt.2).abs() < 2e-4, "{tag} TT ms");
        assert_eq!(
            (g.cor.0, g.cor.1, g.cor.2, g.cor.4),
            (w.cor.0, w.cor.1, w.cor.2, w.cor.4),
            "{tag} COR"
        );
        assert!((g.cor.3 - w.cor.3).abs() < 2e-4, "{tag} COR ms");
        assert_eq!(g.cor_span, w.span, "{tag} span");
        assert!((g.k3_amp_rms_pct - w.k3_pct.0).abs() < 2e-4, "{tag} k3_rms");
        assert!((g.k3_amp_max_pct - w.k3_pct.1).abs() < 2e-4, "{tag} k3_max");
        assert_eq!(g.tail_by_harm, w.tail_by_harm, "{tag} by_h");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank_corner_derated_pins::{PINNED_DERATED_ANTIPODAL, PINNED_DERATED_STAGE_B};
    use crate::bank_corner_th_pins::PINNED_TH_CAP_SWEEPS;

    #[test]
    fn part2_relock_span_and_live_combined_invariants() {
        for k in 0..4 {
            assert_eq!(
                PINNED_DERATED_RELOCK_DIAG[k][0],
                PINNED_DERATED_STAGE_B[7][k].0
            );
            assert_eq!(
                PINNED_DERATED_RELOCK_DIAG[4 + k][0],
                PINNED_DERATED_ANTIPODAL[k].0
            );
        }
        let (mut se_hr, mut se_k3, mut ap_hr, mut ap_k3) = (0, 0, 0, 0);
        for (i, r) in PINNED_DERATED_RELOCK_DIAG.iter().enumerate() {
            assert_eq!(r[3] + r[4], r[2]);
            if i < 4 {
                se_hr += r[2];
                se_k3 += r[5];
            } else {
                ap_hr += r[2];
                ap_k3 += r[5];
            }
        }
        assert_eq!((se_hr, se_k3, ap_hr, ap_k3), (421, 363, 451, 399));
        for p in &PINNED_LIVE_COMBINED {
            assert_eq!(p.span.pre_held_out + p.span.post_held_out, p.span.total_out);
            assert_eq!(
                p.cor.2,
                p.span.first_lock.is_some() && p.span.total_out == 0
            );
        }
        assert_eq!(PINNED_LIVE_COMBINED[3].cor.0, 1024);
        assert!(PINNED_LIVE_COMBINED[3].cor.2);
        assert_eq!(PINNED_LIVE_COMBINED[2].cor.0, 1024);
        assert!(!PINNED_LIVE_COMBINED[2].cor.2);
        assert!(PINNED_LIVE_COMBINED[2].span.last_out_cycle == Some(1228));
        assert!(PINNED_LIVE_COMBINED[4].tail_trk < 0.01 && PINNED_LIVE_COMBINED[5].tail_trk < 0.01);
        assert!((PINNED_LIVE_COMBINED[4].tt.2 - PINNED_TH_CAP_SWEEPS[6][2][0].2).abs() < 4e-3);
    }
}
