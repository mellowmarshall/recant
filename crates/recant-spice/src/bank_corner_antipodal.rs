//! Issue #1731 (Refs #586) Part 1: Antipodal differential odd-harmonic strobing
//! (`0.5 * (v(θ) − v(θ + π))`) paired with an 8-point full-cycle mean DC
//! comparator (`(1/8) Σ_j v(θ_j)`), closing `#1625`'s single-ended `k = 2, 4, 6`
//! even-ripple slow-loop collapse and lifting `CORNER_EVEN_POLICY` (`0/7 -> 7/7`
//! admissible while keeping `#663`'s `FROZEN_EVEN_BUDGET = [0.50, 0.45]×` intact).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank::{C_REF, Cx};
use crate::bank_anchor::share_stats;
use crate::bank_corner_even_policy::{
    CORNER_EVEN_POLICY, CornerEvenEvidence, CornerEvenVerdict, check_corner_even_admissible,
    ripple_track_max_err, run_held_with_even_mode, scale_phasors,
};
use crate::bank_corner_even_signoff_pins::{PINNED_MULTISEED_EVENS, pinned_worst_even_cx};
use crate::bank_corner_even_slow_run::{EvenRippleModelRow, LiveEvenSlowCase, LiveEvenSlowResult};
use crate::bank_corner_hot::{LOOP_SIG05, SCHED_070_HOT};
use crate::bank_corner_margins::LABELS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, corner_device,
    design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_signoff_model::sweep_model_sets_even_mode;
use crate::bank_corner_trim::SCHED_070_ON25;
use crate::bank_cosim as bc;
use crate::bank_even::EVENS;
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::{ROTATIONS, SLOW, STROBES, Slow, StrobeMode, strobe};
use crate::bank_slow_cost::{COST, Cost};
use crate::bank_slow_run::Plant;
use crate::lal2_prefix as px;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// Numerical contrast between 2-point antipodal sum `0.5 * (v(θ) + v(θ + π))`
/// (which leaves `k = 2, 4, 6` uncancelled and biases a 1-bit DC comparator by
/// the skewed ripple median) and the 8-point full-cycle mean `(1/8) Σ_j v(θ_j)`
/// (which cancels `k ∈ {1, 2, 3, 4, 5, 6, 7, 9}` to `< 1e-15 V`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DcRectContrast {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index (`0`: `SS -40 °C`, `3`: `FF 125 °C`).
    pub corner_idx: usize,
    /// Median across `32` strobe slots of antipodal-sum bias at `1×` ripple, mV.
    pub sum_median_1x_mv: f64,
    /// Median across `32` strobe slots of antipodal-sum bias at `2×` ripple, mV.
    pub sum_median_2x_mv: f64,
    /// `[min, max]` antipodal-sum bias across `32` strobe slots at `1×` ripple, mV.
    pub sum_minmax_1x_mv: (f64, f64),
    /// RMS antipodal-sum bias across `32` strobe slots at `1×` ripple, mV.
    pub sum_rms_1x_mv: f64,
    /// Max absolute residual `|(1/8) Σ_{j=0..7} v(θ_{r,j}) − V_dd/2|` at `1×` ripple, V.
    pub mean8_max_err_1x_v: f64,
    /// Max absolute residual `|(1/8) Σ_{j=0..7} v(θ_{r,j}) − V_dd/2|` at `2×` ripple, V.
    pub mean8_max_err_2x_v: f64,
}

/// Evaluate [`DcRectContrast`] on the `4` pinned worst-rail corner even vectors
/// (`[10M SS -40, 10M FF 125, 1M SS -40, 1M FF 125]`).
pub fn measure_dc_rectification_contrast(
    taus: &[[CornerTau; 5]; 2],
    worst_evens: &[[[Cx; 3]; 2]; 2],
) -> [DcRectContrast; 4] {
    let specs = [(0, 0, 0), (0, 1, 3), (1, 0, 0), (1, 1, 3)];
    std::array::from_fn(|idx| {
        let (pick, slot, ci) = specs[idx];
        let d = design_for_tau(pick, taus[pick][0].tau_s);
        let v_dc = 0.5 * d.pick.vdd;
        let ev1 = worst_evens[pick][slot];
        let eval_ev = |th: f64, sc: f64| -> f64 {
            EVENS
                .iter()
                .zip(ev1)
                .map(|(&k, x)| (x.scale(sc) * Cx::polar(1.0, k as f64 * th)).re)
                .sum()
        };
        let mut biases_1x = Vec::with_capacity(ROTATIONS * STROBES);
        let mut biases_2x = Vec::with_capacity(ROTATIONS * STROBES);
        let (mut m8_1x, mut m8_2x) = (0.0f64, 0.0f64);
        for r in 0..ROTATIONS {
            let (mut s1, mut s2) = (0.0, 0.0);
            for j in 0..STROBES {
                let ja = (j + STROBES / 2) % STROBES;
                let (th, tha) = (strobe(r, j), strobe(r, ja));
                let v1 = d.target_at(th) + eval_ev(th, 1.0);
                let v1a = d.target_at(tha) + eval_ev(tha, 1.0);
                let v2 = d.target_at(th) + eval_ev(th, 2.0);
                let v2a = d.target_at(tha) + eval_ev(tha, 2.0);
                biases_1x.push(0.5 * (v1 + v1a) - v_dc);
                biases_2x.push(0.5 * (v2 + v2a) - v_dc);
                s1 += v1;
                s2 += v2;
            }
            m8_1x = m8_1x.max((s1 / STROBES as f64 - v_dc).abs());
            m8_2x = m8_2x.max((s2 / STROBES as f64 - v_dc).abs());
        }
        biases_1x.sort_by(f64::total_cmp);
        biases_2x.sort_by(f64::total_cmp);
        let med = |v: &[f64]| 0.5 * (v[v.len() / 2 - 1] + v[v.len() / 2]);
        let rms = (biases_1x.iter().map(|x| x * x).sum::<f64>() / biases_1x.len() as f64).sqrt();
        DcRectContrast {
            pick,
            corner_idx: ci,
            sum_median_1x_mv: med(&biases_1x) * 1e3,
            sum_median_2x_mv: med(&biases_2x) * 1e3,
            sum_minmax_1x_mv: (biases_1x[0] * 1e3, biases_1x[biases_1x.len() - 1] * 1e3),
            sum_rms_1x_mv: rms * 1e3,
            mean8_max_err_1x_v: m8_1x,
            mean8_max_err_2x_v: m8_2x,
        }
    })
}

/// `bank_slow_cost` energy and `Δη` comparison of [`StrobeMode::Antipodal`]
/// (`8` odd comparators + `1` `2×`-area 8-point-mean DC comparator = `10`
/// unit-shot equivalents, `+25%` comparator energy) vs [`StrobeMode::SingleEnded`]
/// (`8` shots) at comparator noise `sigma_v` (`1.0` or `0.5 mV`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AntipodalEnergyRow {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Comparator input noise σ, V (`1.0e-3` or `0.5e-3`).
    pub sigma_v: f64,
    /// Per-rail `C_T V_dd²` energy basis, pJ.
    pub ct_v2_pj: f64,
    /// `SingleEnded` total loop energy `(lo, hi)`, fJ/cycle/rail.
    pub se_total_fj: (f64, f64),
    /// `Antipodal` total loop energy `(lo, hi)`, fJ/cycle/rail.
    pub ap_total_fj: (f64, f64),
    /// Incremental comparator energy `E_ap − E_se` `(lo, hi)`, fJ/cycle/rail.
    pub delta_comp_fj: (f64, f64),
    /// Incremental efficiency delta `-(E_ap − E_se) / C_T V_dd²` `(lo, hi)`.
    pub delta_eta_mode: (f64, f64),
    /// Total efficiency delta vs baseline `(SingleEnded, σ=1 mV)` `(lo, hi)`.
    pub delta_eta_vs_base: (f64, f64),
}

/// Compute [`AntipodalEnergyRow`] across `[10M σ=1mV, 10M σ=0.5mV, 1M σ=1mV, 1M σ=0.5mV]`.
pub fn antipodal_energy_trades(taus: &[[CornerTau; 5]; 2]) -> [AntipodalEnergyRow; 4] {
    let specs = [(0, 1.0e-3), (0, 0.5e-3), (1, 1.0e-3), (1, 0.5e-3)];
    std::array::from_fn(|i| {
        let (pick, sigma_v) = specs[i];
        let d = design_for_tau(pick, taus[pick][0].tau_s);
        let ct_v2 = (d.c0() + C_REF) * d.pick.vdd * d.pick.vdd;
        let base = COST.per_cycle_mode(&LOOP, StrobeMode::SingleEnded);
        let scale = (SLOW.noise / sigma_v).powi(2);
        let cost = Cost {
            comparison: (COST.comparison.0 * scale, COST.comparison.1 * scale),
            ..COST
        };
        let sl = Slow {
            noise: sigma_v,
            ..LOOP
        };
        let se = cost.per_cycle_mode(&sl, StrobeMode::SingleEnded);
        let ap = cost.per_cycle_mode(&sl, StrobeMode::Antipodal);
        AntipodalEnergyRow {
            pick,
            sigma_v,
            ct_v2_pj: ct_v2 * 1e12,
            se_total_fj: (se.0 * 1e15, se.1 * 1e15),
            ap_total_fj: (ap.0 * 1e15, ap.1 * 1e15),
            delta_comp_fj: ((ap.0 - se.0) * 1e15, (ap.1 - se.1) * 1e15),
            delta_eta_mode: (-(ap.0 - se.0) / ct_v2, -(ap.1 - se.1) / ct_v2),
            delta_eta_vs_base: (-(ap.0 - base.0) / ct_v2, -(ap.1 - base.1) / ct_v2),
        }
    })
}

/// Run deterministic `150`-run [`StrobeMode::Antipodal`] slow-loop even-ripple
/// sweeps (`0×, 1×, 2×`) across `[10M SS -40, 10M FF 125, 1M SS -40, 1M FF 125]`.
pub fn run_antipodal_even_model_sweeps(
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
        let (mut tt_s, mut cor_s) = (Vec::with_capacity(3), Vec::with_capacity(3));
        for &sc_fac in &[0.0, 1.0, 2.0] {
            let ev = (sc_fac > 0.0).then(|| scale_phasors(ev1, sc_fac));
            let (ts, cs) = sweep_model_sets_even_mode(
                (&d_tt, tau_c),
                (&d_tt, tau_c),
                (&slow, &sched),
                (&tt_devs[pick], &cdev),
                ev,
                StrobeMode::Antipodal,
                &MODEL_SETS,
                workers,
            );
            tt_s.push(ts);
            cor_s.push(cs);
        }
        eprintln!(
            "  R1-MOD-AP {} | {} {:>5.1}C | TT 0x/1x/2x=({}/{}/{} l={}/{}/{} ms={:.4}/{:.4}/{:.4} b1={}/{}/{}) | COR 0x/1x/2x=({}/{}/{} l={}/{}/{} ms={:.4}/{:.4}/{:.4})",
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

/// Compare `TT 25 °C` (`0×` even ripple) `150`-run hold under `SingleEnded` vs
/// `Antipodal` on both picks (`(single_ended, antipodal)`).
pub fn run_antipodal_tt_regression(
    taus: &[[CornerTau; 5]; 2],
    workers: usize,
) -> [(RelockSummary, RelockSummary); 2] {
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let scheds = [SCHED_070_ON25, Schedule::Guarded(GUARDED_060, WEIGHTS_060)];
    std::array::from_fn(|pick| {
        let tau_tt = taus[pick][0].tau_s;
        let d_tt = design_for_tau(pick, tau_tt);
        let se = sweep_model_sets_even_mode(
            (&d_tt, tau_tt),
            (&d_tt, tau_tt),
            (&LOOP, &scheds[pick]),
            (&tt_devs[pick], &tt_devs[pick]),
            None,
            StrobeMode::SingleEnded,
            &MODEL_SETS,
            workers,
        )
        .0;
        let ap = sweep_model_sets_even_mode(
            (&d_tt, tau_tt),
            (&d_tt, tau_tt),
            (&LOOP, &scheds[pick]),
            (&tt_devs[pick], &tt_devs[pick]),
            None,
            StrobeMode::Antipodal,
            &MODEL_SETS,
            workers,
        )
        .0;
        eprintln!(
            "  R1-TT-REG {} | SE=({}/150 l={} ms={:.4} b1={}) | AP=({}/150 l={} ms={:.4} b1={})",
            LABELS[pick],
            se.hold_ok,
            se.longest_out,
            se.max_share,
            se.band_1st_fails,
            ap.hold_ok,
            ap.longest_out,
            ap.max_share,
            ap.band_1st_fails,
        );
        (se, ap)
    })
}

/// Run or replay the `6` live `ngspice 45.2` `6,144`-cycle slow-loop even-ripple
/// runs (`live_even_slow_matrix()`) under [`StrobeMode::Antipodal`].
pub fn run_live_even_slow_antipodal(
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
                    let res = run_held_with_even_mode(
                        (&d_tt, tau_c),
                        &plant,
                        &sp.case,
                        (&sp.slow, &l, &sp.sched),
                        (RELOCK_CYCLES, sd),
                        Some(target_v),
                        StrobeMode::Antipodal,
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
                        let tail_max_band =
                            tail_slice.iter().map(|y| y.band).fold(0.0, f64::max);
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
                            "  R1-LIVE-AP [{:02}/{} {:.1}s {:.1}s] {:<15} | tail_trk={:.4e} full_trk={:.4e} | band={:.5} | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={}) | COR=({:4}/1024 l={:4} ms={:.4} b1={})",
                            i + 1,
                            specs.len(),
                            tr0.elapsed().as_secs_f64(),
                            t0.elapsed().as_secs_f64(),
                            sp.label,
                            r.tail_track_err.into_iter().fold(0.0f64, f64::max),
                            r.track_err.into_iter().fold(0.0f64, f64::max),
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

/// Evaluate [`CORNER_EVEN_POLICY`] across all `7` breaching vectors from
/// [`PINNED_MULTISEED_EVENS`] using [`StrobeMode::Antipodal`] slow-loop evidence.
///
/// Uses the same conservative bounding-corner proxy as `#1625`: cold vectors
/// (`ci ∈ {0, 2}`, `SS/FF -40 °C`) pair with bounding cold `SS -40 °C` trimmed
/// `Code(169)` slow-loop ripple (`bound_ci = 0`), while hot vectors (`ci ∈ {1, 3}`,
/// `SS/FF 125 °C`, including leaky `Code(0)`) pair with bounding hot `FF 125 °C`
/// trimmed `Code(169)` slow-loop ripple (`bound_ci = 3`), paired with the pick-max
/// `1×` live `Antipodal` steady-tail ripple tracking error.
pub fn evaluate_antipodal_policy(
    mod_rows: &[EvenRippleModelRow],
    live: &[LiveEvenSlowResult],
) -> [CornerEvenVerdict; 7] {
    std::array::from_fn(|idx| {
        let m = PINNED_MULTISEED_EVENS[idx];
        let (pick, ci, each_lo, sh_lo) = (m.0, m.1, m.6, m.7);
        // Each seed's pinned `lo` bounds `hi >= lo`, preserving exact `worst_g_rel`.
        let block_seeds: [(bool, [[f64; 2]; 2]); 3] =
            std::array::from_fn(|s| (true, [[each_lo[s], each_lo[s]], [sh_lo[s], sh_lo[s]]]));
        let bound_ci = if ci.is_multiple_of(2) { 0 } else { 3 };
        let mr = mod_rows
            .iter()
            .find(|r| r.pick == pick && r.corner_idx == bound_ci)
            .expect("bounding-corner antipodal model row");
        let max_trk = live
            .iter()
            .filter(|r| r.spec.pick == pick && (r.spec.scale - 1.0).abs() < 1e-9)
            .flat_map(|r| r.tail_track_err)
            .fold(0.0f64, f64::max);
        check_corner_even_admissible(
            &CORNER_EVEN_POLICY,
            &CornerEvenEvidence {
                block_seeds: &block_seeds,
                slow_hold_0x: mr.tt[0].hold_ok,
                slow_hold_1x: mr.tt[1].hold_ok,
                slow_b1_1x: mr.tt[1].band_1st_fails,
                live_ripple_track_err: max_trk,
            },
        )
    })
}

/// Convenience helper returning pinned worst-rail even phasors `[pick][0=SS-40, 1=FF125]`.
pub fn worst_even_phasors_pinned() -> [[[Cx; 3]; 2]; 2] {
    pinned_worst_even_cx()
}
