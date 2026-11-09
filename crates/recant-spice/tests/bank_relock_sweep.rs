//! The envelope model's sweeps for issue #426 (src/bank_relock_model.rs,
//! src/bank_settle.rs) [model], items 1 and 2: at M = 128, the turned law
//! with the state-driven hold over acquiring steps 0.1–0.4 (does any law
//! relock −143 and −286 ppm in 4096 cycles?); at M = 32, the hold's
//! window and thresholds against no hold and #398's fixed hold (the
//! joint budget over the last 1024 of 6144 cycles). 5 cases (−286 and
//! −143 ppm with the reading 25% high and low, the trim offset), 6 noise
//! seeds of the model's own. They chose the law; they are not a result.
//! No ngspice: the bench store gives the design. Run with
//! `cargo test --release -p recant-spice --test bank_relock_sweep -- --ignored --nocapture`
//! (about 40 s each on 16 threads).
use recant_spice::asap7;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_relock::{JOINT, Law, READING_ERROR, held, joint};
use recant_spice::bank_relock_model as model;
use recant_spice::bank_settle::{Schedule, Settle};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::{CASES, Case, locked};

const BENCH: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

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

fn seed(tag: &str, k: usize) -> u64 {
    format!("model426 {tag} {k}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

#[derive(Default, Debug, Clone)]
struct Sum {
    runs: usize,
    never: usize,
    first_max: usize,
    out_after: usize,
    runs_out_after: usize,
    joint_min: usize,
    joint_runs_out: usize,
    joint_longest: usize,
}

fn sweep(name: &str, laws: Vec<(String, Slow, Schedule)>, cycles: usize, seeds: usize) {
    let cx = Ctx::new(&asap7::tools_dir(), BENCH.as_ref(), 0).unwrap();
    let d = &cx.design;
    let tau = cx.stage.tau;
    let jobs: Vec<(usize, Case, f64, usize)> = (0..laws.len())
        .flat_map(|l| {
            cases()
                .into_iter()
                .flat_map(move |(c, e)| (0..seeds).map(move |k| (l, c, e, k)))
        })
        .collect();
    let out = std::sync::Mutex::new(vec![
        Sum {
            joint_min: usize::MAX,
            ..Default::default()
        };
        laws.len()
    ]);
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..16 {
            s.spawn(recant_meter::carry(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((l, c, e, k)) = jobs.get(i) else {
                        break;
                    };
                    let (_, sl, sch) = &laws[*l];
                    let cy = model::run(d, tau, c, (sl, &law(*e), sch), (cycles, seed(c.name, *k)));
                    let ok: Vec<bool> = cy.iter().map(|y| locked(d, y, true)).collect();
                    let jt: Vec<bool> = cy.iter().map(|y| joint(d, y, JOINT)).collect();
                    let tail = &jt[cycles - 1024..];
                    let jin = tail.iter().filter(|x| **x).count();
                    let mut longest = 0;
                    let mut run = 0;
                    for x in tail {
                        run = if *x { 0 } else { run + 1 };
                        longest = longest.max(run);
                    }
                    let h = held(&ok, sl.m);
                    let mut o = out.lock().unwrap();
                    let x = &mut o[*l];
                    x.runs += 1;
                    match h {
                        None => x.never += 1,
                        Some((f, n, _)) => {
                            x.first_max = x.first_max.max(f);
                            x.out_after += n;
                            if n > 0 {
                                x.runs_out_after += 1;
                            }
                        }
                    }
                    x.joint_min = x.joint_min.min(jin);
                    if jin < 1024 {
                        x.joint_runs_out += 1;
                    }
                    x.joint_longest = x.joint_longest.max(longest);
                }
            }));
        }
    });
    eprintln!("### {name}: {cycles} cycles, {seeds} seeds x 5 cases");
    for ((n, _, _), x) in laws.iter().zip(out.into_inner().unwrap()) {
        eprintln!(
            "{n}: never {} first_max {} out_after {} ({} runs) | joint last1024 min {} runs_out {} longest {}",
            x.never,
            x.first_max,
            x.out_after,
            x.runs_out_after,
            x.joint_min,
            x.joint_runs_out,
            x.joint_longest
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); a model sweep"]
fn sweep_m32() {
    let base = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };
    let mut laws = vec![("none".to_string(), base, Schedule::None)];
    laws.push((
        "fixed 3072 0.25".into(),
        base,
        Schedule::Fixed(recant_spice::bank_relock::Hold {
            after: 3072,
            scale: 0.25,
        }),
    ));
    for scale in [0.25, 0.125] {
        for window in [8, 12, 16, 24] {
            for on in [0.25, 0.375, 0.5] {
                for off in [0.625, 0.75, 1.0] {
                    laws.push((
                        format!("sc {scale} w {window} on {on} off {off}"),
                        base,
                        Schedule::State(Settle {
                            window,
                            on,
                            off,
                            scale,
                        }),
                    ));
                }
            }
        }
    }
    let cycles: usize = std::env::var("CYC")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(6144);
    sweep("M=32", laws, cycles, 6);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); a model sweep"]
fn sweep_m128() {
    let mut laws = Vec::new();
    for step in [0.1, 0.2, 0.3, 0.4] {
        let base = Slow {
            m: 128,
            step,
            p: 1.5,
            ..SLOW
        };
        laws.push((format!("st {step} none"), base, Schedule::None));
        for scale in [0.5, 0.25, 0.125] {
            for window in [4, 6, 8] {
                for on in [0.25, 0.5] {
                    for off in [0.75, 1.0] {
                        laws.push((
                            format!("st {step} sc {scale} w {window} on {on} off {off}"),
                            base,
                            Schedule::State(Settle {
                                window,
                                on,
                                off,
                                scale,
                            }),
                        ));
                    }
                }
            }
        }
    }
    sweep("M=128", laws, 4096, 6);
}
