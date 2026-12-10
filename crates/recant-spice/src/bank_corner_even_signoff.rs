//! Issue #1601 (Refs #586) Part 1.2 & 1.3 live `ngspice 45.2` runners:
//! - Full 8-phase (`ph = 0..8`) signed single-cell cancellation (`tick/400` +
//!   `tick/3200` confirmation of BOTH `worst_ph` and `best_ph`) across all `10`
//!   true corner-derived `CORNER_SAFE_BANK` even-trap vectors, paired with
//!   8-phase block `Δkept/del0`.
//! - Multi-seed (`Seeded(1..=3)`, `after_waves = 1`, `ramp/40`) 8-phase block
//!   `G_rel` verification on all `7` breaching corner even vectors.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7;
use crate::bank::Cx;
use crate::bank_corner_block::{BlockCaseMetrics, corner_g_base};
use crate::bank_corner_even_policy::worst_rail_even;
use crate::bank_corner_margins::{CELL_WORKERS, LABELS, SCREEN_STEP, measure_fine};
use crate::bank_corner_real_trap::{EXTREME_CORNERS, SEEDS, resonant_prebias_ppm};
use crate::bank_cosim::Pattern;
use crate::bank_cosim_jobs::{Block, Ctx};
use crate::bank_margin::{self as bm, Error, RAMPS};
use crate::bank_margins as ms;
use crate::bank_one_mhz as om;
use crate::bank_trap_cap::{self as tc, CapAct, CapCode};
use crate::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use crate::bank_trap_g::{self as tg, GBase};
use crate::bank_trap_rails as rl;
use crate::clocks::TICKS;
use crate::harmonic::Even;
use crate::lal2_prefix as px;
use crate::ngspice_budget::{Ledger, recording};
use crate::steady_margins as sm;
use crate::vdd_flavor::Cond;

/// All `7` corner even vectors that breach `FROZEN_EVEN_BUDGET`, verified across `Seeded(1..=3)`:
/// `(pick, extreme_corner_idx, leaky_code0)`.
pub const MULTI_SEED_EVEN_SPECS: [(usize, usize, bool); 7] = [
    (0, 1, false),
    (1, 0, false),
    (1, 2, false),
    (1, 1, false),
    (1, 1, true),
    (1, 3, false),
    (1, 3, true),
];

/// Full 8-phase signed single-cell cancellation and block comparison for one even vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvenCancelRow {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// `true` for leaky `Code(0)` on-resonance, `false` for trimmed `Code(169)`.
    pub leaky_code0: bool,
    /// Selected digital code on `CORNER_SAFE_BANK`.
    pub code: CapCode,
    /// Worst-`|V_2|` rail index `0..8`.
    pub worst_rail: usize,
    /// Exact worst-rail volt phasors `[V_2, V_4, V_6]`, V.
    pub worst_rail_v: [Cx; 3],
    /// Corner `tick/3200` own `2°` cost, points of `D`.
    pub two_deg_pt: f64,
    /// Signed 8-phase `tick/400` single-cell ratios `r_a / two400` (`a = 0..8`).
    pub screen_x: [f64; TICKS],
    /// Positive-worst activation phase (`argmax r_a`).
    pub worst_ph: usize,
    /// Negative-best activation phase (`argmin r_a`).
    pub best_ph: usize,
    /// `tick/3200` confirmed positive-worst ratio, × corner `2°` cost.
    pub worst_3200_x: f64,
    /// `tick/3200` confirmed negative-best ratio, × corner `2°` cost.
    pub best_3200_x: f64,
    /// 8-phase signed mean `(1/8) Σ_a screen_x[a]`, × corner `2°` cost.
    pub signed_mean_x: f64,
    /// 8-phase signed mean `(1/8) Σ_a r_a`, points of `D`.
    pub signed_mean_pt: f64,
    /// 8-phase clamped non-negative mean `(1/8) Σ_a max(screen_x[a], 0)`.
    pub clamped_mean_x: f64,
    /// 8-phase block `Pattern::Random` `Δkept / del0`, points.
    pub block_dkept_pt: f64,
    /// 8-phase block `Pattern::Random` `#142 G_rel`.
    pub block_g_rel_random: [[f64; 2]; 2],
}

/// Multi-seed (`Seeded(1..=3)`) 8-phase block admissibility row for one binding even vector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultiSeedEvenRow {
    /// Pick index (`0`: `10 MHz`, `1`: `1 MHz`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// Corner condition.
    pub cond: Cond,
    /// Whether this vector is leaky `Code(0)`.
    pub leaky_code0: bool,
    /// Active cap code.
    pub code: CapCode,
    /// Per-seed nominal `kept0_pt` (`Seeded(1..=3)`).
    pub nom_kept_pt: [f64; 3],
    /// Per-seed `BlockCaseMetrics` on the even-perturbed 8-phase block (`Seeded(1..=3)`).
    pub seeds: [BlockCaseMetrics; 3],
    /// Per-seed `Δkept / del0 = kept_ev_pt - kept0_pt`, points.
    pub dkept_pt: [f64; 3],
    /// Worst `G_rel` across all 3 seeds and `[Each, Shared] × [lo, hi]`.
    pub worst_g_rel: f64,
}

fn to_block_metrics(blk: &Block, del0: f64, gb: &GBase) -> BlockCaseMetrics {
    let (dj, kj) = rl::block_energy(blk);
    BlockCaseMetrics {
        functional: blk.outcome.functional(),
        used: blk.outcome.used(),
        del_j: dj,
        kept_j: kj,
        kept_pt: 100.0 * kj / del0,
        g_rel: gb.g(kj, dj, 0.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_cancel_vector(
    b: &crate::s2lal_sweep::Bench,
    cx1: &Ctx,
    (cosim, margin): (&Path, &Path),
    (pick, ci, cond): (usize, usize, Cond),
    (leaky_code0, code, evens): (bool, CapCode, &[Even; TICKS]),
    ledger: &Ledger,
) -> Result<EvenCancelRow, String> {
    let (vdd, ramp, ref3) = (px::PICKS[pick].vdd, RAMPS[pick], Error::Phase(3, 2.0));
    let mut sjobs = vec![(ramp, None), (ramp, Some(Error::None)), (ramp, Some(ref3))];
    sjobs.extend((0..TICKS).map(|a| (ramp, Some(Error::Evens(rl::rot_evens(evens, a))))));
    let sr = sm::measure(b, (vdd, false), margin, &sjobs, SCREEN_STEP)?;
    let spts = sm::points(&sr);
    let two400 = ms::rise_of(&spts, ramp, ref3).unwrap();
    let erises = tg::rises_evens(&spts, ramp, evens).ok_or("missing even screen rises")?;
    let screen_x: [f64; TICKS] = erises.map(|r| r / two400);
    let (worst_ph, _) = tg::worst_budget(&erises, two400);
    let best_ph = erises
        .iter()
        .copied()
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("8 phases")
        .0;
    let (worst_ev, best_ev) = (
        Error::Evens(rl::rot_evens(evens, worst_ph)),
        Error::Evens(rl::rot_evens(evens, best_ph)),
    );
    let fjobs = [
        (ramp, None),
        (ramp, Some(Error::None)),
        (ramp, Some(ref3)),
        (ramp, Some(worst_ev)),
        (ramp, Some(best_ev)),
    ];
    let fr = measure_fine(b, vdd, margin, &fjobs, CELL_WORKERS)?;
    let fpts = sm::points(&fr);
    let two3200 = ms::rise_of(&fpts, ramp, ref3).unwrap();
    let worst_3200_x = bm::rise(&fpts, ramp, worst_ev).unwrap() / two3200;
    let best_3200_x = bm::rise(&fpts, ramp, best_ev).unwrap() / two3200;

    let t_nom = cx1.timing;
    let t_ev = t_nom.with_shape(Error::Evens(*evens).shape());
    let blks = recording(ledger, || {
        cx1.blocks_at(cosim, Pattern::Random, &[t_nom, t_ev])
    })?;
    let (del0, kept0) = rl::block_energy(&blks[0]);
    let gb = corner_g_base(pick, ci, del0, kept0);
    let (bm_nom, bm_ev) = (
        to_block_metrics(&blks[0], del0, &gb),
        to_block_metrics(&blks[1], del0, &gb),
    );
    let (worst_rail, worst_rail_v) = worst_rail_even(evens, vdd);
    Ok(EvenCancelRow {
        pick,
        corner_idx: ci,
        cond,
        leaky_code0,
        code,
        worst_rail,
        worst_rail_v,
        two_deg_pt: 100.0 * two3200,
        screen_x,
        worst_ph,
        best_ph,
        worst_3200_x,
        best_3200_x,
        signed_mean_x: screen_x.iter().sum::<f64>() / TICKS as f64,
        signed_mean_pt: 100.0 * erises.iter().sum::<f64>() / TICKS as f64,
        clamped_mean_x: screen_x.iter().map(|x| x.max(0.0)).sum::<f64>() / TICKS as f64,
        block_dkept_pt: bm_ev.kept_pt - bm_nom.kept_pt,
        block_g_rel_random: bm_ev.g_rel,
    })
}

fn eval_multi_seed(
    cx1: &Ctx,
    cosim: &Path,
    (pick, ci, cond): (usize, usize, Cond),
    (leaky_code0, code, evens): (bool, CapCode, &[Even; TICKS]),
    ledger: &Ledger,
) -> Result<MultiSeedEvenRow, String> {
    let t_nom = cx1.timing;
    let t_ev = t_nom.with_shape(Error::Evens(*evens).shape());
    type SeedRunOut = Result<(f64, f64, BlockCaseMetrics), String>;
    let slot_res: Mutex<[Option<SeedRunOut>; 3]> = Mutex::new([None, None, None]);
    std::thread::scope(|sc| {
        for (si, &seed) in SEEDS.iter().enumerate() {
            let l = ledger.clone();
            let slot_res = &slot_res;
            sc.spawn(recant_meter::carry(move || {
                let r = recording(&l, || {
                    cx1.blocks_at(cosim, Pattern::Seeded(seed), &[t_nom, t_ev])
                })
                .map(|blks| {
                    let (del0, kept0) = rl::block_energy(&blks[0]);
                    let gb = corner_g_base(pick, ci, del0, kept0);
                    let (bm_nom, bm_ev) = (
                        to_block_metrics(&blks[0], del0, &gb),
                        to_block_metrics(&blks[1], del0, &gb),
                    );
                    (bm_nom.kept_pt, bm_ev.kept_pt - bm_nom.kept_pt, bm_ev)
                });
                slot_res.lock().unwrap()[si] = Some(r);
            }));
        }
    });
    let items: Vec<(f64, f64, BlockCaseMetrics)> = slot_res
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap())
        .collect::<Result<_, _>>()?;
    let nom_kept_pt = [items[0].0, items[1].0, items[2].0];
    let dkept_pt = [items[0].1, items[1].1, items[2].1];
    let seeds = [items[0].2, items[1].2, items[2].2];
    let worst_g_rel = seeds
        .iter()
        .flat_map(|s| s.g_rel.into_iter().flatten())
        .fold(f64::INFINITY, f64::min);
    Ok(MultiSeedEvenRow {
        pick,
        corner_idx: ci,
        cond,
        leaky_code0,
        code,
        nom_kept_pt,
        seeds,
        dkept_pt,
        worst_g_rel,
    })
}

/// Run or replay Part 1.2 (all `10` vectors, 8-phase signed single-cell cancellation
/// with `tick/3200` confirmation of BOTH `worst_ph` and `best_ph`) and Part 1.3
/// (`Seeded(1..=3)` 8-phase block verification on all `7` breaching vectors).
pub fn run_even_cancellation_and_multiseed(
    root: &Path,
    ledger: &Ledger,
) -> Result<(Vec<EvenCancelRow>, Vec<MultiSeedEvenRow>), String> {
    let (cosim, trap, margin) = (
        root.join("bank-cosim"),
        root.join("bank-trap"),
        root.join("steady-margins"),
    );
    for d in [&cosim, &trap, &margin] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools = asap7::tools_dir();
    let t0 = Instant::now();
    let tasks: Vec<(usize, usize)> = (0..EXTREME_CORNERS.len())
        .flat_map(|ci| [(ci, 0usize), (ci, 1usize)])
        .collect();
    let next = AtomicUsize::new(0);
    type SlotOut = Result<(Vec<EvenCancelRow>, Vec<MultiSeedEvenRow>), String>;
    let slots: Mutex<Vec<Option<SlotOut>>> = Mutex::new((0..tasks.len()).map(|_| None).collect());

    std::thread::scope(|sc| {
        for _ in 0..3 {
            let (tasks, next, slots, l, tools, cosim, trap, margin) = (
                &tasks,
                &next,
                &slots,
                ledger.clone(),
                &tools,
                &cosim,
                &trap,
                &margin,
            );
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let idx = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(ci, pick)) = tasks.get(idx) else {
                        break;
                    };
                    let cond = EXTREME_CORNERS[ci];
                    let label = LABELS[pick];
                    let vdd = px::PICKS[pick].vdd;
                    let run_one = || -> SlotOut {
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
                        let ev_trim = env.model_evens(&pl, CapAct::new(&CORNER_SAFE_BANK, &env.sw, code));
                        let mut cx1 = Ctx::new_at(tools, cosim, pick, cond)?;
                        (cx1.after_waves, cx1.steps_per_ramp, cx1.threads) = (1, None, 2);
                        let (mut cs, mut ms) = (Vec::new(), Vec::new());
                        let mut eval_pair = |leaky: bool, c: CapCode, ev: &[Even; TICKS]| -> Result<(), String> {
                            let row = eval_cancel_vector(
                                &plain.bench,
                                &cx1,
                                (cosim, margin),
                                (pick, ci, cond),
                                (leaky, c, ev),
                                &l,
                            )?;
                            eprintln!(
                                "  S1-CANCEL [{:.1}s] {} | {} {:>5.1}C {:?} | w(ph={} {:+.4}x) b(ph={} {:+.4}x) mean={:+.4}x ({:+.5}pt) clmp={:.4}x | blk_dk={:+.5}pt | scr={:+.4?} | r{} V=[({:+.6e},{:+.6e}),({:+.6e},{:+.6e}),({:+.6e},{:+.6e})]",
                                t0.elapsed().as_secs_f64(), label, cond.corner, cond.temp, c,
                                row.worst_ph, row.worst_3200_x, row.best_ph, row.best_3200_x,
                                row.signed_mean_x, row.signed_mean_pt, row.clamped_mean_x,
                                row.block_dkept_pt, row.screen_x, row.worst_rail,
                                row.worst_rail_v[0].re, row.worst_rail_v[0].im,
                                row.worst_rail_v[1].re, row.worst_rail_v[1].im,
                                row.worst_rail_v[2].re, row.worst_rail_v[2].im,
                            );
                            cs.push(row);
                            if MULTI_SEED_EVEN_SPECS.contains(&(pick, ci, leaky)) {
                                let ms_row = eval_multi_seed(&cx1, cosim, (pick, ci, cond), (leaky, c, ev), &l)?;
                                eprintln!(
                                    "  S1-MSEED  [{:.1}s] {} | {} {:>5.1}C {:?} | ok=[{},{},{}] u=[{:.4},{:.4},{:.4}] dk={:+.5?}pt | worst_G={:.6} | s1={:.6?} s2={:.6?} s3={:.6?}",
                                    t0.elapsed().as_secs_f64(), label, cond.corner, cond.temp, c,
                                    ms_row.seeds[0].functional, ms_row.seeds[1].functional, ms_row.seeds[2].functional,
                                    ms_row.seeds[0].used, ms_row.seeds[1].used, ms_row.seeds[2].used,
                                    ms_row.dkept_pt, ms_row.worst_g_rel,
                                    ms_row.seeds[0].g_rel, ms_row.seeds[1].g_rel, ms_row.seeds[2].g_rel,
                                );
                                ms.push(ms_row);
                            }
                            Ok(())
                        };
                        eval_pair(false, code, &ev_trim)?;
                        if pick == 1 && (ci == 1 || ci == 3) {
                            let pre = resonant_prebias_ppm(&env.trapped, &CORNER_SAFE_BANK, &env.sw, CapCode::Code(0));
                            let pl0 = tc::drifted_plant(&env.trapped, 0.0, pre);
                            let ev0 = env.model_evens(&pl0, CapAct::new(&CORNER_SAFE_BANK, &env.sw, CapCode::Code(0)));
                            eval_pair(true, CapCode::Code(0), &ev0)?;
                        }
                        Ok((cs, ms))
                    };
                    slots.lock().unwrap()[idx] = Some(run_one());
                }
            }));
        }
    });
    let (mut cancels, mut mseeds) = (Vec::with_capacity(10), Vec::with_capacity(7));
    for item in slots.into_inner().unwrap() {
        let (cs, ms) = item.unwrap()?;
        cancels.extend(cs);
        mseeds.extend(ms);
    }
    Ok((cancels, mseeds))
}

/// Extract `[pick][0=SS-40, 1=FF125]` worst-rail trimmed even phasors from `cancels`.
pub fn extract_worst_even_phasors(cancels: &[EvenCancelRow]) -> [[[Cx; 3]; 2]; 2] {
    let find = |pick: usize, ci: usize| {
        cancels
            .iter()
            .find(|r| r.pick == pick && r.corner_idx == ci && !r.leaky_code0)
            .expect("trimmed corner even row")
            .worst_rail_v
    };
    [[find(0, 0), find(0, 3)], [find(1, 0), find(1, 3)]]
}
