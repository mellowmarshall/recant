//! Goal 4 of issue #524:
//! 1. Envelope-model hold tuning ONLY on disjoint model seed sets
//!    (`model426`, `model453` -> 60 runs stage 1; all 5 model sets
//!    `model426..holdout474` -> 150 runs stage 2) against `SRAM_070`
//!    (`10 MHz`) and `SRAM_060` (`1 MHz`).
//! 2. Frozen unseen ngspice verification on `seeds 15..17` (`k + 5 * SEEDS`)
//!    never touched during tuning, judged against Goal 1's pre-registered rule
//!    (`>= 12/15` at `PRIMARY_JOINT_SHARE = 0.15`, `longest_out <= 100` cycles,
//!    plus `STRICT_OWN_SHARE` `[0.114, 0.140]` audit).

use recant_spice::asap7;
use recant_spice::bank::Design;
use recant_spice::bank_anchor::{STRICT_OWN_SHARE, share_stats};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margins as ms;
use recant_spice::bank_relock::{Law, READING_ERROR, tail};
use recant_spice::bank_relock_model as model;
use recant_spice::bank_settle::{GUARDED, SETTLE, Schedule, Settle, WEIGHTS};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::{CASES, Case};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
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

fn law(e: f64) -> Law {
    Law {
        scaled: true,
        ff: Some(e),
        turn: true,
        env: true,
    }
}

fn cases() -> Vec<(Case, f64)> {
    vec![
        (CASES[2], READING_ERROR),
        (CASES[2], -READING_ERROR),
        (CASES[1], READING_ERROR),
        (CASES[1], -READING_ERROR),
        (CASES[0], READING_ERROR),
    ]
}

fn model_seed(set: &str, name: &str, k: usize) -> u64 {
    format!("{set} {name} {k}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

#[allow(clippy::too_many_arguments)]
fn eval_model_par(
    d: &Design,
    tau: f64,
    dev: ms::Device,
    strict_share: f64,
    sched: Schedule,
    cycles: usize,
    jobs: &[(Case, f64, u64)],
    workers: usize,
) -> (usize, usize, usize, usize, usize, f64) {
    let strict_dev = ms::Device {
        joint: strict_share,
        ..dev
    };
    let next = AtomicUsize::new(0);
    let rows = Mutex::new(Vec::with_capacity(jobs.len()));
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(ref c, e, sd)) = jobs.get(i) else {
                        break;
                    };
                    let l = law(e);
                    let cy = model::run(d, tau, c, (&LOOP, &l, &sched), (cycles, sd));
                    let t_dev = tail(d, &cy, LOOP.m, &dev);
                    let ss = share_stats(d, &cy, &strict_dev, 1024);
                    rows.lock().unwrap().push((
                        t_dev.within,
                        t_dev.longest,
                        ss.within_dev,
                        t_dev.lock.is_some_and(|x| x.1 == 0),
                        ss.max_share,
                    ));
                }
            }));
        }
    });
    let r = rows.into_inner().unwrap();
    let hold_ok = r.iter().filter(|x| x.0 == 1024).count();
    let strict_ok = r.iter().filter(|x| x.2 == 1024).count();
    let longest_out = r.iter().map(|x| x.1).max().unwrap_or(0);
    let min_in = r.iter().map(|x| x.0).min().unwrap_or(0);
    let relock_ok = r.iter().filter(|x| x.3).count();
    let max_max = r.iter().map(|x| x.4).fold(0.0f64, f64::max);
    (hold_ok, longest_out, min_in, strict_ok, relock_ok, max_max)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); envelope model sweep on disjoint model seeds"]
fn goal4_model_tune_and_audit() {
    let stage1_jobs: Vec<_> = MODEL_SETS[..2]
        .iter()
        .flat_map(|&ms_name| {
            cases()
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();
    let all_jobs: Vec<_> = MODEL_SETS
        .iter()
        .flat_map(|&ms_name| {
            cases()
                .into_iter()
                .flat_map(move |(c, e)| (0..6).map(move |k| (c, e, model_seed(ms_name, c.name, k))))
        })
        .collect();

    for (pick, label, dev, strict) in [
        (0, "10 MHz SRAM 0.70 V", ms::SRAM_070, STRICT_OWN_SHARE[0]),
        (1, "1 MHz SRAM 0.60 V", ms::SRAM_060, STRICT_OWN_SHARE[1]),
    ] {
        let cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
        let (d, tau) = (&cx.design, cx.stage.tau);
        let mut cands = Vec::new();
        for &scale in &[0.125, 0.15, 0.1875, 0.25] {
            for &on in &[0.25, 0.375] {
                for &off in &[0.5, 0.625] {
                    let s = Settle {
                        window: 16,
                        on,
                        off,
                        scale,
                    };
                    for w in [
                        WEIGHTS,
                        [2.0, 0.5, 0.5, 0.625, 0.5],
                        [1.5, 0.4, 0.4, 0.5, 0.5],
                    ] {
                        cands.push((s, w));
                    }
                }
            }
        }
        let next = AtomicUsize::new(0);
        let out = Mutex::new(Vec::with_capacity(cands.len()));
        std::thread::scope(|sc| {
            for _ in 0..12 {
                sc.spawn(recant_meter::carry(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(s, w)) = cands.get(i) else {
                            break;
                        };
                        let r = eval_model_par(
                            d,
                            tau,
                            dev,
                            strict,
                            Schedule::Guarded(s, w),
                            6144,
                            &stage1_jobs,
                            1,
                        );
                        out.lock().unwrap().push((r, s, w));
                    }
                }));
            }
        });
        let mut s1 = out.into_inner().unwrap();
        s1.sort_by(|a, b| {
            b.0.0
                .cmp(&a.0.0)
                .then(a.0.1.cmp(&b.0.1))
                .then(b.0.3.cmp(&a.0.3))
                .then(a.0.5.total_cmp(&b.0.5))
        });

        eprintln!("=== {label} [model] 150-run audit (all 5 model sets) ===");
        let u4 = eval_model_par(d, tau, dev, strict, Schedule::None, 4096, &all_jobs, 12);
        eprintln!(
            "  unheld 4096                     : hold_0.15={:3}/150 longest={:4} relock_ok={:3}/150 max_s={:.4}",
            u4.0, u4.1, u4.4, u4.5
        );
        let want_old = [[0, 13, 109, 100], [0, 32, 101, 107]][pick];
        for (i, (tag, sched)) in [
            ("none 6144", Schedule::None),
            ("#426 State(SETTLE)", Schedule::State(SETTLE)),
            (
                "#453 Graded(SETTLE, WEIGHTS)",
                Schedule::Graded(SETTLE, WEIGHTS),
            ),
            (
                "#474 Guarded(GUARDED, WEIGHTS)",
                Schedule::Guarded(GUARDED, WEIGHTS),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let r = eval_model_par(d, tau, dev, strict, sched, 6144, &all_jobs, 12);
            eprintln!(
                "  {tag:32}: hold_0.15={:3}/150 longest={:4} min_in={:4} strict({strict:.3})={:3}/150 max_s={:.4}",
                r.0, r.1, r.2, r.3, r.5
            );
            assert_eq!(r.0, want_old[i], "{label} {tag}");
        }
        eprintln!("  -- Top 8 Stage-1 candidates evaluated on all 150 runs --");
        let mut s2 = Vec::new();
        for (r1, s, w) in s1.iter().take(8) {
            let r = eval_model_par(
                d,
                tau,
                dev,
                strict,
                Schedule::Guarded(*s, *w),
                6144,
                &all_jobs,
                12,
            );
            eprintln!(
                "  150: hold_0.15={:3}/150 longest={:4} strict={:3}/150 min_in={:4} max_s={:.4} (s1={}/60 l={}) | sc={} on={} off={} w={w:?}",
                r.0, r.1, r.3, r.2, r.5, r1.0, r1.1, s.scale, s.on, s.off
            );
            s2.push((r, *s, *w));
        }
        // Selection rule: best hold_0.15 among top-8 Stage-1 candidates with Stage-2 longest <= 100
        let picked = s2
            .iter()
            .filter(|(r, _, _)| r.1 <= 100)
            .max_by(|a, b| {
                a.0.0
                    .cmp(&b.0.0)
                    .then(b.0.1.cmp(&a.0.1))
                    .then(a.0.3.cmp(&b.0.3))
                    .then(b.0.5.total_cmp(&a.0.5))
            })
            .expect("a candidate with longest <= 100");
        let want_g = if pick == 0 {
            (GUARDED_070, WEIGHTS_070)
        } else {
            (GUARDED_060, WEIGHTS_060)
        };
        assert_eq!(
            (picked.1, picked.2),
            want_g,
            "{label}: selection rule mismatch"
        );
        assert_eq!(picked.0.0, 145, "{label}: model score");
        assert_eq!(picked.0.1, [96, 100][pick], "{label}: model longest");
        assert_eq!(picked.0.3, [115, 142][pick], "{label}: model strict");
        assert!((picked.0.5 - [0.1800, 0.1659][pick]).abs() < 1e-4);
    }
}

use recant_spice::bank_anchor::{
    GUARDED_060, GUARDED_070, PRIMARY_JOINT_SHARE, WEIGHTS_060, WEIGHTS_070,
};
use recant_spice::bank_relock::tail as slow_tail;
use recant_spice::bank_slow_run::{self as sr, Looped, Plant};

const SLOW_STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow");
const UNSEEN_SEEDS: [usize; 3] = [15, 16, 17];

fn run_seed(c: &Case, s: &Slow, law: &Law, k: usize) -> u64 {
    format!("{} {s:?} {law:?} seed {k}", c.name)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

fn verify_ngspice(
    pick: usize,
    label: &str,
    dev: ms::Device,
    strict_share: f64,
    sched: Schedule,
    cycles: usize,
    require_frozen_pass: bool,
) {
    let cx = Ctx::new(&asap7::tools_dir(), COSIM.as_ref(), pick).unwrap();
    let d = &cx.design;
    let jobs: Vec<(Case, f64, usize)> = cases()
        .into_iter()
        .flat_map(|(c, e)| UNSEEN_SEEDS.into_iter().map(move |k| (c, e, k)))
        .collect();
    assert_eq!(jobs.len(), 15);
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![None; jobs.len()]);
    let p = Plant {
        tools: cx.bench.tools(),
        temp: cx.bench.setup.temp,
        design: d,
        timing: &cx.timing,
        ph: recant_spice::bank_cosim::PHASE,
        tau: cx.stage.tau,
    };
    std::thread::scope(|sc| {
        for _ in 0..2 {
            sc.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(ref c, e, k)) = jobs.get(i) else {
                        break;
                    };
                    let l = law(e);
                    let sd = run_seed(c, &LOOP, &l, k);
                    let r = sr::run_held(
                        &p,
                        c,
                        (&LOOP, &l, &sched),
                        (cycles, sd),
                        SLOW_STORE.as_ref(),
                    );
                    out.lock().unwrap()[i] = Some(r);
                }
            }));
        }
    });
    let strict_dev = ms::Device {
        joint: strict_share,
        ..dev
    };
    let mut pass_015 = 0usize;
    let mut pass_strict = 0usize;
    let mut pass_relock = 0usize;
    let mut longest_out = 0usize;
    let mut max_share = 0.0f64;
    let mut fails = Vec::new();
    for ((c, e, k), r) in jobs.iter().zip(out.into_inner().unwrap()) {
        let lo: Looped = r.expect("job ran").unwrap();
        let t = slow_tail(d, &lo.cycles, LOOP.m, &dev);
        let ss = share_stats(d, &lo.cycles, &strict_dev, 1024);
        if t.within == 1024 {
            pass_015 += 1;
        } else {
            fails.push(format!(
                "{} ff {e:+} seed {k}: {}/1024 (longest {})",
                c.name, t.within, t.longest
            ));
        }
        if ss.within_dev == 1024 {
            pass_strict += 1;
        }
        if t.lock.is_some_and(|x| x.1 == 0) {
            pass_relock += 1;
        }
        longest_out = longest_out.max(t.longest);
        max_share = max_share.max(ss.max_share);
        eprintln!(
            "  [{label}] {} | ff {e:+.2} | seed {k} | held={:?} | joint({PRIMARY_JOINT_SHARE})={}/1024 longest={} | strict({strict_share:.3})={}/1024 | max_s={:.4} p99={:.4}",
            c.name, lo.held, t.within, t.longest, ss.within_dev, ss.max_share, ss.p99_share
        );
    }
    eprintln!(
        "=== {label} unseen seeds 15..17 summary ({cycles} cy): pass_0.15={pass_015}/15 longest_out={longest_out} strict({strict_share:.3})={pass_strict}/15 relock_ok={pass_relock}/15 max_share={max_share:.4} | fails={fails:?} ==="
    );
    if require_frozen_pass {
        assert!(
            pass_015 >= 12 && longest_out <= 100,
            "{label}: failed Goal 1 pre-registered criterion (>=12/15 and longest_out<=100): pass={pass_015}/15 longest_out={longest_out} fails={fails:?}"
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal4_unseen_ten_mhz() {
    verify_ngspice(
        0,
        "10 MHz SRAM 0.70 V",
        ms::SRAM_070,
        STRICT_OWN_SHARE[0],
        Schedule::Guarded(GUARDED_070, WEIGHTS_070),
        6144,
        true,
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal4_unseen_one_mhz_unheld() {
    verify_ngspice(
        1,
        "1 MHz SRAM 0.60 V unheld",
        ms::SRAM_060,
        STRICT_OWN_SHARE[1],
        Schedule::None,
        4096,
        false,
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn goal4_unseen_one_mhz_held() {
    verify_ngspice(
        1,
        "1 MHz SRAM 0.60 V",
        ms::SRAM_060,
        STRICT_OWN_SHARE[1],
        Schedule::Guarded(GUARDED_060, WEIGHTS_060),
        6144,
        true,
    );
}

#[test]
fn goal4_frozen_split_and_unseen_seeds_disjoint() {
    use recant_spice::bank_anchor::{
        FROZEN_EVEN_BUDGET, GUARDED_060, GUARDED_070, JOINT_CURVE_WORST, PRIMARY_JOINT_SHARE,
        WEIGHTS_060, WEIGHTS_070,
    };
    let mut model_seeds = std::collections::BTreeSet::new();
    for c in CASES {
        for ms_name in MODEL_SETS {
            for k in 0..6usize {
                assert!(model_seeds.insert((model_seed(ms_name, c.name, k), c.name)));
            }
        }
    }
    for c in cases() {
        for k in UNSEEN_SEEDS {
            let sd = run_seed(&c.0, &LOOP, &law(c.1), k);
            assert!(
                !model_seeds.contains(&(sd, c.0.name)),
                "unseen seed collides with model"
            );
            assert!(k >= 15);
        }
    }
    assert_eq!(FROZEN_EVEN_BUDGET, [0.50, 0.45]);
    assert_eq!(PRIMARY_JOINT_SHARE, 0.15);
    assert!(JOINT_CURVE_WORST[0][1] + FROZEN_EVEN_BUDGET[0] > 1.0);
    assert!(JOINT_CURVE_WORST[1][1] + FROZEN_EVEN_BUDGET[1] > 1.0);
    assert_eq!(GUARDED_070.window, 16);
    assert_eq!(GUARDED_060.window, 16);
    const { assert!(WEIGHTS_070[0] > WEIGHTS_070[1] && WEIGHTS_060[0] > WEIGHTS_060[1]) };
}
