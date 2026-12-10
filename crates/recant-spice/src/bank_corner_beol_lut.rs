//! Issue #1601 (Refs #586) Part 2: Real-`C_stage(cond)` + `±15%` BEOL `τ` LUT
//! deterministic model analysis:
//! 1. Corner-wide `±Δτ/τ` pass windows (`FixedBankCtrlTt`, `RATIO_GRID`) across
//!    all `4` extreme corners (`SS/FF × {-40, 125 °C}`) and both picks.
//! 2. `#1550`-3b vs `C_nom`-3b vs `C_nom`-4b uniform log-spaced LUT evaluation
//!    across `4` corners × `3` BEOL states (`-15%, nom, +15%`) × `2` picks
//!    (`72 × 150` runs).
//! 3. Expanded `10`-set (`300`-run) seed-variance control at `1 MHz FF 125 °C`
//!    closing `#1580` NIT 2.

use crate::bank_corner_evens::CornerCStageRow;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RelockSummary, corner_device, design_for_tau,
};
use crate::bank_corner_signoff_model::sweep_model_sets_even;
use crate::bank_corner_trim::{LogTauLut, SCHED_070_ON25};
use crate::bank_corner_trim_pins::RATIO_GRID;
use crate::bank_margins::{self as ms, Set};
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};

/// Expanded `10`-set (`300`-run) disjoint model seed sets (`#524`'s `5` sets + `5` new).
pub const MODEL_SETS_10: [&str; 10] = [
    MODEL_SETS[0],
    MODEL_SETS[1],
    MODEL_SETS[2],
    MODEL_SETS[3],
    MODEL_SETS[4],
    "holdout1601a",
    "holdout1601b",
    "holdout1601c",
    "holdout1601d",
    "holdout1601e",
];

/// BEOL metal capacitance spread state (`±15%` wire capacitance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeolState {
    /// `-15%` BEOL wire capacitance.
    Lo,
    /// Nominal BEOL wire capacitance.
    Nom,
    /// `+15%` BEOL wire capacitance.
    Hi,
}

impl BeolState {
    /// All three BEOL states in order `[Lo, Nom, Hi]`.
    pub const ALL: [BeolState; 3] = [BeolState::Lo, BeolState::Nom, BeolState::Hi];

    /// Short display tag.
    pub const fn tag(self) -> &'static str {
        match self {
            BeolState::Lo => "beol-15%",
            BeolState::Nom => "beol-nom",
            BeolState::Hi => "beol+15%",
        }
    }

    /// Stage capacitance (F) from a [`CornerCStageRow`].
    pub fn c_stage_f(self, row: &CornerCStageRow) -> f64 {
        1e-15
            * match self {
                BeolState::Lo => row.c_stage_beol_lo_ff,
                BeolState::Nom => row.c_stage_nom_ff,
                BeolState::Hi => row.c_stage_beol_hi_ff,
            }
    }
}

/// On-chip `τ` LUT design candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LutSpec {
    /// `#1550` 3-bit LUT centered on fixed `1.036296 fF` (`LVT TT` data).
    Legacy1550_3b,
    /// Real-`C_stage(cond)` nominal-centered 3-bit LUT (`8` entries).
    Cnom3b,
    /// Real-`C_stage(cond)` nominal-centered 4-bit LUT (`16` entries).
    Cnom4b,
}

impl LutSpec {
    /// All three LUT candidates in comparison order.
    pub const ALL: [LutSpec; 3] = [LutSpec::Legacy1550_3b, LutSpec::Cnom3b, LutSpec::Cnom4b];

    /// Short display tag.
    pub const fn tag(self) -> &'static str {
        match self {
            LutSpec::Legacy1550_3b => "1550-3b",
            LutSpec::Cnom3b => "cnom-3b",
            LutSpec::Cnom4b => "cnom-4b",
        }
    }

    /// Build [`LogTauLut`] for `pick` from live `taus` and `cstage`.
    pub fn lut(
        self,
        pick: usize,
        taus: &[[CornerTau; 5]; 2],
        cstage: &[[CornerCStageRow; 5]; 2],
    ) -> LogTauLut {
        match self {
            LutSpec::Legacy1550_3b => LogTauLut::new(3, taus[pick][4].tau_s, taus[pick][1].tau_s),
            LutSpec::Cnom3b => LogTauLut::new(
                3,
                cstage[pick][4].tau_real_ps * 1e-12,
                cstage[pick][1].tau_real_ps * 1e-12,
            ),
            LutSpec::Cnom4b => LogTauLut::new(
                4,
                cstage[pick][4].tau_real_ps * 1e-12,
                cstage[pick][1].tau_real_ps * 1e-12,
            ),
        }
    }

    /// Quantize extreme corner `ci ∈ 0..4` on its FEOL nominal sensor reading:
    /// returns `(code, tau_est_s)`.
    pub fn quantize_corner(
        self,
        pick: usize,
        ci: usize,
        taus: &[[CornerTau; 5]; 2],
        cstage: &[[CornerCStageRow; 5]; 2],
    ) -> (usize, f64) {
        let lut = self.lut(pick, taus, cstage);
        let tau_sensor = match self {
            LutSpec::Legacy1550_3b => taus[pick][ci + 1].tau_s,
            LutSpec::Cnom3b | LutSpec::Cnom4b => cstage[pick][ci + 1].tau_real_ps * 1e-12,
        };
        let (code, est, _) = lut.quantize(tau_sensor);
        (code, est)
    }
}

/// Sweep `RATIO_GRID` (`[0.45×, 1.60×]`) across ALL `4` extreme corners
/// (`FixedBankCtrlTt`, `SCHED_070_ON25` / `GUARDED_060`) returning
/// `[pick][extreme_corner][RATIO_GRID]` frozen-`TT` margin summaries.
/// On `FF 125 °C`, `b1 = 0` holds across the full swept grid so its upper
/// `+Δτ/τ` ceiling is `> +60%` (unresolved above `RATIO_GRID`).
pub fn sweep_corner_wide_ratios(
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    workers: usize,
) -> [[[RelockSummary; 15]; 4]; 2] {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let scheds = [SCHED_070_ON25, Schedule::Guarded(GUARDED_060, WEIGHTS_060)];
    std::array::from_fn(|pick| {
        let d_tt = design_for_tau(pick, taus[pick][0].tau_s);
        std::array::from_fn(|ci| {
            let tau_c = taus[pick][ci + 1].tau_s;
            let cdev = corner_device(pick, corner_sets[pick][ci]);
            std::array::from_fn(|ri| {
                let r = RATIO_GRID[ri];
                sweep_model_sets_even(
                    (&d_tt, tau_c * r),
                    (&d_tt, tau_c),
                    (&LOOP, &scheds[pick]),
                    (&tt_devs[pick], &cdev),
                    None,
                    &MODEL_SETS,
                    workers,
                )
                .0
            })
        })
    })
}

/// One BEOL LUT sweep cell: `(rel_err_pct, tt_summary)`.
pub type BeolLutCell = (f64, RelockSummary);
/// Four extreme corners × three BEOL states for one `(pick, lut)`.
pub type BeolCornerGrid = [[BeolLutCell; 3]; 4];

/// Evaluate `#1550`-3b vs `C_nom`-3b vs `C_nom`-4b across `2` picks × `3` LUTs
/// × `4` corners × `3` BEOL states (`72 × 150` runs), returning
/// `(rel_err_pct, tt_summary)` per cell.
pub fn sweep_beol_luts(
    taus: &[[CornerTau; 5]; 2],
    cstage: &[[CornerCStageRow; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    workers: usize,
) -> [[BeolCornerGrid; 3]; 2] {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let scheds = [SCHED_070_ON25, Schedule::Guarded(GUARDED_060, WEIGHTS_060)];
    std::array::from_fn(|pick| {
        let d_tt = design_for_tau(pick, cstage[pick][0].tau_real_ps * 1e-12);
        std::array::from_fn(|li| {
            let lut_spec = LutSpec::ALL[li];
            std::array::from_fn(|ci| {
                let (_, tau_est) = lut_spec.quantize_corner(pick, ci, taus, cstage);
                let cdev = corner_device(pick, corner_sets[pick][ci]);
                std::array::from_fn(|bi| {
                    let beol = BeolState::ALL[bi];
                    let tau_plant =
                        taus[pick][ci + 1].r_on_max_ohm * beol.c_stage_f(&cstage[pick][ci + 1]);
                    let rel_pct = 100.0 * (tau_est / tau_plant - 1.0);
                    let tt_s = sweep_model_sets_even(
                        (&d_tt, tau_est),
                        (&d_tt, tau_plant),
                        (&LOOP, &scheds[pick]),
                        (&tt_devs[pick], &cdev),
                        None,
                        &MODEL_SETS,
                        workers,
                    )
                    .0;
                    (rel_pct, tt_s)
                })
            })
        })
    })
}

/// Expanded `10`-set (`300`-run) seed-variance control at `1 MHz FF 125 °C` across
/// `[Exact, Legacy1550_3b, Cnom3b, Cnom4b]` × `[Lo, Nom, Hi]`.
pub fn sweep_ff125_300run_control(
    taus: &[[CornerTau; 5]; 2],
    cstage: &[[CornerCStageRow; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    workers: usize,
) -> [[(f64, RelockSummary); 3]; 4] {
    let d_tt = design_for_tau(1, cstage[1][0].tau_real_ps * 1e-12);
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let cdev = corner_device(1, corner_sets[1][3]);
    std::array::from_fn(|mi| {
        std::array::from_fn(|bi| {
            let beol = BeolState::ALL[bi];
            let tau_plant = taus[1][4].r_on_max_ohm * beol.c_stage_f(&cstage[1][4]);
            let tau_est = match mi {
                0 => tau_plant,
                1 => LutSpec::Legacy1550_3b.quantize_corner(1, 3, taus, cstage).1,
                2 => LutSpec::Cnom3b.quantize_corner(1, 3, taus, cstage).1,
                _ => LutSpec::Cnom4b.quantize_corner(1, 3, taus, cstage).1,
            };
            let rel_pct = 100.0 * (tau_est / tau_plant - 1.0);
            let tt_s = sweep_model_sets_even(
                (&d_tt, tau_est),
                (&d_tt, tau_plant),
                (&LOOP, &sc1),
                (&ms::SRAM_060, &cdev),
                None,
                &MODEL_SETS_10,
                workers,
            )
            .0;
            (rel_pct, tt_s)
        })
    })
}

/// `#1580` NIT 2 direct `300`-run (`MODEL_SETS_10`) control at `1 MHz FF 125 °C`
/// on `#1580`'s fixed-`C_1550` plant (`43.1437 ps`) for `[Exact, 3-bit, 4-bit]`.
pub fn sweep_nit2_1580_300run_control(
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    workers: usize,
) -> [RelockSummary; 3] {
    let d_tt = design_for_tau(1, taus[1][0].tau_s);
    let (tau_min, tau_max) = (taus[1][4].tau_s, taus[1][1].tau_s);
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let cdev = corner_device(1, corner_sets[1][3]);
    let ests = [
        tau_min,
        LogTauLut::new(3, tau_min, tau_max).quantize(tau_min).1,
        LogTauLut::new(4, tau_min, tau_max).quantize(tau_min).1,
    ];
    ests.map(|tau_est| {
        sweep_model_sets_even(
            (&d_tt, tau_est),
            (&d_tt, tau_min),
            (&LOOP, &sc1),
            (&ms::SRAM_060, &cdev),
            None,
            &MODEL_SETS_10,
            workers,
        )
        .0
    })
}

/// Compact `(hold_ok, longest_out, max_share, b1)` ratio sweep pin.
pub type RatioPin = (usize, usize, f64, usize);

/// Pinned Part 2.1 corner-wide `RATIO_GRID` sweeps (`FixedBankCtrlTt`, TT margins),
/// `[pick][extreme_corner][RATIO_GRID]`.
pub const PINNED_CORNER_RATIOS: [[[RatioPin; 15]; 4]; 2] = [
    [
        [
            (0, 747, 1.6314, 1971),
            (16, 948, 0.4480, 502),
            (120, 403, 0.2932, 103),
            (148, 31, 0.1655, 0),
            (150, 0, 0.1307, 0),
            (150, 0, 0.1498, 0),
            (150, 0, 0.1299, 0),
            (150, 0, 0.1315, 0),
            (149, 14, 0.1563, 0),
            (150, 0, 0.1120, 0),
            (149, 11, 0.1558, 0),
            (148, 32, 0.1824, 0),
            (144, 375, 0.2649, 0),
            (133, 475, 0.3485, 0),
            (0, 845, 0.5227, 936),
        ],
        [
            (149, 40, 0.155, 0),
            (150, 0, 0.148, 0),
            (145, 88, 0.157, 0),
            (147, 43, 0.166, 0),
            (150, 0, 0.149, 0),
            (149, 135, 0.177, 0),
            (150, 0, 0.143, 0),
            (148, 50, 0.169, 0),
            (147, 90, 0.177, 0),
            (147, 89, 0.177, 0),
            (150, 0, 0.146, 0),
            (147, 109, 0.183, 0),
            (148, 60, 0.175, 0),
            (149, 82, 0.173, 0),
            (148, 89, 0.192, 0),
        ],
        [
            (149, 145, 0.196, 0),
            (147, 256, 0.240, 0),
            (149, 14, 0.157, 0),
            (150, 0, 0.123, 0),
            (149, 171, 0.209, 0),
            (150, 0, 0.140, 0),
            (149, 50, 0.167, 0),
            (150, 0, 0.150, 0),
            (150, 0, 0.134, 0),
            (150, 0, 0.121, 0),
            (150, 0, 0.147, 0),
            (149, 5, 0.153, 0),
            (148, 12, 0.156, 0),
            (148, 638, 0.449, 196),
            (148, 15, 0.163, 0),
        ],
        [
            (147, 65, 0.168, 0),
            (144, 139, 0.205, 0),
            (148, 45, 0.159, 0),
            (148, 11, 0.153, 0),
            (149, 43, 0.152, 0),
            (148, 6, 0.154, 0),
            (147, 42, 0.158, 0),
            (149, 18, 0.155, 0),
            (148, 64, 0.163, 0),
            (146, 129, 0.204, 0),
            (145, 445, 0.263, 0),
            (148, 62, 0.165, 0),
            (147, 118, 0.170, 0),
            (143, 81, 0.183, 0),
            (147, 121, 0.178, 0),
        ],
    ],
    [
        [
            (1, 986, 0.5193, 586),
            (80, 644, 0.4031, 744),
            (136, 165, 0.2298, 0),
            (148, 173, 0.2235, 0),
            (150, 0, 0.1420, 0),
            (150, 0, 0.1365, 0),
            (150, 0, 0.1471, 0),
            (150, 0, 0.1312, 0),
            (150, 0, 0.1482, 0),
            (149, 55, 0.1756, 0),
            (150, 0, 0.1328, 0),
            (150, 0, 0.1480, 0),
            (148, 2, 0.1529, 0),
            (135, 232, 0.2628, 0),
            (42, 786, 0.4505, 698),
        ],
        [
            (147, 108, 0.200, 0),
            (147, 20, 0.156, 0),
            (145, 67, 0.174, 0),
            (146, 114, 0.181, 0),
            (145, 139, 0.194, 0),
            (147, 67, 0.170, 0),
            (149, 27, 0.166, 0),
            (144, 132, 0.201, 0),
            (147, 65, 0.165, 0),
            (144, 247, 0.241, 0),
            (147, 68, 0.159, 0),
            (143, 181, 0.212, 0),
            (142, 125, 0.203, 0),
            (147, 102, 0.189, 0),
            (147, 134, 0.200, 0),
        ],
        [
            (148, 112, 0.191, 0),
            (149, 9, 0.156, 0),
            (149, 178, 0.171, 0),
            (148, 69, 0.169, 0),
            (149, 26, 0.156, 0),
            (148, 67, 0.174, 0),
            (150, 0, 0.140, 0),
            (149, 66, 0.174, 0),
            (149, 138, 0.176, 0),
            (150, 0, 0.131, 0),
            (149, 160, 0.183, 0),
            (148, 106, 0.175, 0),
            (149, 121, 0.182, 0),
            (145, 57, 0.178, 0),
            (149, 203, 0.200, 0),
        ],
        [
            (146, 221, 0.197, 0),
            (146, 85, 0.195, 0),
            (146, 139, 0.178, 0),
            (143, 203, 0.188, 0),
            (149, 87, 0.154, 0),
            (147, 78, 0.172, 0),
            (147, 41, 0.169, 0),
            (149, 45, 0.160, 0),
            (146, 243, 0.219, 0),
            (144, 185, 0.180, 0),
            (144, 119, 0.172, 0),
            (139, 212, 0.207, 0),
            (147, 139, 0.203, 0),
            (146, 131, 0.174, 0),
            (142, 132, 0.240, 0),
        ],
    ],
];
