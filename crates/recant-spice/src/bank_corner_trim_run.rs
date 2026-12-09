//! Issue #1562 (Refs #586) Part 1 live `ngspice 45.2` `6,144`-cycle slow-loop
//! validation (`16` runs) closing Failure Mode 1:
//! - Fixed-`TT` resonator bank + controller-only `τ_est` (`FixedBankCtrlTt`) vs
//!   mismatched controller bank assumption (`FixedBankCtrlEst`) on `SS −40 °C`,
//! - 3-bit log-spaced `τ` LUT worst-case quantization edge (inside pass
//!   boundary) vs outside-cliff failure (`ratio = 0.45`, `−55%`) on `SS −40 °C`,
//! - Live `ngspice 45.2` runs on the `10 MHz SS −40 °C` model-outlier seed
//!   (`model453`, `drift -286 ppm`, `ff = +0.25`, `k = 1`) under baseline
//!   `GUARDED_070` (`on = 0.375`) vs `GUARDED_070_ON25` (`on = 0.25`) — confirming
//!   no live regression (the live plant does not reproduce the model outlier).
//!
//! **Modeling scope:** passive 1-rail BVD resonator bank loaded by linear series
//! `R–C` rail at corner `τ(cond)` (same plant as [`crate::bank_corner_relock_run`];
//! 16-cycle segments bypass the deck ledger).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor::share_stats;
use crate::bank_corner_margins::LABELS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RELOCK_CYCLES, TAIL_CYCLES, UNSEEN_SEEDS, bounding_cases, corner_device,
    model_seed, turned_law, unseen_seed,
};
use crate::bank_corner_relock_run::run_held_mismatched;
use crate::bank_corner_trim::{LogTauLut, SCHED_070_ON25, TrimArch};
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, GUARDED_070, Schedule, WEIGHTS_060, WEIGHTS_070};
use crate::bank_slow_run::{CASES, Case, Plant};
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// One live `ngspice 45.2` Part 1 slow-loop validation case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveTrimCase {
    /// Short descriptive label for reports/logs.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`] (`0`: `SS −40 °C`).
    pub corner_idx: usize,
    /// Bank vs controller architecture.
    pub arch: TrimArch,
    /// Fractional `tau_est / tau_plant` override (`None` = use 3-bit LUT quantized `tau_c`).
    pub tau_ratio: Option<f64>,
    /// Guarded schedule applied on this run.
    pub sched: Schedule,
    /// Disturbance case.
    pub case: Case,
    /// Feed-forward reading error (`±0.25`).
    pub ff_err: f64,
    /// Seed source: `Ok(unseen_seed_idx)` or `Err((model_set_name, k))`.
    pub seed_spec: Result<usize, (&'static str, usize)>,
}

/// One evaluated live `ngspice 45.2` Part 1 slow-loop result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveTrimResult {
    /// Input case specification.
    pub spec: LiveTrimCase,
    /// Actual `tau_est` fed to the controller, s.
    pub tau_est_s: f64,
    /// Actual `tau_plant` of the physical load, s.
    pub tau_plant_s: f64,
    /// First held cycle (`Looped::held`).
    pub held: Option<usize>,
    /// Judgment on frozen `TT` margins: `(within, longest, relock_ok, max_share, band_1st_fails)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Judgment on corner margins: `(within, longest, relock_ok, max_share, band_1st_fails)`.
    pub corner: (usize, usize, bool, f64, usize),
}

const SC0_BASE: Schedule = Schedule::Guarded(GUARDED_070, WEIGHTS_070);
const SC1_BASE: Schedule = Schedule::Guarded(GUARDED_060, WEIGHTS_060);

/// Build the 16-run Part 1 live `ngspice 45.2` (`6,144`-cycle) validation matrix on `SS −40 °C`:
/// - `0..3`: `10 MHz` `FixedBankCtrlTt` (`tau_est = tau_c`, `SCHED_070_ON25`), unseen `s15/s15/s17`
/// - `3..6`: `1 MHz` `FixedBankCtrlTt` (`tau_est = tau_c`, `GUARDED_060`), unseen `s15/s15/s17`
/// - `6..8`: `FixedBankCtrlEst` (`tau_est = tau_c`) on `10 MHz` and `1 MHz` (`−286 ppm +25% s15`)
/// - `8..11`: `10 MHz` `FixedBankCtrlTt` 3-bit LUT edge (`code 7`, `s15/s16`) + outside-cliff `0.45×` (`s15`)
/// - `11..14`: `1 MHz` `FixedBankCtrlTt` 3-bit LUT edge (`code 7`, `s15/s16`) + outside-cliff `0.45×` (`s15`)
/// - `14..16`: `10 MHz` `RetrimmedBank` outlier seed (`model453 −286 ppm +25% k=1`) baseline vs `ON25`
pub fn live_trim_matrix() -> Vec<LiveTrimCase> {
    let bc = bounding_cases();
    let mut v = Vec::with_capacity(16);
    for (pick, sc, tag) in [(0, SCHED_070_ON25, "10M"), (1, SC1_BASE, "1M")] {
        for (ci, sidx, lbl) in [
            (0, UNSEEN_SEEDS[0], "fixTT-trim"),
            (1, UNSEEN_SEEDS[0], "fixTT-d286p"),
            (2, UNSEEN_SEEDS[2], "fixTT-d286m"),
        ] {
            let label = match (pick, lbl) {
                (0, "fixTT-trim") => "10M-fixTT-trim",
                (0, "fixTT-d286p") => "10M-fixTT-d286p",
                (0, _) => "10M-fixTT-d286m",
                (_, "fixTT-trim") => "1M-fixTT-trim",
                (_, "fixTT-d286p") => "1M-fixTT-d286p",
                _ => "1M-fixTT-d286m",
            };
            let _ = tag;
            v.push(LiveTrimCase {
                label,
                pick,
                corner_idx: 0,
                arch: TrimArch::FixedBankCtrlTt,
                tau_ratio: Some(1.0),
                sched: sc,
                case: bc[ci].0,
                ff_err: bc[ci].1,
                seed_spec: Ok(sidx),
            });
        }
    }
    v.push(LiveTrimCase {
        label: "10M-fixTT-ctrlEst",
        pick: 0,
        corner_idx: 0,
        arch: TrimArch::FixedBankCtrlEst,
        tau_ratio: Some(1.0),
        sched: SCHED_070_ON25,
        case: bc[1].0,
        ff_err: bc[1].1,
        seed_spec: Ok(UNSEEN_SEEDS[0]),
    });
    v.push(LiveTrimCase {
        label: "1M-fixTT-ctrlEst",
        pick: 1,
        corner_idx: 0,
        arch: TrimArch::FixedBankCtrlEst,
        tau_ratio: Some(1.0),
        sched: SC1_BASE,
        case: bc[1].0,
        ff_err: bc[1].1,
        seed_spec: Ok(UNSEEN_SEEDS[0]),
    });
    for (pick, sc, l1, l2, l3) in [
        (
            0,
            SCHED_070_ON25,
            "10M-lut3b-s15",
            "10M-lut3b-s16",
            "10M-cliff45-s15",
        ),
        (
            1,
            SC1_BASE,
            "1M-lut3b-s15",
            "1M-lut3b-s16",
            "1M-cliff45-s15",
        ),
    ] {
        v.push(LiveTrimCase {
            label: l1,
            pick,
            corner_idx: 0,
            arch: TrimArch::FixedBankCtrlTt,
            tau_ratio: None,
            sched: sc,
            case: bc[1].0,
            ff_err: bc[1].1,
            seed_spec: Ok(UNSEEN_SEEDS[0]),
        });
        v.push(LiveTrimCase {
            label: l2,
            pick,
            corner_idx: 0,
            arch: TrimArch::FixedBankCtrlTt,
            tau_ratio: None,
            sched: sc,
            case: bc[2].0,
            ff_err: bc[2].1,
            seed_spec: Ok(UNSEEN_SEEDS[1]),
        });
        v.push(LiveTrimCase {
            label: l3,
            pick,
            corner_idx: 0,
            arch: TrimArch::FixedBankCtrlTt,
            tau_ratio: Some(0.45),
            sched: sc,
            case: bc[1].0,
            ff_err: bc[1].1,
            seed_spec: Ok(UNSEEN_SEEDS[0]),
        });
    }
    for (label, sched) in [
        ("10M-outlier-base", SC0_BASE),
        ("10M-outlier-on25", SCHED_070_ON25),
    ] {
        v.push(LiveTrimCase {
            label,
            pick: 0,
            corner_idx: 0,
            arch: TrimArch::RetrimmedBank,
            tau_ratio: Some(1.0),
            sched,
            case: CASES[2],
            ff_err: 0.25,
            seed_spec: Err(("model453", 1)),
        });
    }
    v
}

/// Run or replay Part 1 live `ngspice 45.2` `6,144`-cycle slow-loop validation
/// cases against `root/bank-slow`.
pub fn run_live_trim_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    specs: &[LiveTrimCase],
    workers: usize,
) -> Result<Vec<LiveTrimResult>, String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&slow_dir).map_err(|e| format!("{}: {e}", slow_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let benches: Vec<crate::s2lal_sweep::Bench> = EXTREME_CORNERS
        .iter()
        .map(|&c| vf::bench(&tools, &mut cache, Flavor::Sram, c))
        .collect::<Result<_, _>>()?;
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let timings = [bc::timing(&px::PICKS[0]), bc::timing(&px::PICKS[1])];
    let t0 = Instant::now();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<LiveTrimResult, String>>>> =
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
                    let cond = EXTREME_CORNERS[sp.corner_idx];
                    let b = &benches[sp.corner_idx];
                    let tau_tt = taus[sp.pick][0].tau_s;
                    let tau_plant = taus[sp.pick][sp.corner_idx + 1].tau_s;
                    let tau_est = match sp.tau_ratio {
                        Some(r) => tau_plant * r,
                        None => {
                            let lut = LogTauLut::new(3, taus[sp.pick][4].tau_s, taus[sp.pick][1].tau_s);
                            lut.quantize(tau_plant).1
                        }
                    };
                    let (d_ctrl, d_plant) = sp.arch.designs(sp.pick, tau_tt, tau_est);
                    let l = turned_law(sp.ff_err);
                    let sd = match sp.seed_spec {
                        Ok(k) => unseen_seed(&sp.case, &LOOP, &l, k),
                        Err((set_name, k)) => model_seed(set_name, sp.case.name, k),
                    };
                    let plant = Plant {
                        tools: b.tools(),
                        temp: cond.temp,
                        design: &d_plant,
                        timing: &timings[sp.pick],
                        ph: bc::PHASE,
                        tau: tau_plant,
                    };
                    let res = run_held_mismatched(
                        (&d_ctrl, tau_est),
                        &plant,
                        &sp.case,
                        (&LOOP, &l, &sp.sched),
                        (RELOCK_CYCLES, sd),
                        &slow_dir,
                    )
                    .map(|lo| {
                        let cdev = corner_device(sp.pick, corner_sets[sp.pick][sp.corner_idx]);
                        let judge = |dev: &Device| {
                            let t = tail(&d_plant, &lo.cycles, LOOP.m, dev);
                            let ss = share_stats(&d_plant, &lo.cycles, dev, TAIL_CYCLES);
                            (
                                t.within,
                                t.longest,
                                t.lock.is_some_and(|x| x.1 == 0),
                                ss.max_share,
                                ss.band_1st_fails,
                            )
                        };
                        let r = LiveTrimResult {
                            spec: sp,
                            tau_est_s: tau_est,
                            tau_plant_s: tau_plant,
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            corner: judge(&cdev),
                        };
                        eprintln!(
                            "  P1-LIVE [{:02}/{} {:.1}s {:.1}s] {:<17} | {} {} {:>5.1}C {:<15} est={:7.2}ps ({:+6.2}%) | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={:4}) | COR=({:4}/1024 l={:4} ms={:.4})",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            sp.label,
                            LABELS[sp.pick],
                            cond.corner,
                            cond.temp,
                            sp.arch.tag(),
                            tau_est * 1e12,
                            100.0 * (tau_est / tau_plant - 1.0),
                            r.held,
                            r.tt.0,
                            r.tt.1,
                            r.tt.2,
                            r.tt.3,
                            r.tt.4,
                            r.corner.0,
                            r.corner.1,
                            r.corner.3,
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
