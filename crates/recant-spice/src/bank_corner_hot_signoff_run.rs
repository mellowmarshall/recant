//! Issue #1601 (Refs #586) Part 3 live `ngspice 45.2` runners:
//! 1. `6` live `10 MHz SS/FF 125 °C` (`FixedBankCtrlTt`, `SCHED_070_HOT`,
//!    `σ = 0.5 mV`) runs achieving `3/3 SS + 3/3 FF` parity judged on BOTH
//!    `#1550` `lin2` (`0.6%/0.8%`) and Part 2A true `k3` (`0.7%/0.9%`).
//! 2. `3` live `1 MHz FF 125 °C` chopped-comparator `offset = 0` deadband
//!    controls (`(offset=0, σ=0, ff=0)`, `(offset=0, σ=0.5 mV, ff=0)`,
//!    `(offset=0, σ=0.25 mV, ff=+0.25)`).
//! 3. Full `SS` `1 MHz` derated operating-point characterization (`SS 0.60 V
//!    85 °C` and `SS 0.70 V 125 °C`: `2` `tgate` sweeps, `140` `tick/3200`
//!    `cell_steady` runs, `4` open-loop `ramp/40` 8-phase blocks) + `6` live
//!    `6,144`-cycle `FixedBankCtrlTt` slow-loop runs across `SS/FF × {0.60 V
//!    85 °C, 0.70 V 125 °C}` (including `FF 85 °C d286p` window-by-window
//!    diagnosis).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor::{self as ba, PRIMARY_JOINT_SHARE, share_stats};
use crate::bank_corner_block::BlockCaseMetrics;
use crate::bank_corner_g as bcg;
use crate::bank_corner_hot::{
    Derated1MhzRow, LOOP_SIG05, LiveHotCase, SCHED_060_HOT, SCHED_070_HOT, design_at,
};
use crate::bank_corner_hot_pins::PINNED_DERATED_1MHZ;
use crate::bank_corner_hot_run::measure_single_r_on_max;
use crate::bank_corner_hot_signoff::{DERATED_SS_SPECS, true_k3_corner_sets};
use crate::bank_corner_margins::{CELL_WORKERS, curve_jobs, fmt_set, joint_err, measure_fine};
use crate::bank_corner_margins_pins::PINNED_CORNER_SETS;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, MODEL_SETS, RELOCK_CYCLES, TAIL_CYCLES, UNSEEN_SEEDS, bounding_cases,
    corner_device, design_for_tau, turned_law, unseen_seed,
};
use crate::bank_corner_relock_run::run_held_mismatched;
use crate::bank_corner_signoff_model::sweep_hot_fast;
use crate::bank_cosim::{self as bc, Pattern};
use crate::bank_cosim_jobs::Ctx;
use crate::bank_margin::{Error, RAMPS};
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow::Slow;
use crate::bank_slow_run::{CASES, Plant};
use crate::bank_trace::Stage;
use crate::bank_trap_g::GBase;
use crate::bank_trap_rails as rl;
use crate::lal2_prefix as px;
use crate::ngspice_budget::{Ledger, recording};
use crate::s2lal_cache::Cache;
use crate::steady_margins as sm;
use crate::vdd_flavor::{self as vf, Cond};

/// Evaluated live `ngspice 45.2` Part 3 sign-off slow-loop run with BOTH `lin2`
/// and `true_k3` (or derated corner) judgments plus per-window peak shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveHotSignoffResult {
    /// Input specification.
    pub spec: LiveHotCase,
    /// Plant `tau`, ps.
    pub tau_ps: f64,
    /// First held cycle (`Looped::held`).
    pub held: Option<usize>,
    /// Frozen `TT` judgment `(within, longest, relock_ok, max_share, b1)`.
    pub tt: (usize, usize, bool, f64, usize),
    /// Primary corner judgment (for `125 °C` runs: `#1550` `lin2` set; for derated: derated set).
    pub cor_lin2: (usize, usize, bool, f64, usize),
    /// True Part 2A `k3` corner judgment (`0.7%/0.9%` at `10 MHz`, `0.2%/0.3%` at `1 MHz`;
    /// equals `cor_lin2` on derated operating points).
    pub cor_true: (usize, usize, bool, f64, usize),
    /// Tail RMS of `|k3 amp error|`, `%`.
    pub k3_amp_rms_pct: f64,
    /// Tail peak `|k3 amp error|`, `%`.
    pub k3_amp_max_pct: f64,
    /// Per-harmonic tail exit counts `[k1 (unused = 0), k3, k5, k7, k9]` on `cor_true` (`Tail::by_harmonic`).
    pub tail_by_harm: [usize; 5],
    /// Peak continuous share in each `1,024`-cycle window `[0..6]` on `cor_true`.
    pub window_max_share: [f64; 6],
}

/// Build the `15`-run Part 3 live `ngspice 45.2` `6,144`-cycle validation matrix:
/// - `0..6`: `10 MHz SS/FF 125 °C` (`3/3 SS + 3/3 FF` parity, `FixedBankCtrlTt`, `SCHED_070_HOT`, `σ = 0.5 mV`)
/// - `6..9`: `1 MHz FF 125 °C` `offset = 0` deadband ablation controls (`3` runs)
/// - `9..15`: `1 MHz` `SS/FF × {0.60 V 85 °C, 0.70 V 125 °C}` `FixedBankCtrlTt` closure (`6` runs)
pub fn live_hot_signoff_matrix() -> Vec<LiveHotCase> {
    let bc = bounding_cases();
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let mut v = Vec::with_capacity(15);
    for (ci_ext, pfx) in [(3usize, "10M-FF125"), (1usize, "10M-SS125")] {
        for (bi, sidx, tag) in [
            (0, UNSEEN_SEEDS[0], "trim"),
            (1, UNSEEN_SEEDS[0], "d286p"),
            (2, UNSEEN_SEEDS[2], "d286m"),
        ] {
            let label = match (pfx, tag) {
                ("10M-FF125", "trim") => "10M-FF125-ret-trim",
                ("10M-FF125", "d286p") => "10M-FF125-ret-d286p",
                ("10M-FF125", _) => "10M-FF125-ret-d286m",
                (_, "trim") => "10M-SS125-ret-trim",
                (_, "d286p") => "10M-SS125-ret-d286p",
                _ => "10M-SS125-ret-d286m",
            };
            v.push(LiveHotCase {
                label,
                pick: 0,
                cond: EXTREME_CORNERS[ci_ext],
                vdd: 0.70,
                fixed_tt_bank: true,
                slow: LOOP_SIG05,
                sched: SCHED_070_HOT,
                case: bc[bi].0,
                ff_err: bc[bi].1,
                seed_idx: sidx,
            });
        }
    }
    for (label, noise, ff_err) in [
        ("1M-FF125-off0-sig0-ff0", 0.0, 0.0),
        ("1M-FF125-off0-sig05-ff0", 0.5e-3, 0.0),
        ("1M-FF125-off0-sig025-ff25", 0.25e-3, 0.25),
    ] {
        v.push(LiveHotCase {
            label,
            pick: 1,
            cond: EXTREME_CORNERS[3],
            vdd: 0.60,
            fixed_tt_bank: false,
            slow: Slow {
                offset: 0.0,
                noise,
                ..LOOP
            },
            sched: sc1,
            case: CASES[2],
            ff_err,
            seed_idx: UNSEEN_SEEDS[0],
        });
    }
    for (label, corner, temp, vdd, bi, sidx) in [
        (
            "1M-SS85-060V-fixTT-trim",
            "SS",
            85.0,
            0.60,
            0,
            UNSEEN_SEEDS[0],
        ),
        (
            "1M-SS85-060V-fixTT-d286p",
            "SS",
            85.0,
            0.60,
            1,
            UNSEEN_SEEDS[0],
        ),
        (
            "1M-FF85-060V-fixTT-d286p",
            "FF",
            85.0,
            0.60,
            1,
            UNSEEN_SEEDS[0],
        ),
        (
            "1M-FF85-060V-fixTT-d286m",
            "FF",
            85.0,
            0.60,
            2,
            UNSEEN_SEEDS[2],
        ),
        (
            "1M-SS125-070V-fixTT-d286p",
            "SS",
            125.0,
            0.70,
            1,
            UNSEEN_SEEDS[0],
        ),
        (
            "1M-FF125-070V-fixTT-d286p",
            "FF",
            125.0,
            0.70,
            1,
            UNSEEN_SEEDS[0],
        ),
    ] {
        v.push(LiveHotCase {
            label,
            pick: 1,
            cond: Cond { corner, temp },
            vdd,
            fixed_tt_bank: true,
            slow: LOOP_SIG05,
            sched: SCHED_060_HOT,
            case: bc[bi].0,
            ff_err: bc[bi].1,
            seed_idx: sidx,
        });
    }
    v
}

/// Characterize the `2` `SS` `1 MHz` derated operating points (`SS 0.60 V 85 °C`,
/// `SS 0.70 V 125 °C`): `2` live `tgate` sweeps, `2 × 70 = 140` `cell_steady`
/// `tick/3200` runs, `4` open-loop `ramp/40` 8-phase blocks (`nom` + `jcor`),
/// and `FixedBankCtrlTt` `150`-run slow-loop sweeps.
pub fn run_ss_1mhz_derating(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    ledger: &Ledger,
) -> Result<Vec<Derated1MhzRow>, String> {
    let (cosim, margin) = (root.join("bank-cosim"), root.join("steady-margins"));
    for d in [&cosim, &margin] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let stage = Stage::of_data()?;
    let ramp = RAMPS[1];
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let tau_tt = taus[1][0].tau_s;
    let mut rows = Vec::with_capacity(DERATED_SS_SPECS.len());

    for &(label, corner, temp, vdd) in &DERATED_SS_SPECS {
        let t0 = Instant::now();
        let cond = Cond { corner, temp };
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond)?;
        let r_max = measure_single_r_on_max(root, &b, cond, vdd)?;
        let tau_s = r_max * stage.c;
        let fine = measure_fine(&b, vdd, &margin, &curve_jobs(ramp), CELL_WORKERS)?;
        let nom_steady = &fine[1].1;
        let pts = sm::points(&fine);
        let two_deg = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
        let cs = ms::curves(&pts, ramp).expect("SS derated curve points");
        let set = ms::set_at(&cs, two_deg);

        let mut cx = Ctx::new_at(&tools, &cosim, 1, cond)?;
        (cx.after_waves, cx.steps_per_ramp, cx.threads) = (1, None, 2);
        let pk_custom = px::Pick {
            vdd,
            ..px::PICKS[1]
        };
        cx.timing = bc::timing(&pk_custom);
        cx.design = design_at(label, pk_custom.hz, vdd, stage.tau);
        let (pf, af) = ba::JOINT_256_WORST_PAT[1];
        let t_nom = cx.timing;
        let t_jcor = t_nom.with_shape(joint_err(set, PRIMARY_JOINT_SHARE, pf, af).shape());
        let blks = recording(ledger, || {
            cx.blocks_at(&cosim, Pattern::Random, &[t_nom, t_jcor])
        })?;
        let (del0, kept0) = rl::block_energy(&blks[0]);
        let eta = bcg::PINNED_COUPLED_T_ETA[1][0];
        let base = [0, 1].map(|d| [0, 1].map(|s| kept0 + (1.0 - eta[d][s]) * del0));
        let gb = GBase {
            base,
            eta,
            kept0,
            del0,
            ct_v2: bcg::PINNED_CT_V2[1] * (vdd / 0.60).powi(2),
        };
        let to_m = |blk: &crate::bank_cosim_jobs::Block| {
            let (dj, kj) = rl::block_energy(blk);
            BlockCaseMetrics {
                functional: blk.outcome.functional(),
                used: blk.outcome.used(),
                del_j: dj,
                kept_j: kj,
                kept_pt: 100.0 * kj / del0,
                g_rel: gb.g(kj, dj, 0.0),
            }
        };
        let (block_nom, block_jcor) = (to_m(&blks[0]), to_m(&blks[1]));

        let d_tt = design_at(label, 1e6, vdd, tau_tt);
        let cdev = Device {
            flavor: Flavor::Sram,
            vdd,
            set,
            joint: PRIMARY_JOINT_SHARE,
            worst: 0.0,
            even: ba::FROZEN_EVEN_BUDGET[1],
        };
        let model = sweep_hot_fast(
            (&d_tt, tau_s),
            (&d_tt, tau_s),
            (&LOOP, &sc1, 0.25),
            (&ms::SRAM_060, &cdev),
            &MODEL_SETS,
            12,
        );
        let model_retuned = sweep_hot_fast(
            (&d_tt, tau_s),
            (&d_tt, tau_s),
            (&LOOP_SIG05, &SCHED_060_HOT, 0.25),
            (&ms::SRAM_060, &cdev),
            &MODEL_SETS,
            12,
        );
        let row = Derated1MhzRow {
            label,
            cond,
            vdd,
            r_on_max_ohm: r_max,
            tau_ps: tau_s * 1e12,
            nom_functional: nom_steady.outcome.functional(),
            nom_used: nom_steady.used(),
            two_deg_pt: 100.0 * two_deg,
            set,
            block_nom,
            block_jcor,
            model,
            model_retuned,
        };
        eprintln!(
            "  S3-SSDER [{:.1}s] {:<16} | rmax={:.2} tau={:.3}ps | nom(ok={} u={:.4}) 2deg={:.5}pt set=[{}] | blk_nom(ok={} u={:.4} k0={:.4}pt) blk_jcor(ok={} u={:.4} k={:.4}pt G={:.6?}) | fixTT_base={:3}/150(l={:4},ms={:.4},k3={:.4}%) | fixTT_ret={:3}/150(l={:4},ms={:.4},k3={:.4}%)",
            t0.elapsed().as_secs_f64(),
            row.label,
            row.r_on_max_ohm,
            row.tau_ps,
            row.nom_functional,
            row.nom_used,
            row.two_deg_pt,
            fmt_set(&row.set),
            row.block_nom.functional,
            row.block_nom.used,
            row.block_nom.kept_pt,
            row.block_jcor.functional,
            row.block_jcor.used,
            row.block_jcor.kept_pt,
            row.block_jcor.g_rel,
            row.model.cor.hold_ok,
            row.model.cor.longest_out,
            row.model.cor.max_share,
            row.model.k3_amp_rms_pct,
            row.model_retuned.cor.hold_ok,
            row.model_retuned.cor.longest_out,
            row.model_retuned.cor.max_share,
            row.model_retuned.k3_amp_rms_pct,
        );
        rows.push(row);
    }
    Ok(rows)
}

/// Run or replay all `15` Part 3 live `ngspice 45.2` `6,144`-cycle slow-loop runs.
pub fn run_live_hot_signoff_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    ss_derated: &[Derated1MhzRow],
    specs: &[LiveHotCase],
    workers: usize,
) -> Result<Vec<LiveHotSignoffResult>, String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    for d in [&cosim, &slow_dir] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let mut benches = Vec::with_capacity(specs.len());
    for sp in specs {
        benches.push(vf::bench(&tools, &mut cache, Flavor::Sram, sp.cond)?);
    }
    let true_sets = true_k3_corner_sets();
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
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
                    let (tau_plant, lin_set, true_set) = if let Some(dr) = ss_derated
                        .iter()
                        .find(|r| r.cond == sp.cond && (r.vdd - sp.vdd).abs() < 1e-6 && sp.pick == 1)
                    {
                        (dr.tau_ps * 1e-12, dr.set, dr.set)
                    } else if sp.pick == 1 && sp.cond == (Cond { corner: "FF", temp: 85.0 }) {
                        (
                            PINNED_DERATED_1MHZ[0].0 * 1e-12,
                            PINNED_DERATED_1MHZ[0].2,
                            PINNED_DERATED_1MHZ[0].2,
                        )
                    } else if sp.pick == 1
                        && sp.cond == (Cond { corner: "FF", temp: 125.0 })
                        && (sp.vdd - 0.70).abs() < 1e-6
                    {
                        (
                            PINNED_DERATED_1MHZ[2].0 * 1e-12,
                            PINNED_DERATED_1MHZ[2].2,
                            PINNED_DERATED_1MHZ[2].2,
                        )
                    } else {
                        let ci = EXTREME_CORNERS
                            .iter()
                            .position(|&c| c == sp.cond)
                            .expect("extreme corner");
                        (
                            taus[sp.pick][ci + 1].tau_s,
                            PINNED_CORNER_SETS[sp.pick][ci],
                            true_sets[sp.pick][ci],
                        )
                    };
                    let d_plant = if sp.fixed_tt_bank {
                        let tau_tt = taus[sp.pick][0].tau_s;
                        if (sp.vdd - px::PICKS[sp.pick].vdd).abs() < 1e-9 {
                            design_for_tau(sp.pick, tau_tt)
                        } else {
                            design_at(sp.label, px::PICKS[sp.pick].hz, sp.vdd, tau_tt)
                        }
                    } else {
                        design_for_tau(sp.pick, tau_plant)
                    };
                    let timing = bc::timing(&px::Pick {
                        vdd: sp.vdd,
                        ..px::PICKS[sp.pick]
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
                        let mk_dev = |set: Set| {
                            if (sp.vdd - px::PICKS[sp.pick].vdd).abs() < 1e-9 {
                                corner_device(sp.pick, set)
                            } else {
                                Device {
                                    flavor: Flavor::Sram,
                                    vdd: sp.vdd,
                                    set,
                                    joint: PRIMARY_JOINT_SHARE,
                                    worst: 0.0,
                                    even: ba::FROZEN_EVEN_BUDGET[sp.pick],
                                }
                            }
                        };
                        let (lin_dev, tru_dev) = (mk_dev(lin_set), mk_dev(true_set));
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
                        let t_tru = tail(&d_plant, &lo.cycles, sp.slow.m, &tru_dev);
                        let window_max_share = std::array::from_fn(|w| {
                            let sl = &lo.cycles[w * TAIL_CYCLES..(w + 1) * TAIL_CYCLES];
                            share_stats(&d_plant, sl, &tru_dev, TAIL_CYCLES).max_share
                        });
                        let end = &lo.cycles[lo.cycles.len().saturating_sub(TAIL_CYCLES)..];
                        let (mut sq, mut mx) = (0.0, 0.0f64);
                        for y in end {
                            let a3 = bc::errors(&d_plant, &y.v)[1].1.abs();
                            sq += a3 * a3;
                            mx = mx.max(a3);
                        }
                        let r = LiveHotSignoffResult {
                            spec: sp,
                            tau_ps: tau_plant * 1e12,
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            cor_lin2: judge(&lin_dev),
                            cor_true: judge(&tru_dev),
                            k3_amp_rms_pct: 100.0 * (sq / end.len().max(1) as f64).sqrt(),
                            k3_amp_max_pct: 100.0 * mx,
                            tail_by_harm: t_tru.by_harmonic,
                            window_max_share,
                        };
                        eprintln!(
                            "  S3-LIVE [{:02}/{} {:.1}s {:.1}s] {:<26} | {} {:>5.1}C {:.2}V | held={:?} | TT=({:4}/1024 l={:4} ms={:.4}) | LIN2=({:4}/1024 l={:4} ms={:.4}) | TRUE=({:4}/1024 l={:4} rel={:<5} ms={:.4}) | k3={:.4}%/{:.4}% | by_h={:?} | win={:.3?}",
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
                            r.cor_lin2.0,
                            r.cor_lin2.1,
                            r.cor_lin2.3,
                            r.cor_true.0,
                            r.cor_true.1,
                            r.cor_true.2,
                            r.cor_true.3,
                            r.k3_amp_rms_pct,
                            r.k3_amp_max_pct,
                            r.tail_by_harm,
                            r.window_max_share,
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
