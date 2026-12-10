//! Issue #1601 (Refs #586) Part 1.4: Slow-loop even-ripple immunity (`12 × 150`
//! deterministic model sweeps across `0×`, `1×`, `2×` worst-corner even ripple
//! + `6` live `ngspice 45.2` `6,144`-cycle runs via `segment_with_even`).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank::Cx;
use crate::bank_anchor::share_stats;
use crate::bank_corner_even_policy::{ripple_track_max_err, run_held_with_even, scale_phasors};
use crate::bank_corner_hot::{LOOP_SIG05, SCHED_070_HOT};
use crate::bank_corner_margins::LABELS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, UNSEEN_SEEDS,
    corner_device, design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_signoff_model::sweep_model_sets_even;
use crate::bank_corner_trim::SCHED_070_ON25;
use crate::bank_cosim as bc;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::Slow;
use crate::bank_slow_run::{CASES, Case, Plant};
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// One live `ngspice 45.2` `6,144`-cycle slow-loop even-ripple run specification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveEvenSlowCase {
    /// Short label.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index (`0`: `SS -40 °C`, `3`: `FF 125 °C`).
    pub corner_idx: usize,
    /// Even-ripple scale factor (`1.0` or `2.0`).
    pub scale: f64,
    /// Slow-loop settings.
    pub slow: Slow,
    /// Guarded schedule.
    pub sched: Schedule,
    /// Disturbance case.
    pub case: Case,
    /// Feed-forward error.
    pub ff_err: f64,
    /// Unseen seed index (`15..=17`).
    pub seed_idx: usize,
}

/// Evaluated live `ngspice 45.2` `6,144`-cycle slow-loop even-ripple result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveEvenSlowResult {
    /// Input specification.
    pub spec: LiveEvenSlowCase,
    /// Target injected even phasors `[V_2, V_4, V_6]`, V.
    pub target_v: [Cx; 3],
    /// Max relative error of extracted `Cycle.v[2,4,6]` over all `6,144` cycles
    /// (includes cycle-0 odd-harmonic acquisition transient DFT leakage).
    pub track_err: [f64; 3],
    /// Max relative error of extracted `Cycle.v[2,4,6]` over the `1,024`-cycle
    /// steady tail (`5120..6144`, where odd acquisition transient has decayed).
    pub tail_track_err: [f64; 3],
    /// First held cycle (`Looped::held`).
    pub held: Option<usize>,
    /// Judgment on frozen `TT` margins: `(within, longest, relock_ok, max_share, b1)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Judgment on corner margins: `(within, longest, relock_ok, max_share, b1)`.
    pub corner: (usize, usize, bool, f64, usize),
    /// Max `Cycle.band` over tail (`1,024` cycles), fraction of `Vdd`.
    pub tail_max_band: f64,
}

/// Model `150`-run slow-loop even-ripple sweep row (`0×`, `1×`, `2×`) for one `(pick, corner)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvenRippleModelRow {
    /// Pick index.
    pub pick: usize,
    /// Extreme corner index (`0`: `SS -40 °C`, `3`: `FF 125 °C`).
    pub corner_idx: usize,
    /// Scale factors `[0.0, 1.0, 2.0]` TT-margin `RelockSummary`.
    pub tt: [RelockSummary; 3],
    /// Scale factors `[0.0, 1.0, 2.0]` corner-margin `RelockSummary`.
    pub cor: [RelockSummary; 3],
}

/// Build the `6`-run live `ngspice 45.2` `6,144`-cycle slow-loop even-ripple validation matrix.
pub fn live_even_slow_matrix() -> Vec<LiveEvenSlowCase> {
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let mk = |label, pick, corner_idx, scale, slow, sched| LiveEvenSlowCase {
        label,
        pick,
        corner_idx,
        scale,
        slow,
        sched,
        case: CASES[2],
        ff_err: 0.25,
        seed_idx: UNSEEN_SEEDS[0],
    };
    vec![
        mk("10M-SS40-ev1x", 0, 0, 1.0, LOOP, SCHED_070_ON25),
        mk("10M-FF125-ev1x", 0, 3, 1.0, LOOP_SIG05, SCHED_070_HOT),
        mk("10M-FF125-ev2x", 0, 3, 2.0, LOOP_SIG05, SCHED_070_HOT),
        mk("1M-SS40-ev1x", 1, 0, 1.0, LOOP, sc1),
        mk("1M-FF125-ev1x", 1, 3, 1.0, LOOP, sc1),
        mk("1M-FF125-ev2x", 1, 3, 2.0, LOOP, sc1),
    ]
}

/// Run deterministic `150`-run slow-loop even-ripple sweeps (`0×`, `1×`, `2×`) across
/// `SS -40 °C` and `FF 125 °C` on both picks (`12 × 150` runs total).
pub fn run_even_ripple_model_sweeps(
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    worst_evens: &[[[Cx; 3]; 2]; 2],
    workers: usize,
) -> Vec<EvenRippleModelRow> {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let mut out = Vec::with_capacity(4);
    for (pick, ci_slot, ci, slow, sched) in [
        (0, 0, 0, LOOP, SCHED_070_ON25),
        (0, 1, 3, LOOP_SIG05, SCHED_070_HOT),
        (1, 0, 0, LOOP, sc1),
        (1, 1, 3, LOOP, sc1),
    ] {
        let d_tt = design_for_tau(pick, taus[pick][0].tau_s);
        let tau_c = taus[pick][ci + 1].tau_s;
        let cdev = corner_device(pick, corner_sets[pick][ci]);
        let ev1 = worst_evens[pick][ci_slot];
        let mut tt_s = Vec::with_capacity(3);
        let mut cor_s = Vec::with_capacity(3);
        for &sc_fac in &[0.0, 1.0, 2.0] {
            let ev = (sc_fac > 0.0).then(|| scale_phasors(ev1, sc_fac));
            let (ts, cs) = sweep_model_sets_even(
                (&d_tt, tau_c),
                (&d_tt, tau_c),
                (&slow, &sched),
                (&tt_devs[pick], &cdev),
                ev,
                &MODEL_SETS,
                workers,
            );
            tt_s.push(ts);
            cor_s.push(cs);
        }
        eprintln!(
            "  S1-MOD-EV {} | {} {:>5.1}C | TT 0x/1x/2x=({}/{}/{} l={}/{}/{} ms={:.4}/{:.4}/{:.4} b1={}/{}/{}) | COR 0x/1x/2x=({}/{}/{} l={}/{}/{} ms={:.4}/{:.4}/{:.4})",
            LABELS[pick],
            EXTREME_CORNERS[ci].corner,
            EXTREME_CORNERS[ci].temp,
            tt_s[0].hold_ok,
            tt_s[1].hold_ok,
            tt_s[2].hold_ok,
            tt_s[0].longest_out,
            tt_s[1].longest_out,
            tt_s[2].longest_out,
            tt_s[0].max_share,
            tt_s[1].max_share,
            tt_s[2].max_share,
            tt_s[0].band_1st_fails,
            tt_s[1].band_1st_fails,
            tt_s[2].band_1st_fails,
            cor_s[0].hold_ok,
            cor_s[1].hold_ok,
            cor_s[2].hold_ok,
            cor_s[0].longest_out,
            cor_s[1].longest_out,
            cor_s[2].longest_out,
            cor_s[0].max_share,
            cor_s[1].max_share,
            cor_s[2].max_share,
        );
        out.push(EvenRippleModelRow {
            pick,
            corner_idx: ci,
            tt: tt_s.try_into().unwrap(),
            cor: cor_s.try_into().unwrap(),
        });
    }
    out
}

/// Run or replay the `6` live `ngspice 45.2` `6,144`-cycle slow-loop even-ripple runs.
pub fn run_live_even_slow_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    worst_evens: &[[[Cx; 3]; 2]; 2],
    specs: &[LiveEvenSlowCase],
    workers: usize,
) -> Result<Vec<LiveEvenSlowResult>, String> {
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
    let out: Mutex<Vec<Option<Result<LiveEvenSlowResult, String>>>> =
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
                    let d_tt = design_for_tau(sp.pick, taus[sp.pick][0].tau_s);
                    let tau_c = taus[sp.pick][sp.corner_idx + 1].tau_s;
                    let ci_slot = usize::from(sp.corner_idx == 3);
                    let target_v = scale_phasors(worst_evens[sp.pick][ci_slot], sp.scale);
                    let l = turned_law(sp.ff_err);
                    let sd = unseen_seed(&sp.case, &LOOP, &l, sp.seed_idx);
                    let plant = Plant {
                        tools: b.tools(),
                        temp: cond.temp,
                        design: &d_tt,
                        timing: &timings[sp.pick],
                        ph: bc::PHASE,
                        tau: tau_c,
                    };
                    let res = run_held_with_even(
                        (&d_tt, tau_c),
                        &plant,
                        &sp.case,
                        (&sp.slow, &l, &sp.sched),
                        (RELOCK_CYCLES, sd),
                        Some(target_v),
                        &slow_dir,
                    )
                    .map(|lo| {
                        let track_err = ripple_track_max_err(&lo.cycles, target_v);
                        let tail_slice = &lo.cycles[lo.cycles.len().saturating_sub(TAIL_CYCLES)..];
                        let tail_track_err = ripple_track_max_err(tail_slice, target_v);
                        let cdev = corner_device(sp.pick, corner_sets[sp.pick][sp.corner_idx]);
                        let judge = |dev: &Device| {
                            let t = tail(&d_tt, &lo.cycles, sp.slow.m, dev);
                            let ss = share_stats(&d_tt, &lo.cycles, dev, TAIL_CYCLES);
                            (
                                t.within,
                                t.longest,
                                t.lock.is_some_and(|x| x.1 == 0),
                                ss.max_share,
                                ss.band_1st_fails,
                            )
                        };
                        let tail_max_band = tail_slice
                            .iter()
                            .map(|y| y.band)
                            .fold(0.0, f64::max);
                        let r = LiveEvenSlowResult {
                            spec: sp,
                            target_v,
                            track_err,
                            tail_track_err,
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            corner: judge(&cdev),
                            tail_max_band,
                        };
                        eprintln!(
                            "  S1-LIVE-EV [{:02}/{} {:.1}s {:.1}s] {:<15} | tail_trk=[{:.4e},{:.4e},{:.4e}] full_trk=[{:.4e},{:.4e},{:.4e}] | band={:.5} | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={}) | COR=({:4}/1024 l={:4} ms={:.4} b1={})",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            sp.label,
                            r.tail_track_err[0],
                            r.tail_track_err[1],
                            r.tail_track_err[2],
                            r.track_err[0],
                            r.track_err[1],
                            r.track_err[2],
                            r.tail_max_band,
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
