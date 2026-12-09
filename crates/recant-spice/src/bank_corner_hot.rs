//! Issue #1562 (Refs #586) Part 2: Failure Mode 2 closure — signed sub-percent
//! `k3` `cell_steady` amplitude slopes at `125 °C`, slow-loop noise/step/`M` /
//! `READING_ERROR` physical floor paired with `bank_slow_cost` comparator energy
//! (`∝ 1/σ²`), `10 MHz 125 °C` recovery retune, and `1 MHz` operating-point
//! derating (`V_dd ∈ {0.65, 0.70} V` at `125 °C`, `0.60 V` at `85 °C`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::bank::{C_REF, Design, Load, Pick, QModel};
use crate::bank_anchor::share_stats;
use crate::bank_corner_block::BlockCaseMetrics;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, UNSEEN_SEEDS, bounding_cases,
    model_run_mismatched, model_seed, turned_law,
};
use crate::bank_cosim as bc;
use crate::bank_lock::SUSTAINER;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, GUARDED_070, Schedule, Settle, WEIGHTS_060};
use crate::bank_slow::{SLOW, Slow};
use crate::bank_slow_cost::{COST, Cost};
use crate::bank_slow_run::{CASES, Case};
use crate::vdd_flavor::Cond;

/// Retuned `10 MHz` hot-corner guarded hold (`on = 0.25`, `w_3 = 0.25`).
pub const GUARDED_070_HOT: Settle = Settle {
    on: 0.25,
    ..GUARDED_070
};

/// Retuned `10 MHz` hot-corner per-harmonic holding weights (`w_3: 0.5 -> 0.25`).
pub const WEIGHTS_070_HOT: [f64; 5] = [2.0, 0.25, 0.5, 0.625, 0.5];

/// Retuned `10 MHz` hot-corner [`Schedule`].
pub const SCHED_070_HOT: Schedule = Schedule::Guarded(GUARDED_070_HOT, WEIGHTS_070_HOT);

/// Retuned `1 MHz` derated-corner per-harmonic holding weights (`w_3: 0.4 -> 0.20`).
pub const WEIGHTS_060_HOT: [f64; 5] = [1.5, 0.20, 0.4, 0.5, 0.5];

/// Retuned `1 MHz` derated-corner [`Schedule`].
pub const SCHED_060_HOT: Schedule = Schedule::Guarded(GUARDED_060, WEIGHTS_060_HOT);

/// Low-noise comparator slow-loop (`σ_comp = 0.50 mV`, `4×` StrongARM energy).
pub const LOOP_SIG05: Slow = Slow {
    noise: 0.5e-3,
    ..LOOP
};

/// The 3 `1 MHz` operating-point derating candidates: `(label, corner, temp_c, vdd_v)`.
pub const DERATED_1MHZ_SPECS: [(&str, &str, f64, f64); 3] = [
    ("1M-FF-0.60V-85C", "FF", 85.0, 0.60),
    ("1M-FF-0.65V-125C", "FF", 125.0, 0.65),
    ("1M-FF-0.70V-125C", "FF", 125.0, 0.70),
];

/// Part 2A signed sub-percent `k3` `cell_steady` amplitude slope row (`tick/3200`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct K3SlopeRow {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index (`1`: `SS 125 °C`, `3`: `FF 125 °C`).
    pub corner_idx: usize,
    /// Corner condition.
    pub cond: Cond,
    /// Corner `+2°` reference cost (`Error::Phase(3, +2.0)`), points of `D`.
    pub two_deg_pt: f64,
    /// Corner `-2°` cost (`Error::Phase(3, -2.0)`), points of `D`.
    pub neg_two_deg_pt: f64,
    /// Measured rises (`points` of `D`) at [`K3_SUBPCT_PROBES`].
    pub rises_pt: [f64; 8],
    /// Linear slope `c1` (`pt / %`) of `ΔE/D(a_3) ≈ c1 * a_3 + c2 * a_3^2`.
    pub slope_c1_pt_per_pct: f64,
    /// Quadratic term `c2` (`pt / %^2`).
    pub quad_c2_pt_per_pct2: f64,
    /// Max absolute residual from pure linear fit through `(0, 0)`, points of `D`.
    pub lin_max_resid_pt: f64,
    /// Max absolute residual from linear+quadratic fit through `(0, 0)`, points of `D`.
    pub quad_max_resid_pt: f64,
    /// True sub-percent interpolated `k3` amplitude margin (smaller sign, `%`).
    pub true_k3_margin_pct: f64,
    /// `#1550`'s `±2%` linear-interpolated `k3` amplitude margin (smaller sign, `%`).
    pub lin2_k3_margin_pct: f64,
}

/// Part 2C evaluated `1 MHz` derated operating-point row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Derated1MhzRow {
    /// Short label from [`DERATED_1MHZ_SPECS`].
    pub label: &'static str,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Supply voltage, V.
    pub vdd: f64,
    /// Live `tgate` worst-point `R_on_max`, Ω.
    pub r_on_max_ohm: f64,
    /// Stage time constant `R_on_max * Stage::of_data().c`, ps.
    pub tau_ps: f64,
    /// Nominal `cell_steady` `functional()`.
    pub nom_functional: bool,
    /// Nominal `cell_steady` `used()`.
    pub nom_used: f64,
    /// Own `2°` cost (`Error::Phase(3, 2.0)`), points of `D`.
    pub two_deg_pt: f64,
    /// Derived `k = 3..9` corner margin [`Set`] (`tick/3200`).
    pub set: Set,
    /// Nominal 8-phase block metrics (`after_waves = 1`, `ramp/40`, `Random`).
    pub block_nom: BlockCaseMetrics,
    /// `joint_corner` (`pat(12, 8)` at `0.15×` `set`) 8-phase block metrics.
    /// `g_rel` uses conservative `TT 25 °C` trapped `η` (`PINNED_COUPLED_T_ETA[1][0]`).
    pub block_jcor: BlockCaseMetrics,
    /// `150`-run deterministic slow-loop metrics at this operating point (`LOOP`, `GUARDED_060`).
    pub model: HotSweepMetrics,
    /// `150`-run deterministic slow-loop metrics under retuned (`LOOP_SIG05`, `SCHED_060_HOT`).
    pub model_retuned: HotSweepMetrics,
}

/// One live `ngspice 45.2` Part 2D `6,144`-cycle slow-loop validation case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveHotCase {
    /// Short descriptive label.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Corner condition.
    pub cond: Cond,
    /// Supply voltage, V (`0.70`, `0.60`, `0.65`, or `0.70` at `1 MHz`).
    pub vdd: f64,
    /// Whether physical bank stays fixed at `TT` (`true`) or is matched to operating point (`false`).
    pub fixed_tt_bank: bool,
    /// Slow-loop settings (`noise`, `m`, etc.).
    pub slow: Slow,
    /// Guarded schedule.
    pub sched: Schedule,
    /// Disturbance case.
    pub case: Case,
    /// Feed-forward error (`0.25`, `-0.25`, or `0.0`).
    pub ff_err: f64,
    /// Unseen seed index (`15..=17`).
    pub seed_idx: usize,
}

/// One evaluated live `ngspice 45.2` Part 2D slow-loop result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveHotResult {
    /// Input specification.
    pub spec: LiveHotCase,
    /// Plant `tau`, ps.
    pub tau_ps: f64,
    /// First held cycle.
    pub held: Option<usize>,
    /// Judgment on frozen `TT` margins.
    pub tt: (usize, usize, bool, f64, usize),
    /// Judgment on operating-point corner margins.
    pub corner: (usize, usize, bool, f64, usize),
    /// Tail RMS of `|k3 amp error|` (`%`) on this live run.
    pub k3_amp_rms_pct: f64,
    /// Tail peak `|k3 amp error|` (`%`) on this live run.
    pub k3_amp_max_pct: f64,
}

/// Signed sub-percent `k3` amplitude perturbation probes (`%`) for Part 2A.
pub const K3_SUBPCT_PROBES: [f64; 8] = [-2.0, -1.0, -0.5, -0.2, 0.2, 0.5, 1.0, 2.0];

/// Comparator noise levels swept in Part 2B, V.
pub const SIGMA_GRID_V: [f64; 5] = [1.0e-3, 0.5e-3, 0.25e-3, 0.10e-3, 0.0];

/// Feed-forward temperature reading error levels swept in Part 2B (fraction).
pub const FF_ERR_GRID: [f64; 3] = [0.25, 0.10, 0.0];

/// Loop update periods `M` swept in Part 2B (cycles).
pub const M_GRID: [usize; 2] = [32, 64];

/// Comparator energy & efficiency trade at comparator input noise `sigma_v` (V)
/// and update period `m` (cycles), scaling StrongARM comparison energy `∝ 1/σ²`
/// relative to [`SLOW`]`::noise` (`1.0 mV`) on [`COST`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopEnergyTrade {
    /// Comparator input noise σ, V (`0.0` = idealized noiseless floor).
    pub sigma_v: f64,
    /// Update interval `M`, cycles.
    pub m: usize,
    /// Per-cycle comparator energy `(lo, hi)`, fJ/cycle/rail (`∞` if `sigma_v == 0`).
    pub comp_fj: (f64, f64),
    /// Total per-cycle slow-loop energy `(lo, hi)`, fJ/cycle/rail.
    pub total_fj: (f64, f64),
    /// Efficiency penalty `Δη = -(E_loop - E_base) / C_T V_dd²` vs baseline `σ=1 mV, M=32`,
    /// `(lo, hi)` (negative = efficiency drop).
    pub delta_eta_vs_base: (f64, f64),
    /// Per-rail `C_T V_dd²` energy basis, pJ.
    pub ct_v2_pj: f64,
    /// Absolute controller share `E_loop / C_T V_dd²` `(lo, hi)`, percentage points.
    pub ctl_share_pt: (f64, f64),
    /// Delta vs `#18`'s open-loop [`SUSTAINER`] controller `(lo, hi)`, percentage points of `C_T V_dd²`.
    pub vs_open_ctl_pt: (f64, f64),
}

/// Compute [`LoopEnergyTrade`] for design `d` at comparator noise `sigma_v` (V)
/// and update interval `m` (cycles).
pub fn loop_energy_trade(d: &Design, sigma_v: f64, m: usize) -> LoopEnergyTrade {
    let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
    let old_ctl = SUSTAINER.controller_per_cycle(d.res.len());
    let base_s = Slow { m: LOOP.m, ..LOOP };
    let base_e = COST.per_cycle(&base_s);
    if sigma_v <= 0.0 {
        return LoopEnergyTrade {
            sigma_v,
            m,
            comp_fj: (f64::INFINITY, f64::INFINITY),
            total_fj: (f64::INFINITY, f64::INFINITY),
            delta_eta_vs_base: (f64::NEG_INFINITY, f64::NEG_INFINITY),
            ct_v2_pj: ct_v2 * 1e12,
            ctl_share_pt: (f64::INFINITY, f64::INFINITY),
            vs_open_ctl_pt: (f64::INFINITY, f64::INFINITY),
        };
    }
    let scale = (SLOW.noise / sigma_v).powi(2);
    let c = Cost {
        comparison: (COST.comparison.0 * scale, COST.comparison.1 * scale),
        ..COST
    };
    let s = Slow {
        m,
        noise: sigma_v,
        ..LOOP
    };
    let tot = c.per_cycle(&s);
    let comp = (
        8.0 * c.comparison.0 / c.every as f64,
        8.0 * c.comparison.1 / c.every as f64,
    );
    LoopEnergyTrade {
        sigma_v,
        m,
        comp_fj: (comp.0 * 1e15, comp.1 * 1e15),
        total_fj: (tot.0 * 1e15, tot.1 * 1e15),
        delta_eta_vs_base: (-(tot.0 - base_e.0) / ct_v2, -(tot.1 - base_e.1) / ct_v2),
        ct_v2_pj: ct_v2 * 1e12,
        ctl_share_pt: (100.0 * tot.0 / ct_v2, 100.0 * tot.1 / ct_v2),
        vs_open_ctl_pt: (
            100.0 * (tot.0 - old_ctl) / ct_v2,
            100.0 * (tot.1 - old_ctl) / ct_v2,
        ),
    }
}

/// Deterministic steady-state `k3` RMS and corner-margin hold summary over `150` runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HotSweepMetrics {
    /// Standard `150`-run [`RelockSummary`] on the evaluated corner margin [`Device`].
    pub cor: RelockSummary,
    /// Standard `150`-run [`RelockSummary`] on the frozen `TT` margin [`Device`].
    pub tt: RelockSummary,
    /// Tail RMS of `|k3 amp error|` across all `150 × 1,024` tail cycles, `%`.
    pub k3_amp_rms_pct: f64,
    /// Tail peak `|k3 amp error|` across all `150 × 1,024` tail cycles, `%`.
    pub k3_amp_max_pct: f64,
    /// Tail RMS of `|k3 phase error|` across all `150 × 1,024` tail cycles, deg.
    pub k3_phase_rms_deg: f64,
    /// Total tail cycles out of `cor` joint budget attributed to `k = 3` (`by_harmonic[1]`).
    pub k3_tail_exits: usize,
    /// Worst `k3` continuous share across all `150 × 1,024` tail cycles.
    pub k3_max_share: f64,
}

/// Build the 5 model disturbance cases scaled to feed-forward error `ff_err`.
pub fn model_cases_err(ff_err: f64) -> [(Case, f64); 5] {
    [
        (CASES[2], ff_err),
        (CASES[2], -ff_err),
        (CASES[1], ff_err),
        (CASES[1], -ff_err),
        (CASES[0], ff_err),
    ]
}

/// Evaluate `150` deterministic envelope-model runs (`5` sets × `5` cases × `6` seeds)
/// at `(d_ctrl, tau_ctrl)` driving `(d_plant, tau_plant)` under `(slow, sched, ff_err)`,
/// recording both `RelockSummary` and exact tail `k3` RMS / peak metrics.
pub fn sweep_hot_model(
    (d_ctrl, tau_ctrl): (&Design, f64),
    (d_plant, tau_plant): (&Design, f64),
    (slow, sched, ff_err): (&Slow, &Schedule, f64),
    (tt_dev, cor_dev): (&Device, &Device),
    workers: usize,
) -> HotSweepMetrics {
    let cases = model_cases_err(ff_err);
    let jobs: Vec<(Case, f64, u64)> = MODEL_SETS
        .iter()
        .flat_map(|&ms_name| {
            cases
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let next = AtomicUsize::new(0);
    type Row = (
        (usize, usize, bool, f64, usize),
        (usize, usize, bool, f64, usize),
        (f64, f64, f64, usize, f64),
    );
    let rows: Mutex<Vec<Row>> = Mutex::new(Vec::with_capacity(jobs.len()));
    let (a3_lim, p3_lim) = ms::margin_in(&cor_dev.set, 3);
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = turned_law(e);
                    let cy = model_run_mismatched(
                        (d_ctrl, tau_ctrl),
                        (d_plant, tau_plant),
                        &c,
                        (slow, &l, sched),
                        (RELOCK_CYCLES, sd),
                    );
                    let judge = |dev: &Device| {
                        let t = tail(d_plant, &cy, slow.m, dev);
                        let ss = share_stats(d_plant, &cy, dev, TAIL_CYCLES);
                        (
                            t.within,
                            t.longest,
                            t.lock.is_some_and(|x| x.1 == 0),
                            ss.max_share,
                            ss.band_1st_fails,
                        )
                    };
                    let t_cor = tail(d_plant, &cy, slow.m, cor_dev);
                    let end = &cy[cy.len().saturating_sub(TAIL_CYCLES)..];
                    let (mut a3_sq, mut a3_max, mut p3_sq, mut s3_max) = (0.0, 0.0f64, 0.0, 0.0f64);
                    for y in end {
                        let errs = bc::errors(d_plant, &y.v);
                        let (_, a3, p3) = errs[1];
                        a3_sq += a3 * a3;
                        a3_max = a3_max.max(a3.abs());
                        p3_sq += p3 * p3;
                        s3_max = s3_max.max((a3.abs() / a3_lim).max(p3.abs() / p3_lim));
                    }
                    let n = end.len().max(1) as f64;
                    rows.lock().unwrap().push((
                        judge(tt_dev),
                        judge(cor_dev),
                        (a3_sq / n, a3_max, p3_sq / n, t_cor.by_harmonic[1], s3_max),
                    ));
                }
            }));
        }
    });
    let all = rows.into_inner().unwrap();
    let agg = |pick_fn: fn(&Row) -> (usize, usize, bool, f64, usize)| -> RelockSummary {
        let mut s = RelockSummary {
            total: all.len(),
            hold_ok: 0,
            relock_ok: 0,
            longest_out: 0,
            min_within: TAIL_CYCLES,
            max_share: 0.0,
            band_1st_fails: 0,
        };
        for item in &all {
            let (within, longest, relock, max_s, b1) = pick_fn(item);
            s.hold_ok += usize::from(within == TAIL_CYCLES);
            s.relock_ok += usize::from(relock);
            s.longest_out = s.longest_out.max(longest);
            s.min_within = s.min_within.min(within);
            s.max_share = s.max_share.max(max_s);
            s.band_1st_fails += b1;
        }
        s
    };
    let n = all.len().max(1) as f64;
    let a3_rms = (all.iter().map(|r| r.2.0).sum::<f64>() / n).sqrt();
    let a3_max = all.iter().map(|r| r.2.1).fold(0.0, f64::max);
    let p3_rms = (all.iter().map(|r| r.2.2).sum::<f64>() / n).sqrt();
    let k3_exits = all.iter().map(|r| r.2.3).sum();
    let k3_max_share = all.iter().map(|r| r.2.4).fold(0.0, f64::max);
    HotSweepMetrics {
        cor: agg(|x| x.1),
        tt: agg(|x| x.0),
        k3_amp_rms_pct: 100.0 * a3_rms,
        k3_amp_max_pct: 100.0 * a3_max,
        k3_phase_rms_deg: p3_rms,
        k3_tail_exits: k3_exits,
        k3_max_share,
    }
}

/// Construct a bank [`Design`] at arbitrary `(f_hz, vdd)` and `tau` (used for
/// `1 MHz` bumped `V_dd ∈ {0.65, 0.70} V` operating-point sweeps).
pub fn design_at(name: &'static str, f: f64, vdd: f64, tau: f64) -> Design {
    let data = Load { c: C_REF, tau };
    let none = Load { c: 0.0, tau };
    Design::new(Pick { name, f, vdd }, (data, none), QModel::Equal)
}

/// Fit linear + quadratic polynomial `y(a) ≈ c1 * a + c2 * a^2` (exact through
/// `(0, 0)`) to signed `(a_pct, rise_pt)` pairs, returning `(c1, c2, lin_max_resid_pt, quad_max_resid_pt)`.
pub fn fit_k3_slope(pts: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    let (mut s2, mut s3, mut s4, mut sy1, mut sy2) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(a, y) in pts {
        let a2 = a * a;
        s2 += a2;
        s3 += a2 * a;
        s4 += a2 * a2;
        sy1 += a * y;
        sy2 += a2 * y;
    }
    let det = s2 * s4 - s3 * s3;
    let c1 = (s4 * sy1 - s3 * sy2) / det;
    let c2 = (s2 * sy2 - s3 * sy1) / det;
    let c1_only = sy1 / s2;
    let lin_resid = pts
        .iter()
        .map(|&(a, y)| (y - c1_only * a).abs())
        .fold(0.0, f64::max);
    let quad_resid = pts
        .iter()
        .map(|&(a, y)| (y - (c1 * a + c2 * a * a)).abs())
        .fold(0.0, f64::max);
    (c1, c2, lin_resid, quad_resid)
}

/// Build the 10-run Part 2D live `ngspice 45.2` (`6,144`-cycle) slow-loop
/// validation matrix:
/// - `0..3`: `10 MHz FF 125 °C` retuned recovery (`SCHED_070_HOT`, `σ=0.5 mV`, `FixedBankCtrlTt`)
/// - `3..5`: `10 MHz SS 125 °C` retuned recovery (`SCHED_070_HOT`, `σ=0.5 mV`, `FixedBankCtrlTt`)
/// - `5..7`: `1 MHz FF 125 °C` floor confirmation (`ff = 0.0`, `σ = 0.5 mV` vs noiseless `σ = 0.0 mV`)
/// - `7..9`: `1 MHz FF 0.60 V 85 °C` T-derated recovery (`SCHED_060_HOT`, `σ=0.5 mV`)
/// - `9..10`: `1 MHz FF 0.70 V 125 °C` Vdd-bumped recovery (`SCHED_060_HOT`, `σ=0.5 mV`)
pub fn live_hot_matrix() -> Vec<LiveHotCase> {
    let bc = bounding_cases();
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let mut v = Vec::with_capacity(10);
    for (ci, sidx, lbl) in [
        (0, UNSEEN_SEEDS[0], "10M-FF125-ret-trim"),
        (1, UNSEEN_SEEDS[0], "10M-FF125-ret-d286p"),
        (2, UNSEEN_SEEDS[2], "10M-FF125-ret-d286m"),
    ] {
        v.push(LiveHotCase {
            label: lbl,
            pick: 0,
            cond: EXTREME_CORNERS[3],
            vdd: 0.70,
            fixed_tt_bank: true,
            slow: LOOP_SIG05,
            sched: SCHED_070_HOT,
            case: bc[ci].0,
            ff_err: bc[ci].1,
            seed_idx: sidx,
        });
    }
    for (ci, sidx, lbl) in [
        (0, UNSEEN_SEEDS[0], "10M-SS125-ret-trim"),
        (1, UNSEEN_SEEDS[0], "10M-SS125-ret-d286p"),
    ] {
        v.push(LiveHotCase {
            label: lbl,
            pick: 0,
            cond: EXTREME_CORNERS[1],
            vdd: 0.70,
            fixed_tt_bank: true,
            slow: LOOP_SIG05,
            sched: SCHED_070_HOT,
            case: bc[ci].0,
            ff_err: bc[ci].1,
            seed_idx: sidx,
        });
    }
    for (lbl, slow) in [
        ("1M-FF125-ff0-sig0.5", LOOP_SIG05),
        ("1M-FF125-ff0-sig0.0", Slow { noise: 0.0, ..LOOP }),
    ] {
        v.push(LiveHotCase {
            label: lbl,
            pick: 1,
            cond: EXTREME_CORNERS[3],
            vdd: 0.60,
            fixed_tt_bank: false,
            slow,
            sched: sc1,
            case: bc[1].0,
            ff_err: 0.0,
            seed_idx: UNSEEN_SEEDS[0],
        });
    }
    let (_, c85, t85, v85) = DERATED_1MHZ_SPECS[0];
    let (_, c70, t70, v70) = DERATED_1MHZ_SPECS[2];
    for (lbl, corner, temp, vdd, ci) in [
        ("1M-FF85C-ret-trim", c85, t85, v85, 0),
        ("1M-FF85C-ret-d286p", c85, t85, v85, 1),
        ("1M-FF125-070V-d286p", c70, t70, v70, 1),
    ] {
        v.push(LiveHotCase {
            label: lbl,
            pick: 1,
            cond: Cond { corner, temp },
            vdd,
            fixed_tt_bank: false,
            slow: LOOP_SIG05,
            sched: SCHED_060_HOT,
            case: bc[ci].0,
            ff_err: bc[ci].1,
            seed_idx: UNSEEN_SEEDS[0],
        });
    }
    v
}
