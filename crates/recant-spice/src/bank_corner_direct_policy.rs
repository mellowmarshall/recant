//! Issue #1826 (Refs #586) Part 3: Direct `7/7` zero-proxy `CORNER_EVEN_POLICY`
//! replacing `#1625`/`#1815`'s bounding-corner proxy (non-bounding on `10M SS
//! 125 °C Code(169)` and `1M FF -40 °C Code(169)`).
//!
//! Extracts exact worst-rail `[V_2, V_4, V_6]` complex phasors for the `5`
//! previously proxy-only breaching vectors via `4` cached `TrappedEnv::build`
//! runs (`after_waves = 0`), executes `5` live `ngspice 45.2` `6,144`-cycle
//! `Antipodal` `1×` runs at each vector's own corner `τ(cond)` and own phasors,
//! and evaluates direct `7/7` per-vector `CORNER_EVEN_POLICY` (pairing with
//! `#1815`'s `2` direct vectors) under BOTH ideal `Antipodal` and Part 1's
//! measured BSIM-CMG `FrontEndPerturb(C_h*)`.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank::Cx;
use crate::bank_anchor::share_stats;
use crate::bank_corner_antipodal_pins::PINNED_LIVE_ANTIPODAL_SLOW;
use crate::bank_corner_even_policy::{
    CORNER_EVEN_POLICY, CornerEvenEvidence, CornerEvenVerdict, check_corner_even_admissible,
    ripple_track_max_err, run_held_with_even_mode, worst_rail_even,
};
use crate::bank_corner_even_signoff_pins::{PINNED_MULTISEED_EVENS, pinned_worst_even_cx};
use crate::bank_corner_hot::{LOOP_SIG05, SCHED_070_HOT};
use crate::bank_corner_hot_signoff::true_k3_corner_sets;
use crate::bank_corner_real_trap::{EXTREME_CORNERS, resonant_prebias_ppm};
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, RelockSummary, TAIL_CYCLES, UNSEEN_SEEDS,
    corner_device, design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_signoff_model::sweep_model_sets_even_mode;
use crate::bank_corner_th::{CH_STAR_IDX, ThDeckResult};
use crate::bank_corner_th_sweep::sweep_model_sets_antipodal_frontend;
use crate::bank_cosim as bc;
use crate::bank_cosim_jobs::Ctx;
use crate::bank_margins::{self as ms, Device};
use crate::bank_one_mhz as om;
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::{Slow, StrobeMode};
use crate::bank_slow_run::{CASES, Plant};
use crate::bank_trap_cap::{self as tc, CapAct, CapCode};
use crate::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use crate::lal2_prefix as px;
use crate::ngspice_budget::{Ledger, recording};
use crate::s2lal_cache::Cache;
use crate::vdd_flavor as vf;

/// Canonical metadata for each of the `7` breaching vectors in [`PINNED_MULTISEED_EVENS`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectBreachSpec {
    /// Short descriptive label.
    pub label: &'static str,
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// `true` for leaky `Code(0)` on-resonance, `false` for trimmed `Code(169)`.
    pub leaky_code0: bool,
    /// Index into the `5` newly simulated live vectors (`None` for the `2` already direct in `#1815`).
    pub new_live_idx: Option<usize>,
    /// Mapped Part 1 T/H deck index (exact on `1M SS -40` & `1M FF 125`; conservative bounding hot/cold on the other `3` corners).
    pub th_deck_idx: usize,
}

const fn breach(
    label: &'static str,
    pick: usize,
    corner_idx: usize,
    leaky_code0: bool,
    new_live_idx: Option<usize>,
    th_deck_idx: usize,
) -> DirectBreachSpec {
    DirectBreachSpec {
        label,
        pick,
        corner_idx,
        leaky_code0,
        new_live_idx,
        th_deck_idx,
    }
}

/// All `7` breaching vectors in [`PINNED_MULTISEED_EVENS`] order (`2` direct in `#1815` + `5` newly direct here).
pub const DIRECT_BREACH_SPECS: [DirectBreachSpec; 7] = [
    breach("1M-SSm40-c169", 1, 0, false, None, 4),
    breach("10M-SS125-c169", 0, 1, false, Some(0), 2),
    breach("1M-SS125-c169", 1, 1, false, Some(1), 5),
    breach("1M-SS125-c0", 1, 1, true, Some(2), 5),
    breach("1M-FFm40-c169", 1, 2, false, Some(3), 4),
    breach("1M-FF125-c169", 1, 3, false, None, 5),
    breach("1M-FF125-c0", 1, 3, true, Some(4), 5),
];

/// Extracted exact worst-rail `[V_2, V_4, V_6]` volt phasors for one breaching vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectEvenVector {
    /// Vector index in [`DIRECT_BREACH_SPECS`] (`0..7`).
    pub vec_idx: usize,
    /// Worst-`|V_2|` rail index `0..8`.
    pub worst_rail: usize,
    /// Exact worst-rail `[V_2, V_4, V_6]` complex volt phasors, V.
    pub phasors: [Cx; 3],
}

/// Extract exact worst-rail `[V_2, V_4, V_6]` phasors for all `7` breaching
/// vectors (`2` pinned from `#1815` + `5` extracted from `4` cached `TrappedEnv`
/// runs at `after_waves = 0`).
pub fn extract_direct_even_vectors(
    root: &Path,
    ledger: &Ledger,
) -> Result<[DirectEvenVector; 7], String> {
    let (cosim, trap) = (root.join("bank-cosim"), root.join("bank-trap"));
    for d in [&cosim, &trap] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools = asap7::tools_dir();
    let tasks: [(usize, usize); 4] = [(0, 1), (1, 1), (1, 2), (1, 3)];
    type RailEv = (usize, [Cx; 3]);
    type EnvRow = (usize, [Cx; 3], Option<RailEv>);
    type EnvOut = Result<EnvRow, String>;
    let slots: Mutex<[Option<EnvOut>; 4]> = Mutex::new([None, None, None, None]);
    let t0 = Instant::now();
    std::thread::scope(|sc| {
        for (ti, &(pick, ci)) in tasks.iter().enumerate() {
            let (l, tools, cosim, trap, slots) = (ledger.clone(), &tools, &cosim, &trap, &slots);
            sc.spawn(recant_meter::carry(move || {
                let cond = EXTREME_CORNERS[ci];
                let vdd = px::PICKS[pick].vdd;
                let got = (|| -> EnvOut {
                    let mut plain = Ctx::new_at(tools, cosim, pick, cond)?;
                    (plain.after_waves, plain.steps_per_ramp, plain.threads) = (0, None, 2);
                    let sw = tco::measure_corner_switch(
                        plain.bench.tools(),
                        &plain.bench.setup.pair.nmos,
                        tc::CONTACT_OHM_FIN,
                        vdd,
                        cond.temp,
                        Some(trap),
                    )?
                    .sw;
                    let env = recording(&l, || {
                        TrappedEnv::build(&plain, cosim, om::CM, sw, &CORNER_SAFE_BANK, true)
                    })?;
                    let trim = tco::directional_trim(286.0, 0.25, tc::BIAS_12_PCT, tc::PREBIAS_PPM);
                    let code = tc::pick_code(&env.trapped, &CORNER_SAFE_BANK, &env.sw, 286.0, trim);
                    let pl = tc::drifted_plant(&env.trapped, 286.0, tc::PREBIAS_PPM);
                    let ev_trim =
                        env.model_evens(&pl, CapAct::new(&CORNER_SAFE_BANK, &env.sw, code));
                    let (r_t, v_t) = worst_rail_even(&ev_trim, vdd);
                    let leaky = if pick == 1 && (ci == 1 || ci == 3) {
                        let pre = resonant_prebias_ppm(
                            &env.trapped,
                            &CORNER_SAFE_BANK,
                            &env.sw,
                            CapCode::Code(0),
                        );
                        let pl0 = tc::drifted_plant(&env.trapped, 0.0, pre);
                        let ev0 = env.model_evens(
                            &pl0,
                            CapAct::new(&CORNER_SAFE_BANK, &env.sw, CapCode::Code(0)),
                        );
                        Some(worst_rail_even(&ev0, vdd))
                    } else {
                        None
                    };
                    Ok((r_t, v_t, leaky))
                })();
                slots.lock().unwrap()[ti] = Some(got);
            }));
        }
    });
    let res: Vec<EnvRow> = slots
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect::<Result<_, _>>()?;
    let pinned = pinned_worst_even_cx();
    // Cross-check extracted 1M FF 125 C Code(169) against #1815's pinned phasors.
    for q in 0..3 {
        let diff = (res[3].1[q] - pinned[1][1][q]).abs();
        if diff >= 2e-8 {
            return Err(format!("1M FF125 c169 phasor mismatch q={q}: {diff:e}"));
        }
    }
    let (l1_r, l1_v) = res[1].2.unwrap();
    let (l3_r, l3_v) = res[3].2.unwrap();
    let mk = |vec_idx, worst_rail, phasors| DirectEvenVector {
        vec_idx,
        worst_rail,
        phasors,
    };
    let out = [
        mk(0, 5, pinned[1][0]),
        mk(1, res[0].0, res[0].1),
        mk(2, res[1].0, res[1].1),
        mk(3, l1_r, l1_v),
        mk(4, res[2].0, res[2].1),
        mk(5, res[3].0, pinned[1][1]),
        mk(6, l3_r, l3_v),
    ];
    for v in &out {
        let sp = DIRECT_BREACH_SPECS[v.vec_idx];
        let p = v.phasors;
        eprintln!(
            "  P3-VEC [{:.1}s] {:<14} r{} |V|=[{:.3},{:.3},{:.3}]mV | V=[({:+.6e},{:+.6e}),({:+.6e},{:+.6e}),({:+.6e},{:+.6e})]",
            t0.elapsed().as_secs_f64(),
            sp.label,
            v.worst_rail,
            p[0].abs() * 1e3,
            p[1].abs() * 1e3,
            p[2].abs() * 1e3,
            p[0].re,
            p[0].im,
            p[1].re,
            p[1].im,
            p[2].re,
            p[2].im,
        );
    }
    Ok(out)
}

/// Live `ngspice 45.2` `6,144`-cycle `Antipodal` `1×` result for one of the `5`
/// previously proxy-only breaching vectors at its own corner `τ(cond)` and phasors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectLiveEvenResult {
    /// Vector index in [`DIRECT_BREACH_SPECS`] (`1, 2, 3, 4, or 6`).
    pub vec_idx: usize,
    /// First held cycle.
    pub held: Option<usize>,
    /// Max steady-tail `k = 2, 4, 6` relative tracking error (`5120..6144`).
    pub tail_track_err_max: f64,
    /// Max full-run `k = 2, 4, 6` relative tracking error (`0..6144`).
    pub full_track_err_max: f64,
    /// Max `Cycle.band` over steady tail (`1,024` cycles), fraction of `V_dd`.
    pub tail_max_band: f64,
    /// Frozen `TT` margins `(within, longest, rel, max_share, b1)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Corner margins `(within, longest, rel, max_share, b1)`.
    pub cor: (usize, usize, bool, f64, usize),
}

fn loop_sched_for(pick: usize, ci: usize) -> (Slow, Schedule) {
    if pick == 0 && (ci == 1 || ci == 3) {
        (LOOP_SIG05, SCHED_070_HOT)
    } else if pick == 0 {
        (LOOP, crate::bank_corner_trim::SCHED_070_ON25)
    } else {
        (LOOP, Schedule::Guarded(GUARDED_060, WEIGHTS_060))
    }
}

/// Run or replay all `5` live `ngspice 45.2` `6,144`-cycle `Antipodal` `1×`
/// slow-loop runs for the previously proxy-only breaching vectors (`idx = 1, 2, 3, 4, 6`).
pub fn run_direct_5_live_even_slow(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    vecs: &[DirectEvenVector; 7],
    workers: usize,
) -> Result<[DirectLiveEvenResult; 5], String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    for d in [&cosim, &slow_dir] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let benches: Vec<crate::s2lal_sweep::Bench> = EXTREME_CORNERS
        .iter()
        .map(|&c| vf::bench(&tools, &mut cache, Flavor::Sram, c))
        .collect::<Result<_, _>>()?;
    let true_sets = true_k3_corner_sets();
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let timings = [bc::timing(&px::PICKS[0]), bc::timing(&px::PICKS[1])];
    let indices: [usize; 5] = [1, 2, 3, 4, 6];
    let (t0, next) = (Instant::now(), AtomicUsize::new(0));
    type LiveOut = Result<(DirectLiveEvenResult, f64), String>;
    let out: Mutex<Vec<Option<LiveOut>>> = Mutex::new((0..5).map(|_| None).collect());

    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let slot = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&vi) = indices.get(slot) else { break };
                    let (tr0, sp, v) = (Instant::now(), DIRECT_BREACH_SPECS[vi], vecs[vi]);
                    let (cond, b) = (EXTREME_CORNERS[sp.corner_idx], &benches[sp.corner_idx]);
                    let d_tt = design_for_tau(sp.pick, taus[sp.pick][0].tau_s);
                    let tau_c = taus[sp.pick][sp.corner_idx + 1].tau_s;
                    let (slow, sched) = loop_sched_for(sp.pick, sp.corner_idx);
                    let l = turned_law(0.25);
                    let sd = unseen_seed(&CASES[2], &LOOP, &l, UNSEEN_SEEDS[0]);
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
                        &CASES[2],
                        (&slow, &l, &sched),
                        (RELOCK_CYCLES, sd),
                        Some(v.phasors),
                        StrobeMode::Antipodal,
                        &slow_dir,
                    )
                    .map(|lo| {
                        let tail_sl = &lo.cycles[lo.cycles.len().saturating_sub(TAIL_CYCLES)..];
                        let tail_trk = ripple_track_max_err(tail_sl, v.phasors)
                            .into_iter()
                            .fold(0.0f64, f64::max);
                        let full_trk = ripple_track_max_err(&lo.cycles, v.phasors)
                            .into_iter()
                            .fold(0.0f64, f64::max);
                        let band = tail_sl.iter().map(|y| y.band).fold(0.0f64, f64::max);
                        let cdev = corner_device(sp.pick, true_sets[sp.pick][sp.corner_idx]);
                        let judge = |dev: &Device| {
                            let (t, ss) = (
                                tail(&d_tt, &lo.cycles, slow.m, dev),
                                share_stats(&d_tt, &lo.cycles, dev, TAIL_CYCLES),
                            );
                            (
                                t.within,
                                t.longest,
                                t.lock.is_some_and(|x| x.1 == 0),
                                ss.max_share,
                                ss.band_1st_fails,
                            )
                        };
                        let r = DirectLiveEvenResult {
                            vec_idx: vi,
                            held: lo.held,
                            tail_track_err_max: tail_trk,
                            full_track_err_max: full_trk,
                            tail_max_band: band,
                            tt: judge(&tt_devs[sp.pick]),
                            cor: judge(&cdev),
                        };
                        (r, tr0.elapsed().as_secs_f64())
                    });
                    out.lock().unwrap()[slot] = Some(res);
                }
            }));
        }
    });
    let tot = t0.elapsed().as_secs_f64();
    let pairs: Vec<(DirectLiveEvenResult, f64)> = out
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect::<Result<_, _>>()?;
    let mut vec = Vec::with_capacity(5);
    for (slot, (r, dt)) in pairs.into_iter().enumerate() {
        let sp = DIRECT_BREACH_SPECS[r.vec_idx];
        eprintln!(
            "  P3-LIVE [{:02}/5 {dt:.1}s {tot:.1}s] {:<14} | tail_trk={:.4e} full_trk={:.4e} | band={:.5} | held={:?} | TT=({:4}/1024 l={:4} rel={:<5} ms={:.4} b1={}) | COR=({:4}/1024 l={:4} ms={:.4} b1={})",
            slot + 1,
            sp.label,
            r.tail_track_err_max,
            r.full_track_err_max,
            r.tail_max_band,
            r.held,
            r.tt.0,
            r.tt.1,
            r.tt.2,
            r.tt.3,
            r.tt.4,
            r.cor.0,
            r.cor.1,
            r.cor.3,
            r.cor.4,
        );
        vec.push(r);
    }
    Ok(vec.try_into().unwrap())
}

/// Direct per-vector `150`-run model summaries and `CORNER_EVEN_POLICY` verdicts:
/// `verdict_ideal` is `7/7` strictly direct (zero proxy); `verdict_frontend`
/// uses each vector's own corner T/H deck on `3/7` vectors (`1M-SSm40-c169`,
/// `1M-FF125-c169`, `1M-FF125-c0`) and a surrogate corner T/H deck on `4/7`
/// (`10M-SS125-c169`, `1M-SS125-c169`, `1M-SS125-c0`, `1M-FFm40-c169`), judging
/// `tt_1x_fe` against the no-ripple ideal baseline `tt_0x_ideal`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectPolicyRow {
    /// Vector index (`0..7`).
    pub vec_idx: usize,
    /// Direct `0×` ideal `Antipodal` TT summary.
    pub tt_0x_ideal: RelockSummary,
    /// Direct `1×` ideal `Antipodal` TT summary.
    pub tt_1x_ideal: RelockSummary,
    /// Direct `0×` real BSIM-CMG T/H `FrontEndPerturb(C_h*)` TT summary.
    pub tt_0x_fe: RelockSummary,
    /// Direct `1×` real BSIM-CMG T/H `FrontEndPerturb(C_h*)` TT summary.
    pub tt_1x_fe: RelockSummary,
    /// Vector's own live `1×` steady-tail ripple tracking error (zero proxy!).
    pub own_live_tail_trk: f64,
    /// Direct `CORNER_EVEN_POLICY` verdict under ideal `Antipodal`.
    pub verdict_ideal: CornerEvenVerdict,
    /// Direct `CORNER_EVEN_POLICY` verdict with Part 1 measured BSIM-CMG `FrontEndPerturb(C_h*)`.
    pub verdict_frontend: CornerEvenVerdict,
}

/// Evaluate `7/7` per-vector `CORNER_EVEN_POLICY`: strictly direct (zero proxy)
/// for ideal `Antipodal`, and using each vector's mapped Part 1 `FrontEndPerturb(C_h*)`
/// deck (`3/7` own corner, `4/7` surrogate hot/cold corner; `tt_1x_fe` vs `tt_0x_ideal`).
pub fn evaluate_direct_7of7_policy(
    taus: &[[CornerTau; 5]; 2],
    vecs: &[DirectEvenVector; 7],
    live5: &[DirectLiveEvenResult; 5],
    decks: &[ThDeckResult; 10],
    workers: usize,
) -> [DirectPolicyRow; 7] {
    let true_sets = true_k3_corner_sets();
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    std::array::from_fn(|vi| {
        let (sp, v) = (DIRECT_BREACH_SPECS[vi], vecs[vi]);
        let d_tt = design_for_tau(sp.pick, taus[sp.pick][0].tau_s);
        let tau_c = taus[sp.pick][sp.corner_idx + 1].tau_s;
        let (slow, sched) = loop_sched_for(sp.pick, sp.corner_idx);
        let (tt_dev, cdev) = (
            tt_devs[sp.pick],
            corner_device(sp.pick, true_sets[sp.pick][sp.corner_idx]),
        );
        let run_ideal = |ev| {
            sweep_model_sets_even_mode(
                (&d_tt, tau_c),
                (&d_tt, tau_c),
                (&slow, &sched),
                (&tt_dev, &cdev),
                ev,
                StrobeMode::Antipodal,
                &MODEL_SETS,
                workers,
            )
            .0
        };
        let fe = decks[sp.th_deck_idx].caps[CH_STAR_IDX].perturb;
        let run_fe = |ev| {
            sweep_model_sets_antipodal_frontend(
                (&d_tt, tau_c),
                (&d_tt, tau_c),
                (&slow, &sched),
                (&tt_dev, &cdev),
                ev,
                fe,
                &MODEL_SETS,
                workers,
            )
            .0
        };
        let (tt_0x_ideal, tt_1x_ideal) = (run_ideal(None), run_ideal(Some(v.phasors)));
        let (tt_0x_fe, tt_1x_fe) = (run_fe(None), run_fe(Some(v.phasors)));
        let own_trk = match sp.new_live_idx {
            Some(li) => live5[li].tail_track_err_max,
            None if vi == 0 => PINNED_LIVE_ANTIPODAL_SLOW[3].1,
            None => PINNED_LIVE_ANTIPODAL_SLOW[4].1,
        };
        let m = PINNED_MULTISEED_EVENS[vi];
        let seeds: [(bool, [[f64; 2]; 2]); 3] =
            std::array::from_fn(|s| (true, [[m.6[s]; 2], [m.7[s]; 2]]));
        let verdict_ideal = check_corner_even_admissible(
            &CORNER_EVEN_POLICY,
            &CornerEvenEvidence {
                block_seeds: &seeds,
                slow_hold_0x: tt_0x_ideal.hold_ok,
                slow_hold_1x: tt_1x_ideal.hold_ok,
                slow_b1_1x: tt_1x_ideal.band_1st_fails,
                live_ripple_track_err: own_trk,
            },
        );
        let verdict_frontend = check_corner_even_admissible(
            &CORNER_EVEN_POLICY,
            &CornerEvenEvidence {
                block_seeds: &seeds,
                slow_hold_0x: tt_0x_ideal.hold_ok,
                slow_hold_1x: tt_1x_fe.hold_ok,
                slow_b1_1x: tt_1x_fe.band_1st_fails,
                live_ripple_track_err: own_trk,
            },
        );
        eprintln!(
            "  P3-POLICY {:<14} | ideal=({:3}/{:3} b1={} adm={:<5}) | fe25fF=({:3}/{:3} b1={:6} adm={:<5}) | trk={:.4e}",
            sp.label,
            tt_0x_ideal.hold_ok,
            tt_1x_ideal.hold_ok,
            tt_1x_ideal.band_1st_fails,
            verdict_ideal.admissible,
            tt_0x_fe.hold_ok,
            tt_1x_fe.hold_ok,
            tt_1x_fe.band_1st_fails,
            verdict_frontend.admissible,
            own_trk,
        );
        DirectPolicyRow {
            vec_idx: vi,
            tt_0x_ideal,
            tt_1x_ideal,
            tt_0x_fe,
            tt_1x_fe,
            own_live_tail_trk: own_trk,
            verdict_ideal,
            verdict_frontend,
        }
    })
}
