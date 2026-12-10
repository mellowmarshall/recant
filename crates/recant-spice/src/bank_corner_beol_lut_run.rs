//! Issue #1601 (Refs #586) Part 2.3: Live `ngspice 45.2` `6,144`-cycle
//! BEOL-extreme `τ` LUT validation (`9` runs across `1 MHz FF 125 °C` BEOL-low,
//! `1 MHz SS -40 °C` BEOL-high, and `10 MHz` BEOL extremes).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor::share_stats;
use crate::bank_corner_beol_lut::{BeolState, LutSpec};
use crate::bank_corner_evens::CornerCStageRow;
use crate::bank_corner_margins::LABELS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RELOCK_CYCLES, TAIL_CYCLES, UNSEEN_SEEDS, corner_device, design_for_tau,
    turned_law, unseen_seed,
};
use crate::bank_corner_relock_run::run_held_mismatched;
use crate::bank_corner_trim::SCHED_070_ON25;
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow_run::{CASES, Case, Plant};
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// One live `ngspice 45.2` `6,144`-cycle BEOL-extreme LUT validation case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveBeolCase {
    /// Short descriptive label.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index (`0`: `SS -40 °C`, `3`: `FF 125 °C`).
    pub corner_idx: usize,
    /// BEOL spread state.
    pub beol: BeolState,
    /// On-chip LUT candidate.
    pub lut: LutSpec,
    /// Disturbance case.
    pub case: Case,
    /// Feed-forward error.
    pub ff_err: f64,
    /// Unseen seed index (`15` or `16`).
    pub seed_idx: usize,
}

/// Evaluated live `ngspice 45.2` BEOL-extreme validation result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveBeolResult {
    /// Input specification.
    pub spec: LiveBeolCase,
    /// Selected LUT code.
    pub code: usize,
    /// Controller `tau_est`, ps.
    pub tau_est_ps: f64,
    /// Physical plant `tau_plant`, ps.
    pub tau_plant_ps: f64,
    /// Fractional error `100 * (tau_est / tau_plant - 1)`, `%`.
    pub rel_err_pct: f64,
    /// First held cycle.
    pub held: Option<usize>,
    /// Frozen `TT` judgment `(within, longest, relock_ok, max_share, b1)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Corner judgment `(within, longest, relock_ok, max_share, b1)`.
    pub corner: (usize, usize, bool, f64, usize),
}

/// Build the `9`-run Part 2 live `ngspice 45.2` `6,144`-cycle BEOL-extreme matrix:
/// - `0..4`: `1 MHz FF 125 °C` BEOL-low (`0.8994 fF`): `#1550`-3b (`s15`), `C_nom`-3b (`s15, s16`), `C_nom`-4b (`s15`)
/// - `4..7`: `1 MHz SS -40 °C` BEOL-high (`1.0923 fF`): `C_nom`-3b (`s15, s16`), `C_nom`-4b (`s15`)
/// - `7..9`: `10 MHz` BEOL extremes (`SS -40 °C` BEOL-high, `FF 125 °C` BEOL-low on `C_nom`-3b)
pub fn live_beol_matrix() -> Vec<LiveBeolCase> {
    let mk = |label, pick, corner_idx, beol, lut, ff_err, seed_idx| LiveBeolCase {
        label,
        pick,
        corner_idx,
        beol,
        lut,
        case: CASES[2],
        ff_err,
        seed_idx,
    };
    vec![
        mk(
            "1M-FF125-lo-1550-3b-s15",
            1,
            3,
            BeolState::Lo,
            LutSpec::Legacy1550_3b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
        mk(
            "1M-FF125-lo-cnom-3b-s15",
            1,
            3,
            BeolState::Lo,
            LutSpec::Cnom3b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
        mk(
            "1M-FF125-lo-cnom-3b-s16",
            1,
            3,
            BeolState::Lo,
            LutSpec::Cnom3b,
            -0.25,
            UNSEEN_SEEDS[1],
        ),
        mk(
            "1M-FF125-lo-cnom-4b-s15",
            1,
            3,
            BeolState::Lo,
            LutSpec::Cnom4b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
        mk(
            "1M-SS40-hi-cnom-3b-s15",
            1,
            0,
            BeolState::Hi,
            LutSpec::Cnom3b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
        mk(
            "1M-SS40-hi-cnom-3b-s16",
            1,
            0,
            BeolState::Hi,
            LutSpec::Cnom3b,
            -0.25,
            UNSEEN_SEEDS[1],
        ),
        mk(
            "1M-SS40-hi-cnom-4b-s15",
            1,
            0,
            BeolState::Hi,
            LutSpec::Cnom4b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
        mk(
            "10M-SS40-hi-cnom-3b-s15",
            0,
            0,
            BeolState::Hi,
            LutSpec::Cnom3b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
        mk(
            "10M-FF125-lo-cnom-3b-s15",
            0,
            3,
            BeolState::Lo,
            LutSpec::Cnom3b,
            0.25,
            UNSEEN_SEEDS[0],
        ),
    ]
}

/// Run or replay the `9` live `ngspice 45.2` `6,144`-cycle BEOL-extreme validation runs.
pub fn run_live_beol_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    cstage: &[[CornerCStageRow; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    specs: &[LiveBeolCase],
    workers: usize,
) -> Result<Vec<LiveBeolResult>, String> {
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
    let scheds = [SCHED_070_ON25, Schedule::Guarded(GUARDED_060, WEIGHTS_060)];
    let timings = [bc::timing(&px::PICKS[0]), bc::timing(&px::PICKS[1])];
    let t0 = Instant::now();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<LiveBeolResult, String>>>> =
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
                    let d_tt = design_for_tau(sp.pick, cstage[sp.pick][0].tau_real_ps * 1e-12);
                    let (code, tau_est) =
                        sp.lut.quantize_corner(sp.pick, sp.corner_idx, taus, cstage);
                    let tau_plant = taus[sp.pick][sp.corner_idx + 1].r_on_max_ohm
                        * sp.beol.c_stage_f(&cstage[sp.pick][sp.corner_idx + 1]);
                    let l = turned_law(sp.ff_err);
                    let sd = unseen_seed(&sp.case, &LOOP, &l, sp.seed_idx);
                    let plant = Plant {
                        tools: b.tools(),
                        temp: cond.temp,
                        design: &d_tt,
                        timing: &timings[sp.pick],
                        ph: bc::PHASE,
                        tau: tau_plant,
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
                        let cdev = corner_device(sp.pick, corner_sets[sp.pick][sp.corner_idx]);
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
                        let r = LiveBeolResult {
                            spec: sp,
                            code,
                            tau_est_ps: tau_est * 1e12,
                            tau_plant_ps: tau_plant * 1e12,
                            rel_err_pct: 100.0 * (tau_est / tau_plant - 1.0),
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            corner: judge(&cdev),
                        };
                        eprintln!(
                            "  S2-LIVE-BEOL [{:02}/{} {:.1}s {:.1}s] {:<24} | {} c{} est={:.2}ps plt={:.2}ps ({:+.2}%) | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={}) | COR=({:4}/1024 l={:4} ms={:.4})",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            sp.label,
                            LABELS[sp.pick],
                            r.code,
                            r.tau_est_ps,
                            r.tau_plant_ps,
                            r.rel_err_pct,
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
