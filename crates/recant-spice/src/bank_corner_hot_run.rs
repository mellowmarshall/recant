//! Issue #1562 (Refs #586) Part 2 live `ngspice 45.2` runners:
//! - Part 2A: Signed sub-percent `k3` `cell_steady` amplitude slopes (`±0.2%`,
//!   `±0.5%`, `±1.0%`, `±2.0%`) at `SS/FF 125 °C` on both picks (`tick/3200`,
//!   `AFTER = 1`).
//! - Part 2C: `1 MHz` operating-point derating (`FF 0.60 V 85 °C`,
//!   `FF 0.65 V 125 °C`, `FF 0.70 V 125 °C`): live `tgate` `τ`, full `tick/3200`
//!   `cell_steady` margin derivation, `6` live 8-phase block runs (`nominal` +
//!   `joint_corner`, `after_waves = 1`, `ramp/40`, `Pattern::Random`; block
//!   design uses `Stage::of_data().tau` while slow-loop sweeps use derated
//!   `tau_s`), and `150`-run deterministic slow-loop hold.
//! - Part 2D: Live `ngspice 45.2` `6,144`-cycle slow-loop validation (`10` runs,
//!   unseen `seeds 15..17`).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::asap7::{self, Flavor};
use crate::bank_anchor::{self as ba, PRIMARY_JOINT_SHARE, share_stats};
use crate::bank_corner_block::BlockCaseMetrics;
use crate::bank_corner_g as bcg;
use crate::bank_corner_hot::{
    DERATED_1MHZ_SPECS, Derated1MhzRow, K3_SUBPCT_PROBES, K3SlopeRow, LOOP_SIG05, LiveHotCase,
    LiveHotResult, SCHED_060_HOT, design_at, fit_k3_slope, sweep_hot_model,
};
use crate::bank_corner_margins::{
    CELL_WORKERS, LABELS, curve_jobs, fmt_set, joint_err, measure_fine,
};
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_corner_relock::{
    CornerTau, LOOP, RELOCK_CYCLES, TAIL_CYCLES, corner_device, design_for_tau, turned_law,
    unseen_seed,
};
use crate::bank_corner_relock_run::run_held_mismatched;
use crate::bank_cosim::{self as bc, Pattern};
use crate::bank_cosim_jobs::Ctx;
use crate::bank_cosim_wire as wire;
use crate::bank_margin::{Error, RAMPS};
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_relock::tail;
use crate::bank_settle::{GUARDED_060, Schedule, WEIGHTS_060};
use crate::bank_slow_run::Plant;
use crate::bank_trace::Stage;
use crate::bank_trap_corners as tco;
use crate::bank_trap_g::GBase;
use crate::bank_trap_rails as rl;
use crate::lal2_prefix as px;
use crate::ngspice_budget::{Ledger, recording};
use crate::s2lal_cache::Cache;
use crate::steady_margins as sm;
use crate::tgate::{self, Sweep};
use crate::tgate_sweep;
use crate::vdd_flavor::{self as vf, Cond};

fn read_floats<const N: usize>(p: &Path) -> Option<[f64; N]> {
    let s = std::fs::read_to_string(p).ok()?;
    let v: Vec<f64> = s
        .split_whitespace()
        .map(|w| w.parse::<f64>().ok())
        .collect::<Option<_>>()?;
    let arr = <[f64; N]>::try_from(v).ok()?;
    arr.iter().all(|x| x.is_finite()).then_some(arr)
}

/// Measure or replay a single live BSIM-CMG `tgate` `R_on_max` (`Ω`) at `(cond, vdd)`
/// through `root/bank-tgate`.
pub fn measure_single_r_on_max(
    root: &Path,
    b: &crate::s2lal_sweep::Bench,
    cond: Cond,
    vdd: f64,
) -> Result<f64, String> {
    let tg_dir = root.join("bank-tgate");
    std::fs::create_dir_all(&tg_dir).map_err(|e| format!("{}: {e}", tg_dir.display()))?;
    let sw = Sweep::new(vdd, cond.temp);
    let dk = tgate::deck(b.tools(), &b.tg.tg, &sw);
    let spec = tco::portable_spec(b.tools(), &dk)?;
    let tag = format!("sram-{}-{:.0}c-{:.2}v", cond.corner, cond.temp, vdd);
    let cp = tg_dir.join(format!("{}.txt", wire::key("corner-tg", &tag, &spec)));
    if let Some(arr) = read_floats::<4>(&cp) {
        return Ok(arr[2]);
    }
    let curve = b.tg.run(&sw)?;
    let sum = tgate_sweep::summary(&curve);
    let r_min = curve.chain[0]
        .iter()
        .copied()
        .fold(0.0f64, f64::max)
        .recip();
    let arr = [r_min, sum.r_mid, sum.worst[0].r, sum.worst[0].v_in];
    let s = arr.map(|x| format!("{x:e}")).join(" ") + "\n";
    std::fs::write(&cp, s).map_err(|e| format!("{}: {e}", cp.display()))?;
    Ok(arr[2])
}

/// Run or replay Part 2A: signed sub-percent `k3` `cell_steady` amplitude slopes
/// at `SS/FF 125 °C` across both picks (`4 × 12 = 48` fine `tick/3200` runs).
pub fn run_k3_subpct_slopes(root: &Path) -> Result<Vec<K3SlopeRow>, String> {
    let (cosim, margin) = (root.join("bank-cosim"), root.join("steady-margins"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&margin).map_err(|e| format!("{}: {e}", margin.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let mut rows = Vec::with_capacity(4);
    for ci in [1usize, 3] {
        let cond = EXTREME_CORNERS[ci];
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond)?;
        for pick in 0..2 {
            let (vdd, ramp) = (px::PICKS[pick].vdd, RAMPS[pick]);
            let mut jobs = vec![
                (ramp, None),
                (ramp, Some(Error::None)),
                (ramp, Some(Error::Phase(3, 2.0))),
                (ramp, Some(Error::Phase(3, -2.0))),
            ];
            jobs.extend(K3_SUBPCT_PROBES.map(|e| (ramp, Some(Error::Amp(3, e)))));
            let runs = measure_fine(&b, vdd, &margin, &jobs, CELL_WORKERS)?;
            let pts = sm::points(&runs);
            let two_deg = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
            let neg_two_deg = ms::rise_of(&pts, ramp, Error::Phase(3, -2.0)).unwrap();
            let rises_pt = K3_SUBPCT_PROBES
                .map(|e| 100.0 * ms::rise_of(&pts, ramp, Error::Amp(3, e)).unwrap());
            let pairs: Vec<(f64, f64)> = K3_SUBPCT_PROBES.into_iter().zip(rises_pt).collect();
            let (c1, c2, lin_r, quad_r) = fit_k3_slope(&pairs);
            let pos_curve = ms::curve(&K3_SUBPCT_PROBES, 1.0, &|e| {
                ms::rise_of(&pts, ramp, Error::Amp(3, e)).unwrap()
            });
            let neg_curve = ms::curve(&K3_SUBPCT_PROBES, -1.0, &|e| {
                ms::rise_of(&pts, ramp, Error::Amp(3, e)).unwrap()
            });
            let true_m = ms::side(&pos_curve, two_deg).min(ms::side(&neg_curve, two_deg));
            let lin2_pos = [(2.0, ms::rise_of(&pts, ramp, Error::Amp(3, 2.0)).unwrap())];
            let lin2_neg = [(2.0, ms::rise_of(&pts, ramp, Error::Amp(3, -2.0)).unwrap())];
            let lin2_m = ms::side(&lin2_pos, two_deg).min(ms::side(&lin2_neg, two_deg));
            let row = K3SlopeRow {
                pick,
                corner_idx: ci,
                cond,
                two_deg_pt: 100.0 * two_deg,
                neg_two_deg_pt: 100.0 * neg_two_deg,
                rises_pt,
                slope_c1_pt_per_pct: c1,
                quad_c2_pt_per_pct2: c2,
                lin_max_resid_pt: lin_r,
                quad_max_resid_pt: quad_r,
                true_k3_margin_pct: true_m,
                lin2_k3_margin_pct: lin2_m,
            };
            eprintln!(
                "  P2A {} | {} {:>5.1}C | 2deg={:.5}pt (-2deg={:.5}pt) | c1={:+.5}pt/% c2={:+.5}pt/%^2 (lin_res={:.5} quad_res={:.5}pt) | true_k3={:.4}% (round1={:.1}%) vs lin2={:.4}% (round1={:.1}%) | rises={:+.4?}",
                LABELS[pick],
                cond.corner,
                cond.temp,
                row.two_deg_pt,
                row.neg_two_deg_pt,
                row.slope_c1_pt_per_pct,
                row.quad_c2_pt_per_pct2,
                row.lin_max_resid_pt,
                row.quad_max_resid_pt,
                row.true_k3_margin_pct,
                ms::round1(row.true_k3_margin_pct),
                row.lin2_k3_margin_pct,
                ms::round1(row.lin2_k3_margin_pct),
                row.rises_pt,
            );
            rows.push(row);
        }
    }
    Ok(rows)
}

/// Run or replay Part 2C: `1 MHz` operating-point derating across
/// [`DERATED_1MHZ_SPECS`] (`tgate` `τ`, full `tick/3200` `cell_steady` `Set`,
/// `6` live 8-phase block runs, and `150`-run deterministic slow-loop hold).
pub fn run_1mhz_derating(root: &Path, ledger: &Ledger) -> Result<Vec<Derated1MhzRow>, String> {
    let (cosim, margin) = (root.join("bank-cosim"), root.join("steady-margins"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&margin).map_err(|e| format!("{}: {e}", margin.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let stage = Stage::of_data()?;
    let ramp = RAMPS[1];
    let sc1 = Schedule::Guarded(GUARDED_060, WEIGHTS_060);
    let mut rows = Vec::with_capacity(DERATED_1MHZ_SPECS.len());

    for &(label, corner, temp, vdd) in &DERATED_1MHZ_SPECS {
        let t0 = Instant::now();
        let cond = Cond { corner, temp };
        let b = vf::bench(&tools, &mut cache, Flavor::Sram, cond)?;
        let r_max = measure_single_r_on_max(root, &b, cond, vdd)?;
        let tau_s = r_max * stage.c;
        let fine = measure_fine(&b, vdd, &margin, &curve_jobs(ramp), CELL_WORKERS)?;
        let nom_steady = &fine[1].1;
        let pts = sm::points(&fine);
        let two_deg = ms::rise_of(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
        let cs = ms::curves(&pts, ramp).expect("derated curve points");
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
        let block_nom = to_m(&blks[0]);
        let block_jcor = to_m(&blks[1]);

        let d_pt = design_at(label, 1e6, vdd, tau_s);
        let cdev = Device {
            flavor: Flavor::Sram,
            vdd,
            set,
            joint: PRIMARY_JOINT_SHARE,
            worst: 0.0,
            even: ba::FROZEN_EVEN_BUDGET[1],
        };
        let model = sweep_hot_model(
            (&d_pt, tau_s),
            (&d_pt, tau_s),
            (&LOOP, &sc1, 0.25),
            (&ms::SRAM_060, &cdev),
            12,
        );
        let model_retuned = sweep_hot_model(
            (&d_pt, tau_s),
            (&d_pt, tau_s),
            (&LOOP_SIG05, &SCHED_060_HOT, 0.25),
            (&ms::SRAM_060, &cdev),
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
            "  P2C [{:.1}s] {:<16} | tau={:.3}ps | 2deg={:.5}pt set=[{}] | blk_nom(ok={} u={:.4} k0={:.4}pt) blk_jcor(ok={} u={:.4} k={:.4}pt G_TTeta={:.6?}) | base_COR={:3}/150(l={:4},ms={:.4},k3={:.4}%) | ret_COR={:3}/150(l={:4},ms={:.4},k3={:.4}%)",
            t0.elapsed().as_secs_f64(),
            row.label,
            row.tau_ps,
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

/// Run or replay Part 2D live `ngspice 45.2` `6,144`-cycle slow-loop validation cases.
pub fn run_live_hot_cases(
    root: &Path,
    taus: &[[CornerTau; 5]; 2],
    corner_sets: &[[Set; 4]; 2],
    derated: &[Derated1MhzRow],
    specs: &[LiveHotCase],
    workers: usize,
) -> Result<Vec<LiveHotResult>, String> {
    let (cosim, slow_dir) = (root.join("bank-cosim"), root.join("bank-slow"));
    std::fs::create_dir_all(&cosim).map_err(|e| format!("{}: {e}", cosim.display()))?;
    std::fs::create_dir_all(&slow_dir).map_err(|e| format!("{}: {e}", slow_dir.display()))?;
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(cosim.join("bench.tsv")))?;
    let mut benches = Vec::with_capacity(specs.len());
    for sp in specs {
        benches.push(vf::bench(&tools, &mut cache, Flavor::Sram, sp.cond)?);
    }
    let tt_devs = [ms::SRAM_070, ms::SRAM_060];
    let t0 = Instant::now();
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<LiveHotResult, String>>>> =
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
                    let (tau_plant, cset) = if let Some(dr) = derated
                        .iter()
                        .find(|r| r.cond == sp.cond && (r.vdd - sp.vdd).abs() < 1e-6 && sp.pick == 1)
                    {
                        (dr.tau_ps * 1e-12, dr.set)
                    } else {
                        let ci = EXTREME_CORNERS
                            .iter()
                            .position(|&c| c == sp.cond)
                            .expect("extreme corner");
                        (taus[sp.pick][ci + 1].tau_s, corner_sets[sp.pick][ci])
                    };
                    let d_plant = if sp.fixed_tt_bank {
                        design_for_tau(sp.pick, taus[sp.pick][0].tau_s)
                    } else if (sp.vdd - px::PICKS[sp.pick].vdd).abs() < 1e-9 {
                        design_for_tau(sp.pick, tau_plant)
                    } else {
                        design_at(sp.label, px::PICKS[sp.pick].hz, sp.vdd, tau_plant)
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
                        let cdev = if (sp.vdd - px::PICKS[sp.pick].vdd).abs() < 1e-9 {
                            corner_device(sp.pick, cset)
                        } else {
                            Device {
                                flavor: Flavor::Sram,
                                vdd: sp.vdd,
                                set: cset,
                                joint: PRIMARY_JOINT_SHARE,
                                worst: 0.0,
                                even: ba::FROZEN_EVEN_BUDGET[sp.pick],
                            }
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
                        let end = &lo.cycles[lo.cycles.len().saturating_sub(TAIL_CYCLES)..];
                        let (mut sq, mut mx) = (0.0, 0.0f64);
                        for y in end {
                            let a3 = bc::errors(&d_plant, &y.v)[1].1.abs();
                            sq += a3 * a3;
                            mx = mx.max(a3);
                        }
                        let r = LiveHotResult {
                            spec: sp,
                            tau_ps: tau_plant * 1e12,
                            held: lo.held,
                            tt: judge(&tt_devs[sp.pick]),
                            corner: judge(&cdev),
                            k3_amp_rms_pct: 100.0 * (sq / end.len().max(1) as f64).sqrt(),
                            k3_amp_max_pct: 100.0 * mx,
                        };
                        eprintln!(
                            "  P2D-LIVE [{:02}/{} {:.1}s {:.1}s] {:<20} | {} {:>5.1}C {:.2}V | held={:?} | TT=({:4}/1024 l={:4} ms={:.4}) | COR=({:4}/1024 l={:4} rel={:<5} ms={:.4}) | k3_rms={:.4}% k3_max={:.4}%",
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
                            r.corner.0,
                            r.corner.1,
                            r.corner.2,
                            r.corner.3,
                            r.k3_amp_rms_pct,
                            r.k3_amp_max_pct,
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
