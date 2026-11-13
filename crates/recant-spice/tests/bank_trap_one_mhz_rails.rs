//! The `1 MHz` pick (`PICKS[1]`, `SRAM 0.60 V`, `CORNER_SAFE_BANK`) on all
//! 8 rails in SPICE (issue #494): the other 7 rails' switched-`C_L` runs
//! (`φ5` first) beside #491's `φ2` runs, the `1 MHz` SPICE ideal-trap base,
//! and `#142`'s `G` from each rail's own cost, from the costliest rail and
//! from the 8-phase block, like for like with #486 and #491.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_cap::{self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, PREBIAS_PPM};
use recant_spice::bank_trap_cap_run::{self as tcr, CapTrapped, TrapCapCycle};
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, TrappedEnv};
use recant_spice::bank_trap_g::{self as tg, GBase, RailGs};
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::bank_trap_run::{self as tr, TrapCycle, Trapped};
use recant_spice::bank_trap_trim::Trim;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self as vf, Cond};
use std::sync::Mutex;

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");
const RESIDUAL_PCT: f64 = 5.5;
const RESIDUAL_ABS_V: f64 = 6e-6;
const LOSS_FRAC: f64 = 0.035;

const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
const SEED_BASE: u64 = 0x478;
/// At most 2 ngspice runs at once (this host's memory rule).
const WORKERS: usize = 2;
/// Source orders of the ideal-trap base per rail (#486: 3; 1 here, Left).
const IDEAL_SEEDS: u64 = 1;
const NEG1: &str = "1MHz -286+25%";
const POS1: &str = "1MHz +286+25% dir";

/// The two `G` cases of #491 at `1 MHz`: `(tag, drift ppm, trim)`.
fn cases() -> [(&'static str, f64, tc::CapTrim); 2] {
    let (b, p) = (BIAS_12_PCT, PREBIAS_PPM);
    [
        (NEG1, -286.0, tco::directional_trim(-286.0, 0.25, b, 0.0)),
        (POS1, 286.0, tco::directional_trim(286.0, 0.25, b, p)),
    ]
}

/// One run: a switched-`C_L` run `(case, rail, seed)` or a `0 ppm`
/// ideal-trap run `(rail, seed)`.
#[derive(Debug, Clone, Copy)]
enum Job {
    Cap(usize, usize, u64),
    Ideal(usize, u64),
}

enum Got {
    Cap(Vec<TrapCapCycle>),
    Ideal(Vec<TrapCycle>),
}

/// The runs, in launch order: `φ5` (the largest-amplitude rail in #486)
/// first, then the `1 MHz` ideal-trap base on all 8 rails, then the other
/// rails by the model's `k = 2` amplitude, then `φ5`'s 2nd source order. `φ2`'s switched runs are #491's
/// (2 seeds per case, stored).
fn jobs(order: &[usize]) -> Vec<Job> {
    let mut v = Vec::new();
    for &ph in order.iter().take(1) {
        v.extend((0..2).map(|c| Job::Cap(c, ph, 0)));
    }
    for s in 0..IDEAL_SEEDS {
        v.extend((0..TICKS).map(|ph| Job::Ideal(ph, s)));
    }
    for &ph in order.iter().skip(1) {
        v.extend((0..2).map(|c| Job::Cap(c, ph, 0)));
    }
    for c in 0..2 {
        v.extend((0..2).map(|s| Job::Cap(c, 2, s)));
    }
    // φ5's 2nd source order (2 per case, as φ2)
    v.extend((0..2).map(|c| Job::Cap(c, 5, 1)));
    v
}

fn run_job(e: &TrappedEnv, j: Job) -> Result<Got, String> {
    match j {
        Job::Cap(ci, ph, seed) => {
            let (_, ppm, trim) = cases()[ci];
            let r = CapTrapped {
                tools: e.ctx.bench.tools(),
                nmos: &e.ctx.bench.setup.pair.nmos,
                sw: &e.sw,
                temp: e.ctx.bench.setup.temp,
                design: &e.trapped,
                timing: &e.ctx.timing,
                ph,
                split: &e.reduced[ph],
                source: &e.sources[ph],
                bank: e.bank,
                trim,
            };
            let seq = tr::order(e.sources[ph].len(), CYCLES, SEED_BASE + seed);
            tcr::run(&r, e.ctx.cond, ppm, &seq, STORE.as_ref()).map(Got::Cap)
        }
        Job::Ideal(ph, seed) => {
            let r = Trapped {
                tools: e.ctx.bench.tools(),
                temp: e.ctx.bench.setup.temp,
                design: &e.trapped,
                timing: &e.ctx.timing,
                ph,
                split: &e.reduced[ph],
                source: &e.sources[ph],
                trim: Some(Trim {
                    err: READING_ERROR,
                    rs: 0.0,
                }),
            };
            let seq = tr::order(e.sources[ph].len(), CYCLES, 0x426 + seed);
            tr::run(&r, 0.0, &seq, STORE.as_ref()).map(Got::Ideal)
        }
    }
}

fn run_all(e: &TrappedEnv, jobs: &[Job]) -> Vec<Got> {
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Result<Got, String>>>> =
        Mutex::new(jobs.iter().map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..WORKERS {
            let (next, done) = (&next, &done);
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let idx = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    let Some(&j) = jobs.get(idx) else { break };
                    let t0 = std::time::Instant::now();
                    let got = run_job(e, j);
                    eprintln!(
                        "    {} [{}/{}]: {j:?} in {:.0} s",
                        if got.is_ok() { "done" } else { "FAILED" },
                        idx + 1,
                        jobs.len(),
                        t0.elapsed().as_secs_f64()
                    );
                    done.lock().unwrap()[idx] = Some(got);
                }
            }));
        }
    });
    done.into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.unwrap().unwrap())
        .collect()
}

fn mv(v: &[Cx; 3]) -> String {
    v.iter()
        .map(|x| format!("{:.3}", x.abs() * 1e3))
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn one_mhz_eight_rails_in_spice() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(std::path::Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b_tt = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let sw = tco::measure_corner_switch(
        b_tt.tools(),
        &b_tt.setup.pair.nmos,
        CONTACT_OHM_FIN,
        0.60,
        25.0,
        Some(STORE.as_ref()),
    )
    .unwrap()
    .sw;
    let plain1 = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    let e = TrappedEnv::build(&plain1, COSIM.as_ref(), CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let (_, ppm, trim) = cases()[0];
    let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
    let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
    let act = CapAct::new(e.bank, &e.sw, code);
    let amp = |p: usize| e.model_phasors(&pl, act, p).1[0].abs();
    let mut order: Vec<usize> = (0..TICKS).filter(|&p| p != 2 && p != 5).collect();
    order.sort_by(|a, b| amp(*b).total_cmp(&amp(*a)));
    order.insert(0, 5);
    eprintln!("  rail order: {order:?}");
    let js = jobs(&order);
    let got = run_all(&e, &js);
    let (vdd, tau) = (e.trapped.pick.vdd, e.ctx.stage.tau);
    let mut fails = Vec::new();

    // per case and rail: the steady vectors and the loss of each run
    let mut st: Vec<Vec<Vec<Steady>>> = vec![vec![Vec::new(); TICKS]; 2];
    let mut loss: Vec<Vec<Vec<f64>>> = vec![vec![Vec::new(); TICKS]; 2];
    let mut base_sp = [0.0; TICKS];
    let (mut r2, mut rall, mut lres, mut lquiet) = (span(), span(), span(), span());
    let mut loss_mod: Vec<Vec<f64>> = vec![vec![0.0; TICKS]; 2];
    for (j, g) in js.iter().zip(&got) {
        match (*j, g) {
            (Job::Cap(ci, ph, s), Got::Cap(cy)) => {
                let (tag, ppm, trim) = cases()[ci];
                let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
                let act = CapAct::new(e.bank, &e.sw, code);
                let pl = tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm);
                let tcy: Vec<_> = cy.iter().map(TrapCapCycle::as_trap_cycle).collect();
                let sd = rl::steady(&tcy, STEADY);
                let (raw, gm) = e.model_phasors(&pl, act, ph);
                for (q, (sm, gq)) in sd.mean.iter().zip(&gm).enumerate() {
                    let dp = 100.0 * (sm.abs() / gq.abs() - 1.0);
                    if gq.abs() >= 5e-5 {
                        widen(&mut rall, dp);
                        if q == 0 {
                            widen(&mut r2, dp);
                        }
                    }
                    if dp.abs() > RESIDUAL_PCT && (sm.abs() - gq.abs()).abs() > RESIDUAL_ABS_V {
                        fails.push(format!("{tag} φ{ph} s{s} q={q}: residual {dp:+.2}%"));
                    }
                }
                let (mot, sw) = rl::steady_cap_loss(cy, STEADY);
                let (mm, ms) = tc::trap_cap_loss(&e.trapped, &pl, act, raw);
                // the loud rails (k = 2 >= 0.1 mV) and the quiet ones (φ0, φ7)
                let lp = 100.0 * ((mot + sw) / (mm + ms) - 1.0);
                widen(
                    if gm[0].abs() >= 1e-4 {
                        &mut lres
                    } else {
                        &mut lquiet
                    },
                    lp,
                );
                loss_mod[ci][ph] = mm + ms;
                if cy.len() != CYCLES || ((mot + sw) / (mm + ms) - 1.0).abs() > LOSS_FRAC {
                    fails.push(format!("{tag} φ{ph} s{s}: loss or length"));
                }
                eprintln!(
                    "  {tag:<18} φ{ph} s{s} ({code:?}): SPICE {} (worst {}) mV, model {} mV, k=2 {:+.2}% | mot+sw {:.4} fJ (model {:+.2}%)",
                    mv(&sd.mean),
                    mv(&sd.worst),
                    mv(&gm),
                    100.0 * (sd.mean[0].abs() / gm[0].abs() - 1.0),
                    (mot + sw) * 1e15,
                    100.0 * ((mot + sw) / (mm + ms) - 1.0)
                );
                st[ci][ph].push(sd);
                loss[ci][ph].push(mot + sw);
            }
            (Job::Ideal(ph, _), Got::Ideal(cy)) => {
                assert_eq!(cy.len(), CYCLES);
                base_sp[ph] += rl::steady_trap_loss(cy, STEADY) / IDEAL_SEEDS as f64;
            }
            _ => unreachable!(),
        }
    }
    // the 1 MHz ideal-trap base, SPICE against the rail model
    let base_mod: [f64; TICKS] = std::array::from_fn(|p| {
        let r = &e.rails_t[p];
        let v = EVENS.map(|k| {
            be::voltage(
                be::rail_y(&e.trapped, &r.split, tau, &[], k),
                r.split.replicas,
                e.mi[r.ph][k],
            )
        });
        let ts: Vec<_> = e
            .trapped
            .res
            .iter()
            .filter(|x| x.k % 2 == 0)
            .copied()
            .collect();
        be::trap_cost(&e.trapped, &ts, v).1
    });
    let (bsp, bmod) = (base_sp.iter().sum::<f64>(), base_mod.iter().sum::<f64>());
    let base_pct = 100.0 * (bmod / bsp - 1.0);
    let total = (0..2).map(|ci| {
        let sp: f64 = (0..TICKS)
            .map(|p| loss[ci][p].iter().sum::<f64>() / loss[ci][p].len() as f64)
            .sum();
        100.0 * (loss_mod[ci].iter().sum::<f64>() / sp - 1.0)
    });
    let ltot = total.fold(span(), |a, x| (a.0.min(x), a.1.max(x)));
    eprintln!(
        "  1MHz model residuals on 8 rails ({} runs): k=2 (>=50µV) [{:+.2}%, {:+.2}%], k=2/4/6 [{:+.2}%, {:+.2}%]; mot+sw loss per run, SPICE over model: loud rails [{:+.2}%, {:+.2}%], quiet rails [{:+.2}%, {:+.2}%]; 8-rail total, model over SPICE [{:+.2}%, {:+.2}%]",
        js.iter().filter(|j| matches!(j, Job::Cap(..))).count(),
        r2.0,
        r2.1,
        rall.0,
        rall.1,
        lres.0,
        lres.1,
        lquiet.0,
        lquiet.1,
        ltot.0,
        ltot.1
    );
    eprintln!(
        "  1MHz 0ppm ideal-trap 8-rail loss: SPICE={:.4} model={:.4} fJ (model {base_pct:+.2}%)",
        bsp * 1e15,
        bmod * 1e15
    );
    // #491's guards on the 1 MHz error bars (set on φ2 before these runs):
    // the test fails if a span widens; the quiet rails' loss (0.05 fJ per
    // rail) is printed, not bounded
    if r2.0 < -1.5 || r2.1 > 3.3 || lres.0 < -0.8 || lres.1 > 0.0 || ltot.0 < 0.0 || ltot.1 > 0.8 {
        fails.push(format!(
            "1 MHz model error bars widened: {r2:?} {lres:?} {ltot:?}"
        ));
    }
    // replay checks of the printed SPICE base
    assert!((bsp * 1e15 - 11.5159).abs() < 1e-4, "{bsp}");

    // the 8-rail SPICE vectors per case (largest k = 2 over seeds), the
    // 8-rail SPICE loss less the SPICE ideal-trap base
    let es = |ci: usize, worst: bool| -> [Even; TICKS] {
        std::array::from_fn(|p| {
            let v: Vec<[Cx; 3]> = st[ci][p]
                .iter()
                .map(|x| if worst { x.worst } else { x.mean })
                .collect();
            be::even_of(rl::largest(&v), vdd)
        })
    };
    let extra = |ci: usize| -> f64 {
        (0..TICKS)
            .map(|p| loss[ci][p].iter().sum::<f64>() / loss[ci][p].len() as f64)
            .sum::<f64>()
            - bsp
    };
    let sets: Vec<(usize, bool)> = vec![(0, false), (0, true), (1, false), (1, true)];
    let mut bj = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        for &(ci, w) in &sets {
            bj.extend(tg::bench_jobs(ramp, &es(ci, w)));
        }
    }
    let pts: Vec<_> = bj
        .chunks(WORKERS)
        .flat_map(|ch| bm::measure_jobs(&tools, MARGIN.as_ref(), ch).unwrap())
        .collect();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());

    // G: #486's construction with the SPICE base and the pick's own ramp
    let mut tc_ctx = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    tc_ctx.design = e.trapped.clone();
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let delivered = rl::rail_delivered(block_of(&blks, Pattern::Random));
    let rp = ph::measure(e.ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let rt = ph::measure(&tc_ctx, COSIM.as_ref(), &blks, &[Pattern::Random], 6).unwrap();
    let eta = |d, cy, dr| ph::of_rails(d, cy, dr).eta;
    let gb = GBase {
        base: [Drivers::Each, Drivers::Shared]
            .map(|dr| cost::loss_per_op(e.kept0, e.del0, eta(&e.ctx.design, &rp[0].cycles, dr))),
        eta: [Drivers::Each, Drivers::Shared].map(|dr| eta(&e.trapped, &rt[0].cycles, dr)),
        kept0: e.kept0,
        del0: e.del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    // the base block's kept and delivered energy per cycle (the G's kept0
    // and D at this pick)
    eprintln!(
        "  1MHz base block: kept0={:.4} fJ D={:.4} fJ (kept0/D {:.2}%), C_T Vdd²={:.1} pJ",
        e.kept0 * 1e15,
        e.del0 * 1e15,
        100.0 * e.kept0 / e.del0,
        gb.ct_v2 * 1e12
    );
    // replay check of the printed kept0 and D (4 decimals, fJ)
    assert!(
        (e.kept0 * 1e15 - 0.3462).abs() < 5e-5 && (e.del0 * 1e15 - 7.7306).abs() < 5e-5,
        "{} {}",
        e.kept0,
        e.del0
    );
    eprintln!(
        "  η trapped 1MHz pick: Each {:.5?} Shared {:.5?}",
        gb.eta[0], gb.eta[1]
    );
    for (got, w) in gb.eta.iter().zip([[0.97262, 0.98437], [0.97978, 0.98616]]) {
        assert!(
            (0..2).all(|i| (got[i] - w[i]).abs() <= 5e-6),
            "η {got:?} vs {w:?}"
        );
    }
    let timings: Vec<_> = sets
        .iter()
        .map(|&(ci, w)| {
            e.ctx
                .timing
                .with_shape(Shape::Evens(e.trapped.bank, es(ci, w)))
        })
        .collect();
    // block runs start every timing of a call at once: 2 per call
    let ev_b: Vec<_> = timings
        .chunks(WORKERS)
        .flat_map(|t| e.ctx.blocks_at(COSIM.as_ref(), Pattern::Random, t).unwrap())
        .collect();
    let mut g_lo = [[f64::INFINITY; 2]; 3];
    let mut worst_budget = [0.0f64; 2];
    for (&(ci, w), blk) in sets.iter().zip(&ev_b) {
        let (tag, kind) = (cases()[ci].0, if w { "worst-k2" } else { "mean" });
        assert!(blk.outcome.functional(), "{tag} {kind} block failed");
        let set = es(ci, w);
        let [single, evens] = tg::rises(&pts, RAMPS[1], &set).unwrap();
        let ev10 = tg::rises(&pts, RAMPS[0], &set).unwrap()[1];
        let x = extra(ci);
        let gs = RailGs::new(&gb, &single, &evens, &delivered, rl::block_energy(blk), x);
        if gs.block_below_bound() {
            fails.push(format!("{tag} {kind}: block G below the single-rail bound"));
        }
        for (r, ri) in [(&ev10, 0), (&evens, 1)] {
            let (_, b) = tg::worst_budget(r, two[ri]);
            worst_budget[ri] = worst_budget[ri].max(b);
            if b >= rl::EVEN_BUDGET {
                fails.push(format!("{tag} {kind}: Evens budget {b:+.3}× on ramp {ri}"));
            }
        }
        eprintln!(
            "\n  {tag} {kind}: Δloss={:+.3} fJ (8-rail SPICE less the SPICE base)",
            x * 1e15
        );
        eprintln!(
            "  | rail | k=2 SPICE (mV) | Evens budget 10 / 1 MHz ramp | cell bench ΔE/D (1 MHz ramp) | own-rail G Each | own-rail G Shared |"
        );
        eprintln!("  |---|---|---|---|---|---|");
        for a in 0..TICKS {
            eprintln!(
                "  | φ{a} | {:.3} | {:+.3}× / {:+.3}× | {:+.5} | ×{:.3}–{:.3} | ×{:.3}–{:.3} |",
                set[a].amp[0] * vdd * 1e3,
                ev10[a] / two[0],
                evens[a] / two[1],
                single[a],
                gs.own[a][0][0],
                gs.own[a][0][1],
                gs.own[a][1][0],
                gs.own[a][1][1]
            );
        }
        let (cr, cg) = gs.costliest;
        // replay checks: φ2 is the costliest rail on the cell bench, and φ5
        // (the largest k = 2) costs less than the plain bank
        assert_eq!(cr, 2, "{tag} {kind}: the costliest rail");
        assert!(single[5] < 0.0, "{tag} {kind}: φ5 {}", single[5]);
        eprintln!(
            "  G {tag} {kind}: costliest φ{cr} ×{:.3}–{:.3} / ×{:.3}–{:.3}; cell Evens ×{:.3}–{:.3} / ×{:.3}–{:.3}; block ×{:.3}–{:.3} / ×{:.3}–{:.3} (Each / Shared)",
            cg[0][0],
            cg[0][1],
            cg[1][0],
            cg[1][1],
            gs.cell[0][0],
            gs.cell[0][1],
            gs.cell[1][0],
            gs.cell[1][1],
            gs.block[0][0],
            gs.block[0][1],
            gs.block[1][0],
            gs.block[1][1]
        );
        // the two kept-energy measures behind the gap between the cell and
        // block G: the block's own Δkept/D and the cell bench's
        // delivered-share rise (both in points of D)
        let (_, kb) = rl::block_energy(blk);
        eprintln!(
            "  kept {tag} {kind}: block Δkept/D {:+.3} pt; cell delivered-share rise {:+.3} pt; costliest single rail {:+.3} pt",
            100.0 * (kb - e.kept0) / e.del0,
            100.0 * rl::delivered_share(&evens, &delivered).1,
            100.0 * gs_rise(&single)
        );
        for (k, g) in [cg, gs.cell, gs.block].iter().enumerate() {
            g_lo[k] = [g_lo[k][0].min(g[0][0]), g_lo[k][1].min(g[1][0])];
        }
    }
    eprintln!(
        "  lowest G (Each, Shared): costliest {:.3?} cell {:.3?} block {:.3?}; worst Evens budget 10 / 1 MHz ramp {:+.3}× / {:+.3}×",
        g_lo[0], g_lo[1], g_lo[2], worst_budget[0], worst_budget[1]
    );
    // replay checks of the printed headline figures (3 decimals)
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 5e-4 && (a[1] - b[1]).abs() < 5e-4;
    assert!(near(g_lo[0], [0.838, 0.831]), "costliest {:?}", g_lo[0]);
    assert!(near(g_lo[1], [0.886, 0.880]), "cell {:?}", g_lo[1]);
    assert!(near(g_lo[2], [0.962, 0.959]), "block {:?}", g_lo[2]);
    assert!(near(worst_budget, [0.233, 0.250]), "{worst_budget:?}");
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

fn gs_rise(single: &[f64; TICKS]) -> f64 {
    rl::costliest(single).1
}

fn span() -> (f64, f64) {
    (f64::INFINITY, f64::NEG_INFINITY)
}

fn widen(s: &mut (f64, f64), x: f64) {
    *s = (s.0.min(x), s.1.max(x));
}
