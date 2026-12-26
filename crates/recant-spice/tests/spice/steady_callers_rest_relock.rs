use recant_spice::{
    asap7,
    bank::Design,
    bank_anchor::{STRICT_OWN_SHARE, share_stats},
    bank_cosim_jobs::Ctx,
    bank_margins as ms,
    bank_relock::{Law, READING_ERROR, tail},
    bank_relock_model as model,
    bank_settle::{GUARDED, SETTLE, Schedule, WEIGHTS, guarded_for},
    bank_slow::{SLOW, Slow},
    bank_slow_run::CASES,
};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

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
    for (pick, label, dev, strict) in [
        (0, "10 MHz SRAM 0.70 V", ms::SRAM_070, STRICT_OWN_SHARE[0]),
        (1, "1 MHz SRAM 0.60 V", ms::SRAM_060, STRICT_OWN_SHARE[1]),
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
            ("#524 Guarded(pick)", guarded_for(d), 6144),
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
