//! Issue #1731 (Refs #586) Part 2: `1 MHz` derated `FixedBankCtrlTt` `d286p`
//! `k3` post-hold creep characterization and retune across all `4` operating
//! points (`SS/FF × {0.60 V 85 °C, 0.70 V 125 °C}`):
//! - Stage A: pure schedule retune (`w_3`, `off`, `on`, `scale`) at `#1625`'s
//!   `LOOP_SIG05` (`V_os = 1.0 mV`, `σ = 0.5 mV`, where `V_os/σ = 2.0` causes
//!   `4.48×` small-signal chopped-comparator gain collapse).
//! - Stage B: Pelgrom-matched `LOOP_SIG05_PELGROM` (`V_os = 0.5 mV`, `σ = 0.5 mV`),
//!   correcting `#1625`'s `LOOP_SIG05` mismatch (which paired `4×`-area thermal
//!   noise `σ = 0.5 mV` with `1×`-area `V_os = 1.0 mV`) at the same `σ = 0.5 mV`
//!   comparator energy across the same schedule grid.
//! - Pre-registered unified schedule [`SCHED_060_DERATED`] (`off = 1.0`,
//!   `w_3 = 0.15`, keeping `GUARDED_060`'s `window = 16, on = 0.25, scale = 0.1875`)
//!   paired with [`LOOP_SIG05_PELGROM`], verified on `MODEL_SETS_10` (`300`-run
//!   combined) and `MODEL_SETS_10[5..]` (`150`-run strictly unseen holdout),
//!   `TT 25 °C`, `StrobeMode::Antipodal`, and `14` live `ngspice 45.2` runs.

use std::f64::consts::PI;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor::{FROZEN_EVEN_BUDGET, PRIMARY_JOINT_SHARE, share_stats};
use crate::bank_corner_beol_lut::MODEL_SETS_10;
use crate::bank_corner_hot::{HotSweepMetrics, LOOP_SIG05, LiveHotCase, design_at};
use crate::bank_corner_hot_pins::PINNED_DERATED_1MHZ;
use crate::bank_corner_hot_signoff_pins::PINNED_SS_DERATED_1MHZ;
use crate::bank_corner_hot_signoff_run::LiveHotSignoffResult;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, TAIL_CYCLES, UNSEEN_SEEDS, bounding_cases,
    design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_relock_run::run_held_mismatched;
use crate::bank_corner_signoff_model::sweep_hot_fast_mode;
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, Settle, WEIGHTS_060};
use crate::bank_slow::{Slow, StrobeMode};
use crate::bank_slow_run::Plant;
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{self as vf, Cond};

/// Pelgrom-matched `4×`-area StrongARM comparator (`V_os = 0.5 mV, σ = 0.5 mV`):
/// corrects `#1625`'s [`LOOP_SIG05`] (which paired `4×`-area `σ = 0.5 mV` with
/// `1×`-area `V_os = 1.0 mV`), keeping identical `σ = 0.5 mV` comparator energy
/// while restoring `V_os/σ = 1.0` and `4.48×` small-signal chopped gain.
pub const LOOP_SIG05_PELGROM: Slow = Slow {
    offset: 0.5e-3,
    noise: 0.5e-3,
    ..LOOP
};

/// Pre-registered `1 MHz` derated guarded hold (`off: 0.625 -> 1.0`, eliminating
/// spurious `5×` floor-`1.0` guard-trip bursts while leaving `window = 16`,
/// `on = 0.25`, and `scale = 0.1875` unchanged from [`GUARDED_060`]).
pub const GUARDED_060_DERATED: Settle = Settle {
    off: 1.0,
    ..GUARDED_060
};

/// Pre-registered `1 MHz` derated holding weights (`w_3: 0.40 -> 0.15`).
pub const WEIGHTS_060_DERATED: [f64; 5] = [1.5, 0.15, 0.4, 0.5, 0.5];

/// Unified pre-registered `1 MHz` derated [`Schedule`].
pub const SCHED_060_DERATED: Schedule = Schedule::Guarded(GUARDED_060_DERATED, WEIGHTS_060_DERATED);

/// Analytical small-signal chopped-comparator gain `dE[s]/de|_{e=0}` (`1 / mV`):
/// `sqrt(2/π) * (1 / σ_mV) * exp(-0.5 * (V_os / σ)²)`.
pub fn chopped_comp_gain_per_mv(offset_v: f64, sigma_v: f64) -> f64 {
    let ratio = offset_v / sigma_v;
    (2.0 / PI).sqrt() / (sigma_v * 1e3) * (-0.5 * ratio * ratio).exp()
}

/// One of the `4` `1 MHz` derated `FixedBankCtrlTt` operating points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeratedCornerSpec {
    /// Short descriptive label.
    pub label: &'static str,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Supply voltage, V.
    pub vdd: f64,
    /// Plant stage time constant `tau`, ps.
    pub tau_ps: f64,
    /// Operating-point corner margin [`Set`].
    pub set: Set,
}

/// All `4` `1 MHz` derated `FixedBankCtrlTt` operating points in canonical order:
/// `[SS 0.60V 85C, FF 0.60V 85C, SS 0.70V 125C, FF 0.70V 125C]`.
pub fn derated_corner_specs() -> [DeratedCornerSpec; 4] {
    let mk = |label, corner, temp, vdd, tau_ps, set| DeratedCornerSpec {
        label,
        cond: Cond { corner, temp },
        vdd,
        tau_ps,
        set,
    };
    [
        mk(
            "1M-SS-0.60V-85C",
            "SS",
            85.0,
            0.60,
            PINNED_SS_DERATED_1MHZ[0].0,
            PINNED_SS_DERATED_1MHZ[0].2,
        ),
        mk(
            "1M-FF-0.60V-85C",
            "FF",
            85.0,
            0.60,
            PINNED_DERATED_1MHZ[0].0,
            PINNED_DERATED_1MHZ[0].2,
        ),
        mk(
            "1M-SS-0.70V-125C",
            "SS",
            125.0,
            0.70,
            PINNED_SS_DERATED_1MHZ[1].0,
            PINNED_SS_DERATED_1MHZ[1].2,
        ),
        mk(
            "1M-FF-0.70V-125C",
            "FF",
            125.0,
            0.70,
            PINNED_DERATED_1MHZ[2].0,
            PINNED_DERATED_1MHZ[2].2,
        ),
    ]
}

/// Candidate schedule parameters `(w_3, off, on, scale)` for `1 MHz` derated tuning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeratedCand {
    /// Short label.
    pub label: &'static str,
    /// Third-harmonic holding weight `w_3`.
    pub w3: f64,
    /// Per-harmonic guard trip threshold `Settle::off`.
    pub off: f64,
    /// Global entry / per-harmonic return threshold `Settle::on`.
    pub on: f64,
    /// Holding step scale `Settle::scale`.
    pub scale: f64,
}

impl DeratedCand {
    /// Construct a candidate schedule tuple.
    pub const fn new(label: &'static str, w3: f64, off: f64, on: f64, scale: f64) -> Self {
        Self {
            label,
            w3,
            off,
            on,
            scale,
        }
    }

    /// Convert to [`Schedule::Guarded`] keeping `WEIGHTS_060`'s `[w1, _, w5, w7, w9]`.
    pub const fn schedule(self) -> Schedule {
        let mut w = WEIGHTS_060;
        w[1] = self.w3;
        Schedule::Guarded(
            Settle {
                window: GUARDED_060.window,
                on: self.on,
                off: self.off,
                scale: self.scale,
            },
            w,
        )
    }
}

/// Representative `8`-point Stage A vs Stage B ablation grid spanning `#1625`
/// baselines (`GUARDED_060`, `SCHED_060_HOT`), `off` (`0.50..1.00`), `w_3`
/// (`0.15..0.40`), and `scale` (`0.150, 0.1875`), culminating in [`SCHED_060_DERATED`].
pub const DERATED_STAGE_AB_GRID: [DeratedCand; 8] = [
    DeratedCand::new("base-060", 0.40, 0.625, 0.25, 0.1875),
    DeratedCand::new("hot-060", 0.20, 0.625, 0.25, 0.1875),
    DeratedCand::new("w20-off50", 0.20, 0.500, 0.25, 0.1875),
    DeratedCand::new("w25-off625", 0.25, 0.625, 0.25, 0.1875),
    DeratedCand::new("w20-off75", 0.20, 0.750, 0.25, 0.1875),
    DeratedCand::new("w20-off875", 0.20, 0.875, 0.25, 0.1875),
    DeratedCand::new("w20-off100-s150", 0.20, 1.000, 0.25, 0.150),
    DeratedCand::new("der-w15-off100", 0.15, 1.000, 0.25, 0.1875),
];

/// Evaluate one `(slow, sched, mode)` across all `4` derated `FixedBankCtrlTt`
/// operating points on `sets` (`MODEL_SETS` or `MODEL_SETS_10`).
pub fn eval_derated_4corners(
    tau_tt: f64,
    slow: &Slow,
    sched: &Schedule,
    mode: StrobeMode,
    sets: &[&str],
    workers: usize,
) -> [HotSweepMetrics; 4] {
    let specs = derated_corner_specs();
    std::array::from_fn(|i| {
        let sp = specs[i];
        let d_tt = design_at(sp.label, 1e6, sp.vdd, tau_tt);
        let cdev = Device {
            flavor: Flavor::Sram,
            vdd: sp.vdd,
            set: sp.set,
            joint: PRIMARY_JOINT_SHARE,
            worst: 0.0,
            even: FROZEN_EVEN_BUDGET[1],
        };
        sweep_hot_fast_mode(
            (&d_tt, sp.tau_ps * 1e-12),
            (&d_tt, sp.tau_ps * 1e-12),
            (slow, sched, 0.25),
            (&ms::SRAM_060, &cdev),
            mode,
            sets,
            workers,
        )
    })
}

/// Evaluate `1 MHz TT 25 °C` (`0.60 V`) regression under `(slow, sched, mode)`.
pub fn eval_1m_tt_regression(
    tau_tt: f64,
    slow: &Slow,
    sched: &Schedule,
    mode: StrobeMode,
    sets: &[&str],
    workers: usize,
) -> HotSweepMetrics {
    let d_tt = design_for_tau(1, tau_tt);
    sweep_hot_fast_mode(
        (&d_tt, tau_tt),
        (&d_tt, tau_tt),
        (slow, sched, 0.25),
        (&ms::SRAM_060, &ms::SRAM_060),
        mode,
        sets,
        workers,
    )
}

/// Run the `8`-candidate Stage A (`LOOP_SIG05`) vs Stage B (`LOOP_SIG05_PELGROM`)
/// deterministic sweep across all `4` derated corners on `MODEL_SETS`.
pub fn run_stage_ab_sweep(
    tau_tt: f64,
    workers: usize,
) -> ([[HotSweepMetrics; 4]; 8], [[HotSweepMetrics; 4]; 8]) {
    let run_stage = |sl: Slow| {
        std::array::from_fn(|ci| {
            let sc = DERATED_STAGE_AB_GRID[ci].schedule();
            eval_derated_4corners(
                tau_tt,
                &sl,
                &sc,
                StrobeMode::SingleEnded,
                &MODEL_SETS,
                workers,
            )
        })
    };
    (run_stage(LOOP_SIG05), run_stage(LOOP_SIG05_PELGROM))
}

/// Deterministic verification bundle for the pre-registered unified winner
/// (`LOOP_SIG05_PELGROM`, [`SCHED_060_DERATED`]): `300`-run combined
/// (`MODEL_SETS_10`), `150`-run strictly unseen holdout (`MODEL_SETS_10[5..]`),
/// `TT 25 °C` (`150` & `300` runs), and `StrobeMode::Antipodal` compatibility.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeratedWinnerChecks {
    /// `MODEL_SETS_10` (`300`-run combined: `5` tuning + `5` unseen sets) across `4` corners.
    pub combined_300: [HotSweepMetrics; 4],
    /// `MODEL_SETS_10[5..]` (`150`-run strictly unseen holdout) across `4` corners.
    pub unseen_150: [HotSweepMetrics; 4],
    /// `TT 25 °C` `150`-run (`SingleEnded`).
    pub tt_150: HotSweepMetrics,
    /// `TT 25 °C` `300`-run (`SingleEnded`).
    pub tt_300: HotSweepMetrics,
    /// `MODEL_SETS` (`150`-run) across all `4` derated corners under `StrobeMode::Antipodal`.
    pub antipodal_150: [HotSweepMetrics; 4],
    /// `TT 25 °C` `150`-run under `StrobeMode::Antipodal`.
    pub tt_antipodal_150: HotSweepMetrics,
}

/// Run all deterministic combined, strictly unseen holdout, `TT`, and `Antipodal`
/// checks for (`LOOP_SIG05_PELGROM`, [`SCHED_060_DERATED`]).
pub fn run_derated_winner_checks(tau_tt: f64, workers: usize) -> DeratedWinnerChecks {
    let sl = &LOOP_SIG05_PELGROM;
    let sc = &SCHED_060_DERATED;
    let se = StrobeMode::SingleEnded;
    let ap = StrobeMode::Antipodal;
    let unseen_150 = eval_derated_4corners(tau_tt, sl, sc, se, &MODEL_SETS_10[5..], workers);
    for (sp, r) in derated_corner_specs().iter().zip(&unseen_150) {
        eprintln!(
            "  R2-UNSEEN-150 {:<17} | COR=({}/150 l={} ms={:.4}) | k3_rms={:.4}%",
            sp.label, r.cor.hold_ok, r.cor.longest_out, r.cor.max_share, r.k3_amp_rms_pct
        );
    }
    DeratedWinnerChecks {
        combined_300: eval_derated_4corners(tau_tt, sl, sc, se, &MODEL_SETS_10, workers),
        unseen_150,
        tt_150: eval_1m_tt_regression(tau_tt, sl, sc, se, &MODEL_SETS, workers),
        tt_300: eval_1m_tt_regression(tau_tt, sl, sc, se, &MODEL_SETS_10, workers),
        antipodal_150: eval_derated_4corners(tau_tt, sl, sc, ap, &MODEL_SETS, workers),
        tt_antipodal_150: eval_1m_tt_regression(tau_tt, sl, sc, ap, &MODEL_SETS, workers),
    }
}

/// Build the `14`-run live `ngspice 45.2` `6,144`-cycle validation matrix for
/// (`LOOP_SIG05_PELGROM`, [`SCHED_060_DERATED`]):
/// - `0..12`: `4` derated corners × `{trim (s15), d286p (s15), d286m (s17)}`
/// - `12..14`: `TT 25 °C` (`0.60 V`) `{trim (s15), d286p (s15)}` regression runs
pub fn live_derated_tune_matrix() -> Vec<LiveHotCase> {
    let bc = bounding_cases();
    let specs = derated_corner_specs();
    let mut out = Vec::with_capacity(14);
    let labels: [[&'static str; 3]; 4] = [
        [
            "1M-SS85-060V-der-trim",
            "1M-SS85-060V-der-d286p",
            "1M-SS85-060V-der-d286m",
        ],
        [
            "1M-FF85-060V-der-trim",
            "1M-FF85-060V-der-d286p",
            "1M-FF85-060V-der-d286m",
        ],
        [
            "1M-SS125-070V-der-trim",
            "1M-SS125-070V-der-d286p",
            "1M-SS125-070V-der-d286m",
        ],
        [
            "1M-FF125-070V-der-trim",
            "1M-FF125-070V-der-d286p",
            "1M-FF125-070V-der-d286m",
        ],
    ];
    for (ci, sp) in specs.iter().enumerate() {
        for (bi, sidx) in [
            (0usize, UNSEEN_SEEDS[0]),
            (1, UNSEEN_SEEDS[0]),
            (2, UNSEEN_SEEDS[2]),
        ] {
            out.push(LiveHotCase {
                label: labels[ci][bi],
                pick: 1,
                cond: sp.cond,
                vdd: sp.vdd,
                fixed_tt_bank: true,
                slow: LOOP_SIG05_PELGROM,
                sched: SCHED_060_DERATED,
                case: bc[bi].0,
                ff_err: bc[bi].1,
                seed_idx: sidx,
            });
        }
    }
    for (label, bi) in [
        ("1M-TT25-060V-der-trim", 0usize),
        ("1M-TT25-060V-der-d286p", 1),
    ] {
        out.push(LiveHotCase {
            label,
            pick: 1,
            cond: Cond {
                corner: "TT",
                temp: 25.0,
            },
            vdd: 0.60,
            fixed_tt_bank: true,
            slow: LOOP_SIG05_PELGROM,
            sched: SCHED_060_DERATED,
            case: bc[bi].0,
            ff_err: bc[bi].1,
            seed_idx: UNSEEN_SEEDS[0],
        });
    }
    out
}

/// Run or replay all `14` Part 2 live `ngspice 45.2` `6,144`-cycle runs.
pub fn run_live_derated_tune_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    specs: &[LiveHotCase],
    workers: usize,
) -> Result<Vec<LiveHotSignoffResult>, String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&slow_dir).map_err(|e| format!("{}: {e}", slow_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let mut benches = Vec::with_capacity(specs.len());
    for sp in specs {
        benches.push(vf::bench(&tools, &mut cache, Flavor::Sram, sp.cond)?);
    }
    let der_specs = derated_corner_specs();
    let tau_tt = taus[1][0].tau_s;
    let t0 = Instant::now();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<LiveHotSignoffResult, String>>>> =
        Mutex::new((0..specs.len()).map(|_| None).collect());

    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&sp) = specs.get(i) else {
                        break;
                    };
                    let tr0 = Instant::now();
                    let b = &benches[i];
                    let (tau_plant, cor_set) = if let Some(ds) = der_specs
                        .iter()
                        .find(|r| r.cond == sp.cond && (r.vdd - sp.vdd).abs() < 1e-6)
                    {
                        (ds.tau_ps * 1e-12, ds.set)
                    } else {
                        (tau_tt, ms::SRAM_060.set)
                    };
                    let d_plant = if (sp.vdd - px::PICKS[1].vdd).abs() < 1e-9 {
                        design_for_tau(1, tau_tt)
                    } else {
                        design_at(sp.label, px::PICKS[1].hz, sp.vdd, tau_tt)
                    };
                    let timing = bc::timing(&px::Pick {
                        vdd: sp.vdd,
                        ..px::PICKS[1]
                    });
                    let l = turned_law(sp.ff_err);
                    let sd = unseen_seed(&sp.case, &LOOP, &l, sp.seed_idx);
                    let plant = Plant {
                        tools: b.tools(),
                        temp: sp.cond.temp,
                        design: &d_plant,
                        timing: &timing,
                        ph: bc::PHASE,
                        tau: tau_plant,
                    };
                    let res = run_held_mismatched(
                        (&d_plant, tau_plant),
                        &plant,
                        &sp.case,
                        (&sp.slow, &l, &sp.sched),
                        (RELOCK_CYCLES, sd),
                        &slow_dir,
                    )
                    .map(|lo| {
                        let cdev = Device {
                            flavor: Flavor::Sram,
                            vdd: sp.vdd,
                            set: cor_set,
                            joint: PRIMARY_JOINT_SHARE,
                            worst: 0.0,
                            even: FROZEN_EVEN_BUDGET[1],
                        };
                        let judge = |dev: &Device| {
                            let t = tail(&d_plant, &lo.cycles, sp.slow.m, dev);
                            let ss = share_stats(&d_plant, &lo.cycles, dev, TAIL_CYCLES);
                            (
                                t.within,
                                t.longest,
                                t.lock.is_some_and(|x| x.1 == 0),
                                ss.max_share,
                                ss.band_1st_fails,
                            )
                        };
                        let t_cor = tail(&d_plant, &lo.cycles, sp.slow.m, &cdev);
                        let window_max_share = std::array::from_fn(|w| {
                            let sl = &lo.cycles[w * TAIL_CYCLES..(w + 1) * TAIL_CYCLES];
                            share_stats(&d_plant, sl, &cdev, TAIL_CYCLES).max_share
                        });
                        let end = &lo.cycles[lo.cycles.len().saturating_sub(TAIL_CYCLES)..];
                        let (mut sq, mut mx) = (0.0, 0.0f64);
                        for y in end {
                            let a3 = bc::errors(&d_plant, &y.v)[1].1.abs();
                            sq += a3 * a3;
                            mx = mx.max(a3);
                        }
                        let cor_j = judge(&cdev);
                        let r = LiveHotSignoffResult {
                            spec: sp,
                            tau_ps: tau_plant * 1e12,
                            held: lo.held,
                            tt: judge(&ms::SRAM_060),
                            cor_lin2: cor_j,
                            cor_true: cor_j,
                            k3_amp_rms_pct: 100.0 * (sq / end.len().max(1) as f64).sqrt(),
                            k3_amp_max_pct: 100.0 * mx,
                            tail_by_harm: t_cor.by_harmonic,
                            window_max_share,
                        };
                        eprintln!(
                            "  R2-LIVE [{:02}/{} {:.1}s {:.1}s] {:<24} | {} {:>5.1}C {:.2}V | held={:?} | TT=({:4}/1024 l={:4} ms={:.4}) | COR=({:4}/1024 l={:4} rel={:<5} ms={:.4}) | k3={:.4}%/{:.4}% | by_h={:?}",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            sp.label,
                            sp.cond.corner,
                            sp.cond.temp,
                            sp.vdd,
                            r.held,
                            r.tt.0,
                            r.tt.1,
                            r.tt.3,
                            r.cor_true.0,
                            r.cor_true.1,
                            r.cor_true.2,
                            r.cor_true.3,
                            r.k3_amp_rms_pct,
                            r.k3_amp_max_pct,
                            r.tail_by_harm,
                        );
                        r
                    });
                    out.lock().unwrap()[i] = Some(res);
                }
            }));
        }
    });
    out.into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect()
}
