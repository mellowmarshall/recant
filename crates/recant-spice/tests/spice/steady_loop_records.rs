//! Issue #520's records of the rule as written (no band on #383's ladder;
//! recorded, not adopted): the stored loop runs of
//! `tests/bank_relock_turned.rs` judged under that rule's reading (d)
//! (`steady_lvt::AS_WRITTEN_D`, `A = 0.005 ×` the steady `LVT` rise), so
//! that `steady_lvt::LOOP_D_AS_WRITTEN` and `TURNED_AS_WRITTEN_D` come from
//! the store. The run lists and the noise seeds are those of
//! `tests/bank_relock_turned.rs` (copied: that file is the merged judge of
//! the code's devices and stays as it is). Every run is a stored one. Run with
//! `cargo test --release -p recant-spice --test steady_loop_records -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank_cosim as bc;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margins::Device;
use recant_spice::bank_relock::{Law, READING_ERROR, Tail, tail};
use recant_spice::bank_settle::{GUARDED, SETTLE, Schedule, WEIGHTS};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::{self as sr, CASES, Case, Looped, Plant};
use recant_spice::steady_lvt as sl;
use std::sync::Mutex;

const BENCH: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow");
const SEEDS: usize = 3;
const CYCLES: usize = 4096;
const WORKERS: usize = 2;
const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

fn law(e: f64) -> Law {
    Law {
        scaled: true,
        ff: Some(e),
        turn: true,
        env: true,
    }
}

type Run = (Case, Slow, f64, usize, usize, Schedule);

/// `tests/bank_relock_turned.rs`'s runs at M = 32.
fn runs() -> Vec<Run> {
    let mut g = Vec::new();
    for k in 0..SEEDS {
        for e in [READING_ERROR, -READING_ERROR] {
            g.push((CASES[2], LOOP, e, CYCLES, k, Schedule::None));
        }
        g.push((CASES[0], LOOP, READING_ERROR, CYCLES, k, Schedule::None));
        g.push((CASES[1], LOOP, READING_ERROR, CYCLES, k, Schedule::None));
    }
    for k in 0..SEEDS {
        g.push((CASES[1], LOOP, -READING_ERROR, CYCLES, k, Schedule::None));
    }
    g
}

/// `tests/bank_relock_turned.rs`'s noise seed of a run.
fn seed(c: &Case, s: &Slow, law: &Law, n: usize) -> u64 {
    let text = format!("{} {s:?} {law:?} seed {n}", c.name);
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The rule-as-written (d) device and the same with the 9th's amplitude at
/// `15 %` (#510's probe).
fn devices() -> [Device; 2] {
    let d = sl::AS_WRITTEN_D[0];
    let mut c = d;
    c.set[3].2 = 0.15;
    [d, c]
}

/// Each run of `runs` from the store, judged on both devices.
fn judge(runs: &[Run]) -> Vec<[Tail; 2]> {
    let cx = Ctx::new(&asap7::tools_dir(), BENCH.as_ref(), 0).unwrap();
    let d = &cx.design;
    let p = Plant {
        tools: cx.bench.tools(),
        temp: cx.bench.setup.temp,
        design: d,
        timing: &cx.timing,
        ph: bc::PHASE,
        tau: cx.stage.tau,
    };
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Looped>>> = Mutex::new(runs.iter().map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (p, next, done) = (&p, &next, &done);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some((c, sl, e, n, k, h)) = runs.get(i) else {
                        break;
                    };
                    let l = law(*e);
                    let r =
                        sr::run_held(p, c, (sl, &l, h), (*n, seed(c, sl, &l, *k)), STORE.as_ref());
                    done.lock().expect("the runs")[i] = Some(r.expect("a stored run"));
                }
            }));
        }
    });
    let devs = devices();
    done.into_inner()
        .expect("the runs")
        .into_iter()
        .map(|r| {
            let cy = r.expect("every run").cycles;
            devs.each_ref().map(|dev| tail(d, &cy, LOOP.m, dev))
        })
        .collect()
}

/// The hold tests' run lists, in `LOOP_D_AS_WRITTEN`'s order.
fn hold_runs() -> [Vec<Run>; 4] {
    let with = |k0: usize, h: Schedule, f: &dyn Fn(&Run) -> bool| -> Vec<Run> {
        runs()
            .into_iter()
            .filter(|r| f(r))
            .map(|(c, s, e, _, k, _)| (c, s, e, 3 * CYCLES / 2, k + k0, h))
            .collect()
    };
    let graded = Schedule::Graded(SETTLE, WEIGHTS);
    let p453 = with(2 * SEEDS, graded, &|r| {
        r.0.drift_ppm == 0.0 || (r.0.drift_ppm < -200.0 && r.2 < 0.0)
    });
    let mut w453 = p453.clone();
    w453.extend(
        p453.iter()
            .map(|&(c, s, e, n, k, _)| (c, s, e, n, k, Schedule::State(SETTLE))),
    );
    let mut w465 = with(3 * SEEDS, graded, &|r| {
        r.0.drift_ppm < -100.0 && !(r.0.drift_ppm < -200.0 && r.2 < 0.0)
    });
    let (c, s, e, n, k, _) = w465[1];
    w465.extend([
        (c, s, e, n, k, Schedule::State(SETTLE)),
        (c, s, e, n, k, Schedule::None),
    ]);
    let n9 = 3 * CYCLES / 2;
    let seed9 = [
        Schedule::Guarded(GUARDED, WEIGHTS),
        graded,
        Schedule::State(SETTLE),
    ]
    .map(|h| (CASES[1], LOOP, READING_ERROR, n9, 9, h))
    .to_vec();
    let guarded = with(4 * SEEDS, Schedule::Guarded(GUARDED, WEIGHTS), &|_| true);
    [w453, w465, seed9, guarded]
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the stored loop runs)"]
fn the_hold_records_under_the_rule_as_written() {
    let mut fails = Vec::new();
    for (i, g) in hold_runs().iter().enumerate() {
        let t = judge(g);
        let col = |q: usize| t.iter().map(|x| x[q].within).collect::<Vec<usize>>();
        let (d, e) = (col(0), col(1));
        eprintln!("  hold set {i}: (d) as written {d:?}; the 9th at 15 % {e:?}");
        if [d.as_slice(), e.as_slice()] != sl::LOOP_D_AS_WRITTEN[i] {
            fails.push(format!("set {i}: {d:?} {e:?}"));
        }
    }
    assert!(fails.is_empty(), "{fails:?}");
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the stored loop runs)"]
fn the_turned_law_under_the_rule_as_written() {
    // every drift and trim run locks the rule-as-written (d) margins and
    // leaves them again (#517's hybrid and the firm (d): it stays)
    let t = judge(&runs());
    let out: Vec<usize> = t
        .iter()
        .map(|x| x[0].lock.expect("a first lock").1)
        .collect();
    eprintln!("  the turned law, cycles out after the first lock: {out:?}");
    let span = (*out.iter().min().unwrap(), *out.iter().max().unwrap());
    assert_eq!((out.len(), span), (15, sl::TURNED_AS_WRITTEN_D));
}
