//! Goal 3 caller steady checks of issue #524:
//! - `bank_relock_sweep` judged on `SRAM_070` / `SRAM_060` (150 disjoint model runs)
//! - `#269` (`lal2_report`) remaining ramps (`100 ps, 1 ns, 20 ns, 30 ns, 50 ns`) & Lanczos `[7, 9, 11]`
//! - `#105` (`s2lal_sweep`) remaining 6 ramps (`10 ps, 20 ps, 50 ps, 200 ps, 500 ps, 2 ns`)
//! - `#274` (`lal2_clampgen`) `track` at SRAM picks & 4-cell steady table at `tick/3200` (`10 MHz 0.70 V`, `1 MHz 0.60 V`, `1 MHz 0.65 V`).

use recant_spice::asap7::{self, Flavor};
use recant_spice::bank::Design;
use recant_spice::bank_anchor::{
    GUARDED_060, GUARDED_070, STRICT_OWN_SHARE, WEIGHTS_060, WEIGHTS_070, share_stats,
};
use recant_spice::bank_card_key::model_text;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margins as ms;
use recant_spice::bank_relock::{Law, READING_ERROR, tail};
use recant_spice::bank_relock_model as model;
use recant_spice::bank_settle::{GUARDED, SETTLE, Schedule, WEIGHTS};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::CASES;
use recant_spice::bank_step::Step;
use recant_spice::cell_steady::{self, Steady};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::lal2_clampgen::{self as clampgen, FINS, SHARE};
use recant_spice::lal2_sweep::{CELL, FLAVOR, LANCZOS_ORDERS, RAMPS as LAL2_RAMPS, VDD};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_sweep::{Bench, RAMPS as S2_RAMPS};
use recant_spice::steady_picks as sp;
use recant_spice::vdd_flavor::{self as vf, Cond};
use recant_spice::vdd_flavor_pick::DATAPATH_CELLS;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const CALLERS_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-callers");
const PICKS_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/steady-picks");
const FINE: Step = Step::trap(3200);
const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};
const MODEL_SETS: [&str; 5] = [
    "model426",
    "model453",
    "holdout3",
    "holdout465",
    "holdout474",
];

fn model_seed(set: &str, name: &str, k: usize) -> u64 {
    format!("{set} {name} {k}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

fn eval_model_150(
    d: &Design,
    tau: f64,
    dev: ms::Device,
    strict: f64,
    sched: Schedule,
    cycles: usize,
) -> (usize, usize, usize, usize, f64) {
    let cases = [
        (CASES[2], READING_ERROR),
        (CASES[2], -READING_ERROR),
        (CASES[1], READING_ERROR),
        (CASES[1], -READING_ERROR),
        (CASES[0], READING_ERROR),
    ];
    let jobs: Vec<_> = MODEL_SETS
        .iter()
        .flat_map(|&ms_name| {
            cases
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let strict_dev = ms::Device {
        joint: strict,
        ..dev
    };
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(Vec::with_capacity(jobs.len()));
    std::thread::scope(|sc| {
        for _ in 0..8 {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(ref c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = Law {
                        scaled: true,
                        ff: Some(e),
                        turn: true,
                        env: true,
                    };
                    let cy = model::run(d, tau, c, (&LOOP, &l, &sched), (cycles, sd));
                    let t_dev = tail(d, &cy, LOOP.m, &dev);
                    let ss = share_stats(d, &cy, &strict_dev, 1024);
                    rows.lock().unwrap().push((
                        t_dev.within,
                        t_dev.longest,
                        ss.within_dev,
                        ss.max_share,
                    ));
                }
            }));
        }
    });
    let r = rows.into_inner().unwrap();
    let hold_ok = r.iter().filter(|x| x.0 == 1024).count();
    let longest = r.iter().map(|x| x.1).max().unwrap_or(0);
    let min_in = r.iter().map(|x| x.0).min().unwrap_or(0);
    let strict_ok = r.iter().filter(|x| x.2 == 1024).count();
    let max_s = r.iter().map(|x| x.3).fold(0.0f64, f64::max);
    (hold_ok, longest, min_in, strict_ok, max_s)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); envelope model sweep record on SRAM_070 and SRAM_060"]
fn goal3_relock_sweep_on_sram_picks() {
    for (pick, label, dev, strict, g_pick, w_pick) in [
        (
            0,
            "10 MHz SRAM 0.70 V",
            ms::SRAM_070,
            STRICT_OWN_SHARE[0],
            GUARDED_070,
            WEIGHTS_070,
        ),
        (
            1,
            "1 MHz SRAM 0.60 V",
            ms::SRAM_060,
            STRICT_OWN_SHARE[1],
            GUARDED_060,
            WEIGHTS_060,
        ),
    ] {
        let cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
        let (d, tau) = (&cx.design, cx.stage.tau);
        eprintln!("### {label} [model] 150-run record (model426..holdout474):");
        let want = [[0, 0, 13, 109, 100, 145], [0, 0, 32, 101, 107, 145]][pick];
        for (i, (tag, sched, cy)) in [
            ("none 4096", Schedule::None, 4096),
            ("none 6144", Schedule::None, 6144),
            ("#426 State(SETTLE)", Schedule::State(SETTLE), 6144),
            (
                "#453 Graded(SETTLE, WEIGHTS)",
                Schedule::Graded(SETTLE, WEIGHTS),
                6144,
            ),
            (
                "#474 Guarded(GUARDED, WEIGHTS)",
                Schedule::Guarded(GUARDED, WEIGHTS),
                6144,
            ),
            (
                "#524 Guarded(pick)",
                Schedule::Guarded(g_pick, w_pick),
                6144,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let (ok, l, mi, so, ms) = eval_model_150(d, tau, dev, strict, sched, cy);
            eprintln!(
                "  | {tag:28} | hold_0.15={ok:3}/150 | longest={l:4} | min_in={mi:4} | strict({strict:.3})={so:3}/150 | max_s={ms:.4} |"
            );
            assert_eq!(ok, want[i], "{label} {tag}");
            if tag == "#524 Guarded(pick)" {
                assert!(l <= 100);
            }
        }
    }
}

fn run_steady(b: &Bench, dir: &str, jobs: &[(Cell, Timing, usize)], workers: usize) -> Vec<Steady> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(&(cell, t, after)) = jobs.get(i) else {
                        break;
                    };
                    let r = cell_steady::measure_after(
                        b,
                        (cell, true),
                        dir.as_ref(),
                        (&t, &t),
                        (FINE, after),
                    );
                    out.lock().unwrap()[i] = Some(r);
                }
            }));
        }
    });
    let v: Vec<Steady> = out
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|x| x.unwrap().unwrap())
        .collect();
    for (s, &(c, t, a)) in v.iter().zip(jobs) {
        assert!(s.conserved(1e-6), "{c:?} {t:?}: not conserved");
        if a == 1 {
            assert!(s.drift().unwrap() < 1e-4, "{c:?} {t:?}: not settled");
        }
    }
    v
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_lal2_and_s2lal_remaining() {
    let b_lal2 = Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::Lal2);
    // Remaining ramps for #269 plain N=5,7,9,11 + Lanczos N=7,9,11 on all 7 LAL2_RAMPS
    let mut jobs = Vec::new();
    for &ramp in &LAL2_RAMPS {
        let t = Timing::new(VDD, ramp);
        for a in [0, 1] {
            jobs.push((CELL, t, a));
            if !matches!(ramp, 10e-9 | 100e-9) {
                for n in [5, 7, 9, 11] {
                    jobs.push((CELL, t.with_shape(Shape::Harmonic(Bank::ideal(n))), a));
                }
            }
            for n in LANCZOS_ORDERS {
                jobs.push((CELL, t.with_shape(Shape::Harmonic(Bank::lanczos(n))), a));
            }
        }
    }
    let res = run_steady(&b_lal2, CALLERS_STORE, &jobs, 2);
    let get = |t: Timing, a: usize| -> &Steady {
        let idx = jobs
            .iter()
            .position(|&(c, tt, aa)| c == CELL && tt == t && aa == a)
            .unwrap();
        &res[idx]
    };
    let loss = |s: &Steady, tr: &Steady| 100.0 * (s.per_op() - tr.per_op()) / tr.delivered();
    eprintln!(
        "### #269 remaining plain ramps & Lanczos (LVT 0.70 V buffer, tick/3200, pt of D: old -> steady):"
    );
    for &ramp in &LAL2_RAMPS {
        let t = Timing::new(VDD, ramp);
        if !matches!(ramp, 10e-9 | 100e-9) {
            for n in [5, 7, 9, 11] {
                let s = t.with_shape(Shape::Harmonic(Bank::ideal(n)));
                let (o, st) = (loss(get(s, 0), get(t, 0)), loss(get(s, 1), get(t, 1)));
                eprintln!(
                    "  | plain N={n:2} | ramp {ramp:e} | {o:+.4} -> {st:+.4} (Δ {:+.4}) |",
                    st - o
                );
            }
        }
        for n in LANCZOS_ORDERS {
            let s = t.with_shape(Shape::Harmonic(Bank::lanczos(n)));
            let (o, st) = (loss(get(s, 0), get(t, 0)), loss(get(s, 1), get(t, 1)));
            eprintln!(
                "  | lancz N={n:2} | ramp {ramp:e} | {o:+.4} -> {st:+.4} (Δ {:+.4}) |",
                st - o
            );
        }
    }

    // #105 remaining 6 ramps of S2LAL flat-top sine
    let b_s2 = Bench::load(&asap7::tools_dir(), FLAVOR)
        .unwrap()
        .of_family(Family::S2lal);
    let rem_ramps: Vec<f64> = S2_RAMPS
        .iter()
        .copied()
        .filter(|r| !matches!(*r, 100e-12 | 1e-9 | 5e-9))
        .collect();
    let mut s2_jobs = Vec::new();
    for &ramp in &rem_ramps {
        let t = Timing::new(0.7, ramp);
        for a in [0, 1] {
            s2_jobs.push((Cell::Buffer, t, a));
            s2_jobs.push((Cell::Buffer, t.with_shape(Shape::FlatTopSine), a));
        }
    }
    let s2_res = run_steady(&b_s2, CALLERS_STORE, &s2_jobs, 2);
    eprintln!(
        "### #105 remaining 6 ramps (S2LAL buffer LVT 0.70 V, tick/3200, aJ: old -> steady):"
    );
    for (i, &ramp) in rem_ramps.iter().enumerate() {
        let (to, so, ts, ss) = (
            &s2_res[4 * i],
            &s2_res[4 * i + 1],
            &s2_res[4 * i + 2],
            &s2_res[4 * i + 3],
        );
        eprintln!(
            "  | ramp {ramp:e} | sine {:.4} -> {:.4} (Δ {:+.4}) | trap {:.4} -> {:.4} |",
            so.per_op() * 1e18,
            ss.per_op() * 1e18,
            (ss.per_op() - so.per_op()) * 1e18,
            to.per_op() * 1e18,
            ts.per_op() * 1e18,
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal3_clampgen_track_and_picks_table() {
    std::fs::create_dir_all(PICKS_STORE).unwrap();
    let mut cache = Cache::open(Some(Path::new(PICKS_STORE).join("bench.tsv"))).unwrap();
    let tools = asap7::tools_dir();
    let b = vf::bench(&tools, &mut cache, Flavor::Sram, Cond::TYPICAL).unwrap();
    let (pair, cap) = (&b.setup.pair, b.setup.gate_cap);
    let card = model_text(b.tools()).unwrap();
    let fnv = |x: &str| {
        x.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, c| {
            (h ^ u64::from(c)).wrapping_mul(0x100_0000_01b3)
        })
    };
    let c_gates = clampgen::clamp_gates(pair);
    let load = (SHARE * c_gates) as f64 * cap;
    eprintln!(
        "### #274 lal2_clampgen track & per_gate at SRAM picks (TT 25 °C, window [T, 5T], step tmax=1/{:.0} ramp):",
        recant_spice::s2lal_bench::STEPS_PER_RAMP
    );
    for (label, vdd, ramp) in [
        ("10 MHz 0.70 V", 0.70, 10e-9),
        ("1 MHz 0.60 V", 0.60, 100e-9),
        ("1 MHz 0.65 V", 0.65, 100e-9),
    ] {
        let t = Timing::new(vdd, ramp);
        for fins in FINS {
            let dk = clampgen::deck(&pair.with_nfin(fins), &t, load, 1 + clampgen::HOLD);
            let ck = format!(
                "goal3 clampgen SRAM 25 C {vdd} {ramp:e} {fins}-fin share {SHARE} step {:.0} {:016x} {:016x}",
                recant_spice::s2lal_bench::STEPS_PER_RAMP,
                fnv(&dk),
                fnv(&card)
            );
            let vals = cache
                .numbers(&ck, || {
                    let g = clampgen::run(b.tools(), pair, 25.0, cap, &t, fins, SHARE)?;
                    Ok(vec![g.per_cycle(), g.per_gate(), g.track])
                })
                .unwrap();
            eprintln!(
                "  | {label} | {fins}-fin | gen {:.4} aJ | helper/gate {:.4} aJ | track {:.2}% |",
                vals[0] * 1e18,
                vals[1] * 1e18,
                100.0 * vals[2],
            );
        }
    }

    // 4-cell steady table (TT 25 °C, AFTER=1): Plain N=9, Lanczos N=9, Trapezoid at tick/3200
    // (plus tick/400 bridge for CSwap where Trapezoid hits Timestep too small at tick/3200).
    let plain = Shape::Harmonic(sp::bank());
    let lancz = Shape::Harmonic(Bank::lanczos(9));
    let pts = [
        ("10 MHz 0.70 V", 0.70, 10e-9),
        ("1 MHz 0.60 V", 0.60, 100e-9),
        ("1 MHz 0.65 V", 0.65, 100e-9),
    ];
    let check_m = |s: &Steady, tag: &str| {
        assert!(s.conserved(1e-6), "{tag} not conserved");
        assert!(s.drift().unwrap() < 1e-4, "{tag} drift");
    };
    eprintln!("### #274 4-cell steady table (SRAM TT 25 °C, tick/3200, AFTER=1, metered, aJ/op):");
    for &(label, vdd, ramp) in &pts {
        eprintln!("  -- {label} --");
        for &cell in &DATAPATH_CELLS {
            let tp = Timing::new(vdd, ramp).with_shape(plain);
            let tl = Timing::new(vdd, ramp).with_shape(lancz);
            let tt = Timing::new(vdd, ramp).with_shape(Shape::Trapezoid);
            let sp_res = cell_steady::measure_after(
                &b,
                (cell, true),
                PICKS_STORE.as_ref(),
                (&tp, &tp),
                (FINE, 1),
            )
            .unwrap();
            let sl_res = cell_steady::measure_after(
                &b,
                (cell, true),
                PICKS_STORE.as_ref(),
                (&tl, &tl),
                (FINE, 1),
            )
            .unwrap();
            check_m(&sp_res, &format!("{label} {cell:?} plain"));
            check_m(&sl_res, &format!("{label} {cell:?} lancz"));
            match cell_steady::measure_after(
                &b,
                (cell, true),
                PICKS_STORE.as_ref(),
                (&tt, &tt),
                (FINE, 1),
            ) {
                Ok(st) => {
                    check_m(&st, &format!("{label} {cell:?} trap"));
                    eprintln!(
                        "    | {:8} | trap {:.4} | plain {:.4} ({:+.4}) | lancz {:.4} ({:+.4}) | D {:.4} |",
                        cell.name(),
                        st.per_op() * 1e18,
                        sp_res.per_op() * 1e18,
                        (sp_res.per_op() - st.per_op()) * 1e18,
                        sl_res.per_op() * 1e18,
                        (sl_res.per_op() - st.per_op()) * 1e18,
                        st.delivered() * 1e18,
                    );
                }
                Err(e) => {
                    assert!(
                        cell == Cell::Cswap && e.contains("Timestep too small"),
                        "{label} {cell:?}: {e}"
                    );
                    let c400 = Step::trap(400);
                    let t400 = cell_steady::measure_after(
                        &b,
                        (cell, true),
                        PICKS_STORE.as_ref(),
                        (&tt, &tt),
                        (c400, 1),
                    );
                    let p400 = cell_steady::measure_after(
                        &b,
                        (cell, true),
                        PICKS_STORE.as_ref(),
                        (&tp, &tp),
                        (c400, 1),
                    )
                    .unwrap();
                    let l400 = cell_steady::measure_after(
                        &b,
                        (cell, true),
                        PICKS_STORE.as_ref(),
                        (&tl, &tl),
                        (c400, 1),
                    )
                    .unwrap();
                    check_m(&p400, &format!("{label} cswap 400 plain"));
                    check_m(&l400, &format!("{label} cswap 400 lancz"));
                    eprintln!(
                        "    | {:8} | trap3200=Err(tts) | plain3200 {:.4} | lancz3200 {:.4} | tick/400: trap {:?} plain {:.4} lancz {:.4} |",
                        cell.name(),
                        sp_res.per_op() * 1e18,
                        sl_res.per_op() * 1e18,
                        t400.as_ref()
                            .map(|x| {
                                check_m(x, "cswap 400 trap");
                                x.per_op() * 1e18
                            })
                            .map_err(|_| "Err"),
                        p400.per_op() * 1e18,
                        l400.per_op() * 1e18,
                    );
                }
            }
        }
    }
}

#[test]
fn steady_callers_rest_decks_are_periodic() {
    use recant_spice::devices::{Device, Pair};
    use recant_spice::s2lal_bench::Setup;
    use recant_spice::s2lal_load::Fanout;

    let d = |m: &str| Device {
        model: m.into(),
        l: 2.1e-8,
        nfin: 1,
    };
    let setup = Setup {
        pair: Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        },
        temp: 25.0,
        gate_cap: 1e-16,
        fanout: Fanout::Buffer,
        family: Family::Lal2,
    };
    for &n in &LANCZOS_ORDERS {
        let t = Timing::new(VDD, 10e-9).with_shape(Shape::Harmonic(Bank::lanczos(n)));
        let dk = cell_steady::deck(&setup, (CELL, true), (&t, &t), FINE);
        assert!(cell_steady::periodic(&dk, &t, &t).is_empty(), "lancz N={n}");
    }
    let s2 = Setup {
        family: Family::S2lal,
        pair: setup.pair.clone(),
        ..setup
    };
    let ft = Timing::new(0.70, 50e-9).with_shape(Shape::FlatTopSine);
    let dk = cell_steady::deck(&s2, (Cell::Buffer, true), (&ft, &ft), FINE);
    assert!(
        cell_steady::periodic(&dk, &ft, &ft).is_empty(),
        "FlatTopSine"
    );
    let sp_t = Timing::new(0.60, 100e-9).with_shape(Shape::Harmonic(sp::bank()));
    for &c in &DATAPATH_CELLS {
        let dc = cell_steady::deck_after(&setup, (c, true), (&sp_t, &sp_t), (FINE, 1));
        assert!(cell_steady::periodic(&dc, &sp_t, &sp_t).is_empty(), "{c:?}");
    }
}
