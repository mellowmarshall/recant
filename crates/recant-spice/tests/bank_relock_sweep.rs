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
//!
//! #453, item 2 (`sweep_graded`, `sweep_weights`): #426's hold with a
//! holding step per harmonic, sized to its envelope delay or on a grid of
//! 480 weight sets (about 140 s per seed set); the 9th's share of its
//! margin at 0.2–0.3. `MODEL_SEEDS` names the seed set (#453 picked
//! `WEIGHTS` on `model453`, `model426` and `holdout3` together; its
//! holdout is ngspice's seeds 6–8), `PLANT_TAU` a
//! second plant (the bank trimmed for that stage time, s), and `WEIGHTS`
//! keeps only the named weight sets (`;` between them).
use recant_spice::asap7;
use recant_spice::bank::{C_REF, Design, Load, PICKS, QModel};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_relock::{JOINT, Law, READING_ERROR, held, joint, joint_by};
use recant_spice::bank_relock_model as model;
use recant_spice::bank_settle::{Schedule, Settle, graded};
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
    let run = std::env::var("MODEL_SEEDS").unwrap_or_else(|_| "model426".into());
    format!("{run} {tag} {k}")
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
    /// Cycles out of the joint budget in the last 1024, by the harmonic
    /// (bank order) whose amplitude or phase is out.
    by_harmonic: [usize; 5],
    /// With the 9th's share [`NINTH`] (the others 0.15): runs out of it in
    /// the last 1024 cycles, and the fewest cycles within it.
    ninth: [(usize, usize); 3],
}

/// The 9th's shares tried (#453).
const NINTH: [f64; 3] = [0.2, 0.25, 0.3];

fn sweep(name: &str, laws: Vec<(String, Slow, Schedule)>, cycles: usize, seeds: usize) {
    let cx = Ctx::new(&asap7::tools_dir(), BENCH.as_ref(), 0).unwrap();
    // `PLANT_TAU`: the bank trimmed for a rail of that stage time, s (the
    // unit tests' plant: 1e-11), in place of the stage's own
    let other = std::env::var("PLANT_TAU").ok().map(|t| {
        let tau: f64 = t.parse().expect("PLANT_TAU, s");
        let data = Load { c: C_REF, tau };
        let none = Load { c: 0.0, tau };
        (Design::new(PICKS[0], (data, none), QModel::Equal), tau)
    });
    let (d, tau) = other
        .as_ref()
        .map_or((&cx.design, cx.stage.tau), |x| (&x.0, x.1));
    eprintln!("the plant: stage time {tau:e} s");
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
                    for (q, s9) in NINTH.iter().enumerate() {
                        let n = cy[cycles - 1024..]
                            .iter()
                            .filter(|y| joint_by(d, y, [JOINT, JOINT, JOINT, *s9]))
                            .count();
                        if x.runs == 1 {
                            x.ninth[q].1 = usize::MAX;
                        }
                        x.ninth[q].0 += usize::from(n < 1024);
                        x.ninth[q].1 = x.ninth[q].1.min(n);
                    }
                    for y in &cy[cycles - 1024..] {
                        for (q, e) in recant_spice::bank_cosim::errors(d, &y.v).iter().enumerate() {
                            let (a, p) = recant_spice::bank_margin::margin_of(e.0);
                            if e.0 > 1 && (e.1.abs() > JOINT * a || e.2.abs() > JOINT * p) {
                                x.by_harmonic[q] += 1;
                            }
                        }
                    }
                }
            }));
        }
    });
    eprintln!("### {name}: {cycles} cycles, {seeds} seeds x 5 cases");
    for ((n, _, _), x) in laws.iter().zip(out.into_inner().unwrap()) {
        eprintln!(
            "{n}: never {} first_max {} out_after {} ({} runs) | joint last1024 min {} runs_out {} longest {} | out by harmonic (bank order) {:?} | the 9th at {NINTH:?}: (runs out, min within) {:?}",
            x.never,
            x.first_max,
            x.out_after,
            x.runs_out_after,
            x.joint_min,
            x.joint_runs_out,
            x.joint_longest,
            x.by_harmonic,
            x.ninth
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

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); a model sweep"]
fn sweep_graded() {
    // #453, item 2: a holding step per harmonic sized to its envelope
    // delay ([`graded`]): the weight's power `a` and the base holding
    // scale, against #426's hold (`MODEL_SEEDS=model453` for seeds that
    // #426 did not tune on)
    let base = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };
    let cx = Ctx::new(&asap7::tools_dir(), BENCH.as_ref(), 0).unwrap();
    let nominal = Case {
        offset: 0.0,
        drift_ppm: 0.0,
        name: "",
    };
    let env = model::env_cycles(&model::modes(&cx.design, cx.stage.tau, &nominal));
    eprintln!("envelope times (bank order), cycles [model]: {env:.0?}");
    let mut laws = vec![(
        "#426 hold".to_string(),
        base,
        Schedule::State(recant_spice::bank_settle::SETTLE),
    )];
    for scale in [0.125, 0.25, 0.5] {
        for a in [-1.0, -0.5, 0.5, 1.0, 1.5] {
            let w = graded(&env, base.m, base.p, a);
            laws.push((
                format!("sc {scale} a {a} w {w:.3?}"),
                base,
                Schedule::Graded(
                    Settle {
                        scale,
                        ..recant_spice::bank_settle::SETTLE
                    },
                    w,
                ),
            ));
        }
    }
    // one harmonic's holding weight at a time, at #426's scale
    for (q, ws) in [
        (4usize, &[0.5, 0.75, 1.5, 2.0][..]),
        (1, &[0.5, 1.5, 2.0]),
        (2, &[0.5, 2.0]),
    ] {
        for &x in ws {
            let mut w = [1.0; 5];
            w[q] = x;
            laws.push((
                format!("sc 0.25 w {w:?}"),
                base,
                Schedule::Graded(recant_spice::bank_settle::SETTLE, w),
            ));
        }
    }
    sweep("M=32 graded", laws, 6144, 6);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); a model sweep"]
fn sweep_weights() {
    // #453, item 2: each harmonic's holding weight on a grid, #426's hold
    // otherwise (#453 ran it on `MODEL_SEEDS` model453, model426 and
    // holdout3 and picked by the total over the three)
    let base = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };
    let mut laws = vec![(
        "#426 hold".to_string(),
        base,
        Schedule::State(recant_spice::bank_settle::SETTLE),
    )];
    let only = std::env::var("WEIGHTS").ok();
    // one grid: the 1st faster or not, the 3rd to the 9th as fast or
    // slower (480 weight sets)
    let grids: [[&[f64]; 5]; 1] = [[
        &[1.0, 1.5, 2.0, 3.0],
        &[0.375, 0.5, 0.625, 0.75, 1.0],
        &[0.625, 0.75, 1.0],
        &[0.75, 1.0],
        &[0.5, 0.625, 0.75, 1.0],
    ]];
    for g in grids {
        for &w1 in g[0] {
            for &w3 in g[1] {
                for &w5 in g[2] {
                    for &w7 in g[3] {
                        for &w9 in g[4] {
                            let w = [w1, w3, w5, w7, w9];
                            let name = format!("w {w:?}");
                            if only
                                .as_ref()
                                .is_some_and(|o| !o.split(';').any(|x| x == name))
                            {
                                continue;
                            }
                            laws.push((
                                name,
                                base,
                                Schedule::Graded(recant_spice::bank_settle::SETTLE, w),
                            ));
                        }
                    }
                }
            }
        }
    }
    sweep("M=32 weights", laws, 6144, 6);
}
