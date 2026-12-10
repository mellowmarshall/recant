//! Issue #1731 (Refs #586) Part 3: `FF 125 °C` upper `+Δτ/τ` ceiling resolution
//! (`FixedBankCtrlTt`, `MODEL_SETS` = `150` runs/pt) on both picks, pinning the
//! strict `#1580` pass ceiling (`>= 148/150, longest <= 55, b1 = 0`), the
//! grid-resolved `150`-run `b1 == 0` threshold, the dimensionless `ω_9 τ_est` /
//! `Δ(ω_9 τ)²` scaling across both picks, and `4` live `ngspice 45.2`
//! `6,144`-cycle boundary runs.

use std::f64::consts::TAU;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor::share_stats;
use crate::bank_corner_margins::LABELS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, UNSEEN_SEEDS,
    corner_device, design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_relock_run::run_held_mismatched;
use crate::bank_corner_signoff_model::sweep_model_sets_even;
use crate::bank_corner_trim::SCHED_070_ON25;
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow_run::{CASES, Case, Plant};
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// Extended upper `+Δτ/τ` ratio grid for `10 MHz FF 125 °C` (`τ_SS-40 / τ_FF125 ≈ 7.20×`),
/// including fine refinement `[3.0, 3.1, 3.2, 3.3, 3.5]` around the `b1 > 0` cliff.
pub const FF_CEIL_GRID_10M: [f64; 14] = [
    1.60, 2.0, 2.5, 3.0, 3.1, 3.2, 3.3, 3.5, 4.0, 5.0, 6.0, 7.2, 8.0, 10.0,
];

/// Extended upper `+Δτ/τ` ratio grid for `1 MHz FF 125 °C` (`τ_SS-40 / τ_FF125 ≈ 33.23×`),
/// including fine refinement `[8.0, 8.5, 8.75, 9.0, 9.5, 10.0]` around the `b1 > 0` cliff.
pub const FF_CEIL_GRID_1M: [f64; 17] = [
    1.60, 2.0, 3.0, 4.0, 6.0, 8.0, 8.5, 8.75, 9.0, 9.5, 10.0, 12.0, 15.0, 20.0, 25.0, 33.2, 40.0,
];

/// Resolved `(last_b1_zero_r, first_zero_hold_collapse_r)` boundary pairs for
/// live `ngspice 45.2` validation on `[10 MHz, 1 MHz]` `FF 125 °C`.
pub const FF_CEIL_LIVE_BOUNDS: [(f64, f64); 2] = [(3.1, 5.0), (8.75, 15.0)];

/// Compute dimensionless 9th-harmonic invariants `(ω_9 τ_est, (ω_9 τ_est)², Δ(ω_9 τ)²)`
/// where `ω_9 = 2π · 9 · f_hz` and `Δ(ω_9 τ)² = (ω_9 τ_est)² − (ω_9 τ_plant)²`.
pub fn omega9_tau_metrics(f_hz: f64, tau_plant_s: f64, tau_est_s: f64) -> (f64, f64, f64) {
    let w9 = TAU * 9.0 * f_hz;
    let x_est = w9 * tau_est_s;
    let x_plt = w9 * tau_plant_s;
    (x_est, x_est * x_est, x_est * x_est - x_plt * x_plt)
}

/// One swept ratio point on `FF 125 °C` (`FixedBankCtrlTt`, `MODEL_SETS`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FfCeilingPoint {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Ratio `r = tau_est / tau_ff125`.
    pub ratio: f64,
    /// Controller `tau_est`, ps.
    pub tau_est_ps: f64,
    /// Dimensionless `ω_9 τ_est`.
    pub omega9_tau_est: f64,
    /// Dimensionless `Δ(ω_9 τ)² = (ω_9 τ_est)² − (ω_9 τ_plant)²`.
    pub delta_omega9_tau_sq: f64,
    /// Frozen `TT` margin `150`-run summary.
    pub tt: RelockSummary,
}

/// Sweep `ratios` on `FF 125 °C` (`FixedBankCtrlTt`, `SCHED_070_ON25` / `GUARDED_060`,
/// `LOOP`) for `pick`.
pub fn sweep_ff125_upper_ratios(
    pick: usize,
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    ratios: &[f64],
    workers: usize,
) -> Vec<FfCeilingPoint> {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let scheds = [SCHED_070_ON25, Schedule::Guarded(GUARDED_060, WEIGHTS_060)];
    let d_tt = design_for_tau(pick, taus[pick][0].tau_s);
    let tau_ff = taus[pick][4].tau_s;
    let cdev = corner_device(pick, corner_sets[pick][3]);
    let f_hz = px::PICKS[pick].hz;
    ratios
        .iter()
        .map(|&ratio| {
            let tau_est = tau_ff * ratio;
            let (w9_est, _, d_w9_sq) = omega9_tau_metrics(f_hz, tau_ff, tau_est);
            let tt = sweep_model_sets_even(
                (&d_tt, tau_est),
                (&d_tt, tau_ff),
                (&LOOP, &scheds[pick]),
                (&tt_devs[pick], &cdev),
                None,
                &MODEL_SETS,
                workers,
            )
            .0;
            eprintln!(
                "  R3-FF {} | r={:>6.2}x tau_est={:>7.2}ps w9t={:.5} dw9t2={:.5e} | TT=({:3}/150 l={:4} min={:4} ms={:.4} b1={})",
                LABELS[pick],
                ratio,
                tau_est * 1e12,
                w9_est,
                d_w9_sq,
                tt.hold_ok,
                tt.longest_out,
                tt.min_within,
                tt.max_share,
                tt.band_1st_fails,
            );
            FfCeilingPoint {
                pick,
                ratio,
                tau_est_ps: tau_est * 1e12,
                omega9_tau_est: w9_est,
                delta_omega9_tau_sq: d_w9_sq,
                tt,
            }
        })
        .collect()
}

/// One live `ngspice 45.2` `6,144`-cycle `FF 125 °C` upper-cliff boundary run spec.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveFfCeilingCase {
    /// Short label.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Ratio `tau_est / tau_ff125`.
    pub ratio: f64,
    /// Disturbance case (`CASES[2]`).
    pub case: Case,
    /// Feed-forward error (`+0.25`).
    pub ff_err: f64,
    /// Unseen seed index (`UNSEEN_SEEDS[0]`).
    pub seed_idx: usize,
}

/// Evaluated live `ngspice 45.2` `FF 125 °C` upper-cliff boundary run result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveFfCeilingResult {
    /// Input specification.
    pub spec: LiveFfCeilingCase,
    /// Controller `tau_est`, ps.
    pub tau_est_ps: f64,
    /// Plant `tau_ff125`, ps.
    pub tau_plant_ps: f64,
    /// Dimensionless `ω_9 τ_est`.
    pub omega9_tau_est: f64,
    /// Dimensionless `Δ(ω_9 τ)²`.
    pub delta_omega9_tau_sq: f64,
    /// First held cycle (`Looped::held`).
    pub held: Option<usize>,
    /// Frozen `TT` judgment `(within, longest, relock_ok, max_share, b1)`.
    /// Note: `relock_ok` checks `tail(...).lock` on `1.0×` full margins (not
    /// `0.15×` joint share), so a collapsed run whose final `32+` cycles wander
    /// inside `1.0×` margins can still report `relock_ok == true` despite
    /// `within == 0` and `b1 > 0` (e.g. `10M 5.00×`: `lock = Some((6043, 0, None))`).
    pub tt: (usize, usize, bool, f64, usize),
    /// Corner judgment `(within, longest, relock_ok, max_share, b1)`.
    pub corner: (usize, usize, bool, f64, usize),
}

/// Build the `4`-run live `ngspice 45.2` `FF 125 °C` upper-cliff boundary matrix
/// using [`FF_CEIL_LIVE_BOUNDS`] (`(3.10×, 5.00×)` at `10 MHz`, `(8.75×, 15.00×)` at `1 MHz`).
pub fn live_ff_ceiling_matrix() -> Vec<LiveFfCeilingCase> {
    live_ff_ceiling_matrix_for(FF_CEIL_LIVE_BOUNDS)
}

/// Build a `4`-run live `ngspice 45.2` `FF 125 °C` boundary matrix from the
/// resolved `(inside_r, outside_r)` pairs `[10 MHz, 1 MHz]`.
pub fn live_ff_ceiling_matrix_for(bounds: [(f64, f64); 2]) -> Vec<LiveFfCeilingCase> {
    let mk = |label, pick, ratio| LiveFfCeilingCase {
        label,
        pick,
        ratio,
        case: CASES[2],
        ff_err: 0.25,
        seed_idx: UNSEEN_SEEDS[0],
    };
    vec![
        mk("10M-FF125-ceil-inside", 0, bounds[0].0),
        mk("10M-FF125-ceil-outside", 0, bounds[0].1),
        mk("1M-FF125-ceil-inside", 1, bounds[1].0),
        mk("1M-FF125-ceil-outside", 1, bounds[1].1),
    ]
}

/// Run or replay the `4` live `ngspice 45.2` `6,144`-cycle `FF 125 °C` boundary runs.
pub fn run_live_ff_ceiling_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    specs: &[LiveFfCeilingCase],
    workers: usize,
) -> Result<Vec<LiveFfCeilingResult>, String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&slow_dir).map_err(|e| format!("{}: {e}", slow_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let cond = EXTREME_CORNERS[3];
    let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond)?;
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let scheds = [SCHED_070_ON25, Schedule::Guarded(GUARDED_060, WEIGHTS_060)];
    let timings = [bc::timing(&px::PICKS[0]), bc::timing(&px::PICKS[1])];
    let t0 = Instant::now();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<LiveFfCeilingResult, String>>>> =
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
                    let d_tt = design_for_tau(sp.pick, taus[sp.pick][0].tau_s);
                    let tau_ff = taus[sp.pick][4].tau_s;
                    let tau_est = tau_ff * sp.ratio;
                    let (w9_est, _, d_w9_sq) =
                        omega9_tau_metrics(px::PICKS[sp.pick].hz, tau_ff, tau_est);
                    let l = turned_law(sp.ff_err);
                    let sd = unseen_seed(&sp.case, &LOOP, &l, sp.seed_idx);
                    let plant = Plant {
                        tools: b.tools(),
                        temp: cond.temp,
                        design: &d_tt,
                        timing: &timings[sp.pick],
                        ph: bc::PHASE,
                        tau: tau_ff,
                    };
                    let res = run_held_mismatched(
                        (&d_tt, tau_est),
                        &plant,
                        &sp.case,
                        (&LOOP, &l, &scheds[sp.pick]),
                        (RELOCK_CYCLES, sd),
                        &slow_dir,
                    )
                    .map(|lo| {
                        let cdev = corner_device(sp.pick, corner_sets[sp.pick][3]);
                        let judge = |dev: &Device| {
                            let t = tail(&d_tt, &lo.cycles, LOOP.m, dev);
                            let ss = share_stats(&d_tt, &lo.cycles, dev, TAIL_CYCLES);
                            (
                                t.within,
                                t.longest,
                                t.lock.is_some_and(|x| x.1 == 0),
                                ss.max_share,
                                ss.band_1st_fails,
                            )
                        };
                        let r = LiveFfCeilingResult {
                            spec: sp,
                            tau_est_ps: tau_est * 1e12,
                            tau_plant_ps: tau_ff * 1e12,
                            omega9_tau_est: w9_est,
                            delta_omega9_tau_sq: d_w9_sq,
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            corner: judge(&cdev),
                        };
                        eprintln!(
                            "  R3-LIVE [{:02}/{} {:.1}s {:.1}s] {:<24} | r={:>5.2}x est={:>7.2}ps w9t={:.5} | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={}) | COR=({:4}/1024 l={:4} ms={:.4} b1={})",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            sp.label,
                            sp.ratio,
                            r.tau_est_ps,
                            r.omega9_tau_est,
                            r.held,
                            r.tt.0,
                            r.tt.1,
                            r.tt.2,
                            r.tt.3,
                            r.tt.4,
                            r.corner.0,
                            r.corner.1,
                            r.corner.3,
                            r.corner.4,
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
