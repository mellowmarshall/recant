//! Goal 3 steady benches (Part 2) of issue #524: re-pricing #494, #486, `bank_block_control*`,
//! `bank_trap_dir_g`, `bank_even`, and `bank_balance` through `cell_steady::measure` (`tick/3200`,
//! conserved & settled) on `LVT 0.70 V` & `SRAM_070` / `SRAM_060`, plus steady `#142` bench `G`
//! bounds (`RailGs`, `KINDS[0..8]`) against the stored 8-phase block runs.

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_block_control::{self as bctl, Pair, SCALES, Verdict};
use recant_spice::bank_cosim::{self as bc, BlockCycle, Pattern, Split};
use recant_spice::bank_cosim_jobs::{Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{Error, Point, RAMPS};
use recant_spice::bank_margins as ms;
use recant_spice::bank_one_mhz as om;
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_step::Step;
use recant_spice::bank_trap_cap::{
    self as tc, BIAS_12_PCT, CONTACT_OHM_FIN, CapAct, DEFAULT_BANK, PREBIAS_PPM,
};
use recant_spice::bank_trap_cap_run::TrapCapCycle;
use recant_spice::bank_trap_corners::{self as tco, CORNER_SAFE_BANK, CapJobSpec, TrappedEnv};
use recant_spice::bank_trap_g::{self as tg, GBase, RailGs};
use recant_spice::bank_trap_rails as rl;
use recant_spice::bank_trap_run::{self as tr, Trapped};
use recant_spice::bank_trap_trim::Trim;
use recant_spice::clocks::{Shape, TICKS};
use recant_spice::harmonic::Even;
use recant_spice::lal2::Family;
use recant_spice::lal2_sweep::{FLAVOR, VDD};
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::Bench;
use recant_spice::steady_margins as sm;
use recant_spice::vdd_flavor::{self as vf, Cond};
use std::path::Path;

const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-margins");
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const TRAP: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");
const FINE: Step = Step::trap(3200);
const CM: f64 = 100e-15;
const CYCLES: usize = 3072;
const STEADY: usize = 512;
const WORKERS: usize = 2;

fn steady_bench(b: &Bench, vdd: f64, ramp: f64, jobs: &[(f64, Option<Error>)]) -> Vec<Point> {
    let mut all = vec![
        (ramp, None),
        (ramp, Some(Error::None)),
        (ramp, Some(Error::Phase(3, 2.0))),
    ];
    for &j in jobs {
        if !all.contains(&j) {
            all.push(j);
        }
    }
    let res = sm::measure(b, (vdd, true), Path::new(STORE), &all, FINE).unwrap();
    for (p, s) in &res {
        assert!(s.conserved(1e-6), "{:?}: not conserved", p.error);
        assert!(s.drift().unwrap() < 1e-4, "{:?}: not settled", p.error);
    }
    sm::points(&res)
}

fn trim_run(
    e: &TrappedEnv,
    ph: usize,
    ppm: f64,
    err: f64,
    seed: u64,
) -> Vec<recant_spice::bank_trap_run::TrapCycle> {
    let r = Trapped {
        tools: e.ctx.bench.tools(),
        temp: e.ctx.bench.setup.temp,
        design: &e.trapped,
        timing: &e.ctx.timing,
        ph,
        split: &e.reduced[ph],
        source: &e.sources[ph],
        trim: Some(Trim { err, rs: 0.0 }),
    };
    let seq = tr::order(e.sources[ph].len(), CYCLES, 0x426 + seed);
    tr::run(&r, ppm, &seq, TRAP.as_ref()).unwrap()
}

fn dir10(e: &TrappedEnv) -> ([[Even; TICKS]; 2], f64) {
    let (ppm, trim) = (
        286.0,
        tco::directional_trim(286.0, 0.25, BIAS_12_PCT, PREBIAS_PPM),
    );
    let specs: Vec<_> = (0..3)
        .map(|seed| CapJobSpec {
            env_idx: 0,
            tag: "10MHz dir +286+25%",
            ph: 2,
            ppm,
            trim,
            seed,
        })
        .collect();
    let done = tco::run_cap_jobs(
        std::slice::from_ref(e),
        &specs,
        CYCLES,
        0x478,
        WORKERS,
        TRAP.as_ref(),
    )
    .unwrap();
    let code = tc::pick_code(&e.trapped, e.bank, &e.sw, ppm, trim);
    let (act, pl) = (
        CapAct::new(e.bank, &e.sw, code),
        tc::drifted_plant(&e.trapped, ppm, trim.prebias_ppm),
    );
    let sts: Vec<_> = done
        .iter()
        .map(|cy| {
            let tc: Vec<_> = cy.iter().map(TrapCapCycle::as_trap_cycle).collect();
            rl::steady(&tc, STEADY)
        })
        .collect();
    let es = |worst: bool| {
        let mut v = e.model_evens(&pl, act);
        let x: Vec<[Cx; 3]> = sts
            .iter()
            .map(|s| if worst { s.worst } else { s.mean })
            .collect();
        v[2] = be::even_of(rl::largest(&x), e.trapped.pick.vdd);
        v
    };
    let phi2 = done
        .iter()
        .map(|cy| {
            let (m, s) = rl::steady_cap_loss(cy, STEADY);
            m + s
        })
        .sum::<f64>()
        / 3.0;
    let loss8: f64 = (0..TICKS)
        .map(|p| {
            if p == 2 {
                phi2
            } else {
                let (m, s) =
                    tc::trap_cap_loss(&e.trapped, &pl, act, e.model_phasors(&pl, act, p).0);
                m + s
            }
        })
        .sum();
    let base: f64 = (0..TICKS)
        .map(|p| {
            (0..3u64)
                .map(|sd| rl::steady_trap_loss(&trim_run(e, p, 0.0, READING_ERROR, sd), STEADY))
                .sum::<f64>()
                / 3.0
        })
        .sum();
    ([es(false), es(true)], loss8 - base)
}

fn eval_g_table(
    label: &str,
    ramp: f64,
    lvt: &[Point],
    sram: &[Point],
    gb: &GBase,
    delivered: &[f64; TICKS],
    sets: &[(&str, [Even; TICKS], f64, f64, f64)], // name, set, db, kb, extra
) {
    eprintln!("### {label} steady cell (tick/3200) vs block (e.ctx after_waves=0) #142 G bounds:");
    let mut holds = [true; 8];
    for &(name, x, db, kb, extra) in sets {
        let gblk = gb.g(kb, db, extra);
        let mut g = Vec::new();
        for pts in [lvt, sram] {
            let [single, evens] = tg::rises(pts, ramp, &x).unwrap();
            let gs = RailGs::new(gb, &single, &evens, delivered, (db, kb), extra);
            let (cr, cell) = (
                rl::costliest(&single).1,
                rl::delivered_share(&evens, delivered).1,
            );
            g.extend([
                gs.costliest.1,
                gs.cell,
                bctl::of_rise_at(gb, cr, db, extra),
                bctl::of_rise_at(gb, cell, db, extra),
            ]);
        }
        for (k, gk) in g.iter().enumerate() {
            holds[k] &= bctl::holds(*gk, gblk);
        }
        let s: Vec<String> = g
            .iter()
            .map(|k| format!("{:.3}/{:.3}", k[0][0], k[1][0]))
            .collect();
        eprintln!(
            "  | {name:24} | blk {:.3}/{:.3} | {} |",
            gblk[0][0],
            gblk[1][0],
            s.join(" | ")
        );
    }
    eprintln!("  steady #142 bounds (LVT*4, SRAM*4): holds={holds:?}");
    let want = if label.starts_with("10") {
        [true, true, true, true, true, false, true, true]
    } else {
        [true, true, true, true, false, false, false, false]
    };
    assert_eq!(holds, want, "{label} steady #142 bounds mismatch");
}

fn trap486_sets(e: &TrappedEnv) -> Vec<(String, [Even; TICKS], f64)> {
    let vdd = e.trapped.pick.vdd;
    let cases = [
        ("no drift", 0.0, READING_ERROR),
        ("-286 high", -286.0, READING_ERROR),
        ("-286 low", -286.0, -READING_ERROR),
    ];
    let st: Vec<Vec<Vec<_>>> = (0..TICKS)
        .map(|p| {
            cases
                .iter()
                .map(|&(_, ppm, err)| {
                    (0..3u64)
                        .map(|sd| rl::steady(&trim_run(e, p, ppm, err, sd), STEADY))
                        .collect()
                })
                .collect()
        })
        .collect();
    cases
        .iter()
        .enumerate()
        .flat_map(|(c, &(cname, _, _))| {
            let ev = |worst: bool| {
                std::array::from_fn(|p| {
                    let v: Vec<_> = st[p][c]
                        .iter()
                        .map(|s| if worst { s.worst } else { s.mean })
                        .collect();
                    be::even_of(rl::largest(&v), vdd)
                })
            };
            [
                (format!("#486 {cname} mean"), ev(false), 0.0),
                (format!("#486 {cname} worst"), ev(true), 0.0),
            ]
        })
        .collect()
}

fn print_prices(
    label: &str,
    ramp: f64,
    lvt_pts: &[Point],
    sram_pts: &[Point],
    delivered: &[f64; TICKS],
    sets: &[(String, [Even; TICKS], f64)],
) {
    let two_l = ms::rise_of(lvt_pts, ramp, Error::Phase(3, 2.0)).unwrap();
    let two_s = ms::rise_of(sram_pts, ramp, Error::Phase(3, 2.0)).unwrap();
    eprintln!(
        "### {label} steady bench prices (tick/3200, LVT 2deg={:.4} pt, SRAM 2deg={:.4} pt):",
        100.0 * two_l,
        100.0 * two_s
    );
    for (name, x, _) in sets {
        let lp = bctl::predicted(&tg::rises(lvt_pts, ramp, x).unwrap()[1], delivered);
        let sp = bctl::predicted(&tg::rises(sram_pts, ramp, x).unwrap()[1], delivered);
        eprintln!(
            "  | {name:22} | LVT {:+.4} pt ({:+.3}x) | SRAM {:+.4} pt ({:+.3}x) |",
            100.0 * lp,
            lp / two_l,
            100.0 * sp,
            sp / two_s,
        );
    }
}

type GRow<'a> = (&'a str, [Even; TICKS], f64, f64, f64);

fn g_rows_for<'a>(
    tools: &Path,
    mhz_idx: usize,
    e: &TrappedEnv,
    blks: &[recant_spice::bank_cosim_jobs::Block],
    sets: &'a [(String, [Even; TICKS], f64)],
) -> (GBase, Vec<GRow<'a>>) {
    let rp = ph::measure(e.ctx, COSIM.as_ref(), blks, &[Pattern::Random], 6).unwrap();
    let mut tc = Ctx::new(tools, COSIM.as_ref(), mhz_idx).unwrap();
    tc.design = e.trapped.clone();
    let rt = ph::measure(&tc, COSIM.as_ref(), blks, &[Pattern::Random], 6).unwrap();
    let drs = [Drivers::Each, Drivers::Shared];
    let vdd = e.trapped.pick.vdd;
    let gb = GBase {
        base: drs.map(|d| {
            cost::loss_per_op(
                e.kept0,
                e.del0,
                ph::of_rails(&e.ctx.design, &rp[0].cycles, d).eta,
            )
        }),
        eta: drs.map(|d| ph::of_rails(&e.trapped, &rt[0].cycles, d).eta),
        kept0: e.kept0,
        del0: e.del0,
        ct_v2: TICKS as f64 * (e.trapped.c0() + C_REF) * vdd * vdd,
    };
    let timings: Vec<_> = sets
        .iter()
        .map(|(_, x, _)| e.ctx.timing.with_shape(Shape::Evens(e.trapped.bank, *x)))
        .collect();
    let cblks = e
        .ctx
        .blocks_at(COSIM.as_ref(), Pattern::Random, &timings)
        .unwrap();
    let rows: Vec<GRow<'a>> = sets
        .iter()
        .zip(&cblks)
        .filter(|(_, b)| b.outcome.functional())
        .map(|((n, x, ex), b)| {
            let (db, kb) = rl::block_energy(b);
            (n.as_str(), *x, db, kb, *ex)
        })
        .collect();
    assert_eq!(rows.len(), sets.len(), "a block run failed logic");
    (gb, rows)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_steady_prices_ten_mhz() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let lvt_b = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram_b = &plain.bench;
    let sw = tco::measure_corner_switch(
        sram_b.tools(),
        &sram_b.setup.pair.nmos,
        CONTACT_OHM_FIN,
        0.70,
        25.0,
        Some(TRAP.as_ref()),
    )
    .unwrap()
    .sw;
    let e = TrappedEnv::build(&plain, COSIM.as_ref(), CM, sw, &DEFAULT_BANK, false).unwrap();
    let vdd = e.trapped.pick.vdd;
    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let delivered = rl::rail_delivered(block_of(&blks, Pattern::Random));
    let (real, extra) = dir10(&e);
    let s = real[1];

    let mut sets: Vec<(String, [Even; TICKS], f64)> = vec![
        ("dir10 mean".into(), real[0], extra),
        ("dir10 worst-k2".into(), real[1], extra),
    ];
    let (u, w) = (s[2], s[5]);
    for &k in &SCALES {
        sets.push((format!("10M phi2 x{k}"), bctl::uniform(u, k), extra));
    }
    sets.push(("10M phi5 x8".into(), bctl::uniform(w, 8.0), extra));
    sets.push(("10M S x8".into(), bctl::scaled(&s, 8.0), extra));
    sets.extend(trap486_sets(&e));

    // bank_even & bank_balance sets (none, copies 0,4, copies 0,2,4,6, balanced)
    let bal = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap().balanced();
    let bal_blks = bal.blocks(COSIM.as_ref()).unwrap();
    let pe = ph::measure(&plain, COSIM.as_ref(), &blks, &[Pattern::Random], 20).unwrap();
    let reps = pe[0].rails[0].split.replicas;
    let make_res = |rails: &[Vec<BlockCycle>], r| -> [Even; TICKS] {
        std::array::from_fn(|p| {
            let mc = bc::mean_current(&rails[p]);
            let sp = Split::sharing(&plain.design, mc[1], plain.stage.tau, r);
            be::even_of(
                EVENS.map(|k| {
                    be::voltage(
                        be::rail_y(&plain.design, &sp, plain.stage.tau, &[], k),
                        r,
                        mc[k],
                    )
                }),
                vdd,
            )
        })
    };
    let rp = &block_of(&blks, Pattern::Random).rails;
    let rb = &block_of(&bal_blks, Pattern::Random).rails;
    for (lbl, rs) in [
        ("bank_even none", make_res(rp, reps)),
        ("bank_even 0,4", make_res(&be::rotated(rp, &[0, 4]), reps)),
        (
            "bank_even 0,2,4,6",
            make_res(&be::rotated(rp, &[0, 2, 4, 6]), reps),
        ),
        ("bank_balance", make_res(rb, reps)),
    ] {
        sets.push((lbl.into(), rs, 0.0));
    }

    let ramp = RAMPS[0];
    let bj: Vec<_> = sets
        .iter()
        .flat_map(|(_, x, _)| tg::bench_jobs(ramp, x))
        .collect();
    let (lvt_pts, sram_pts) = (
        steady_bench(&lvt_b, VDD, ramp, &bj),
        steady_bench(sram_b, 0.70, ramp, &bj),
    );
    print_prices("10 MHz", ramp, &lvt_pts, &sram_pts, &delivered, &sets);
    let check_sets: Vec<_> = sets[..8].to_vec();
    let (gb, g_rows) = g_rows_for(&tools, 0, &e, &blks, &check_sets);
    eval_g_table(
        "10 MHz", ramp, &lvt_pts, &sram_pts, &gb, &delivered, &g_rows,
    );
    let mut ctl_pairs_l = Vec::new();
    let mut ctl_pairs_s = Vec::new();
    for (n, x, _db, kb, _) in &g_rows[2..] {
        let br = bctl::block_rise(*kb, e.kept0, e.del0);
        let lp = bctl::predicted(&tg::rises(&lvt_pts, ramp, x).unwrap()[1], &delivered);
        let sp = bctl::predicted(&tg::rises(&sram_pts, ramp, x).unwrap()[1], &delivered);
        eprintln!(
            "  control {n}: blk={:+.4} LVT={:+.4} SRAM={:+.4}",
            100.0 * br,
            100.0 * lp,
            100.0 * sp
        );
        ctl_pairs_l.push(Pair {
            block: br,
            price: lp,
        });
        ctl_pairs_s.push(Pair {
            block: br,
            price: sp,
        });
    }
    let (vl, vs) = (Verdict::of(&ctl_pairs_l), Verdict::of(&ctl_pairs_s));
    eprintln!(
        "  10 MHz control steady verdict: LVT predicts={} ({}/{}), SRAM predicts={} ({}/{})",
        vl.predicts(),
        vl.agree,
        vl.resolved,
        vs.predicts(),
        vs.agree,
        vs.resolved
    );
    assert!(!vl.predicts() && !vs.predicts());
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_steady_prices_one_mhz() {
    let tools = asap7::tools_dir();
    let mut cache = Cache::open(Some(Path::new(COSIM).join("bench.tsv"))).unwrap();
    let b_tt = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let sw = tco::measure_corner_switch(
        b_tt.tools(),
        &b_tt.setup.pair.nmos,
        CONTACT_OHM_FIN,
        0.60,
        25.0,
        Some(TRAP.as_ref()),
    )
    .unwrap()
    .sw;
    let plain = Ctx::new(&tools, COSIM.as_ref(), 1).unwrap();
    let e = TrappedEnv::build(&plain, COSIM.as_ref(), CM, sw, &CORNER_SAFE_BANK, false).unwrap();
    let vdd = e.trapped.pick.vdd;
    let mut st: Vec<Vec<Vec<rl::Steady>>> = vec![vec![Vec::new(); TICKS]; 2];
    let mut loss = [[0.0; TICKS]; 2];
    for (ci, (s_ci, l_ci)) in st.iter_mut().zip(&mut loss).enumerate() {
        for p in 0..TICKS {
            for s in 0..om::seeds(p) {
                let cy = om::cap_run(&e, (ci, p, s), TRAP.as_ref()).unwrap();
                let (mot, swl) = rl::steady_cap_loss(&cy, STEADY);
                l_ci[p] += (mot + swl) / om::seeds(p) as f64;
                s_ci[p].push(om::steady_of(&cy));
            }
        }
    }
    let base_sp: f64 = (0..TICKS)
        .map(|p| rl::steady_trap_loss(&om::ideal_run(&e, p, 0, TRAP.as_ref()).unwrap(), STEADY))
        .sum();
    let extra = |ci: usize| loss[ci].iter().sum::<f64>() - base_sp;
    let es = |ci: usize, w: bool| om::vectors(&st[ci], w, vdd);
    let s = es(1, true);
    let (u, w) = (s[2], s[5]);
    let mut sets: Vec<(String, [Even; TICKS], f64)> = vec![
        ("#494 c0 mean".into(), es(0, false), extra(0)),
        ("#494 c0 worst".into(), es(0, true), extra(0)),
        ("#494 c1 mean".into(), es(1, false), extra(1)),
        ("#494 c1 worst".into(), es(1, true), extra(1)),
    ];
    for &k in &SCALES {
        sets.push((format!("1M phi2 x{k}"), bctl::uniform(u, k), extra(1)));
    }
    sets.push(("1M phi5 x8".into(), bctl::uniform(w, 8.0), extra(1)));
    sets.push(("1M S x8".into(), bctl::scaled(&s, 8.0), extra(1)));

    let lvt_b = Bench::load(&tools, FLAVOR).unwrap().of_family(Family::Lal2);
    let sram_b = &e.ctx.bench;
    let ramp = RAMPS[1];
    let bj: Vec<_> = sets
        .iter()
        .flat_map(|(_, x, _)| tg::bench_jobs(ramp, x))
        .collect();
    let (lvt_pts, sram_pts) = (
        steady_bench(&lvt_b, VDD, ramp, &bj),
        steady_bench(sram_b, 0.60, ramp, &bj),
    );

    let blks = e.ctx.blocks(COSIM.as_ref()).unwrap();
    let delivered = rl::rail_delivered(block_of(&blks, Pattern::Random));
    print_prices("1 MHz", ramp, &lvt_pts, &sram_pts, &delivered, &sets);
    let (gb, g_rows) = g_rows_for(&tools, 1, &e, &blks, &sets);
    eval_g_table("1 MHz", ramp, &lvt_pts, &sram_pts, &gb, &delivered, &g_rows);
}
