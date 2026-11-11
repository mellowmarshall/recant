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
//!
//! #465, item 3: `GRID=below` extends the grid one or two steps below the
//! 5th, the 7th and the 9th (576 weight sets, about 160 s per seed set);
//! `the_weights_bracketed_and_held_out` (27 s) asserts what it found:
//! `WEIGHTS` is bracketed on the three seed sets that chose it, and leaves
//! the joint budget in more runs, with longer exits, on a new seed set
//! (`holdout465`) and on the second plant.
use recant_spice::asap7;
use recant_spice::bank::{C_REF, Design, Load, PICKS, QModel};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_relock::{JOINT, Law, READING_ERROR, held, joint, joint_by};
use recant_spice::bank_relock_model as model;
use recant_spice::bank_settle::{GUARDED, SETTLE, Schedule, Settle, WEIGHTS, graded};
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

/// The model seed set from `MODEL_SEEDS` (default `model426`).
fn seed_set() -> String {
    std::env::var("MODEL_SEEDS").unwrap_or_else(|_| "model426".into())
}

fn seed(run: &str, tag: &str, k: usize) -> u64 {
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

/// A law: label, loop, hold schedule.
type Laws = Vec<(String, Slow, Schedule)>;

fn sweep(name: &str, laws: Laws, cycles: usize, seeds: usize) {
    // `PLANT_TAU`: the bank trimmed for a rail of that stage time, s (the
    // unit tests' plant: 1e-11), in place of the stage's own
    let plant = std::env::var("PLANT_TAU")
        .ok()
        .map(|t| t.parse().expect("PLANT_TAU, s"));
    let sums = tally(&laws, cycles, seeds, &seed_set(), plant);
    eprintln!("### {name}: {cycles} cycles, {seeds} seeds x 5 cases");
    for ((n, _, _), x) in laws.iter().zip(sums) {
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

/// The envelope model's runs of `laws` on the 5 cases × `seeds` seeds of
/// the seed set `set`, on the stage's plant or (`plant`) the bank trimmed
/// for that stage time, s.
fn tally(laws: &Laws, cycles: usize, seeds: usize, set: &str, plant: Option<f64>) -> Vec<Sum> {
    let cx = Ctx::new(&asap7::tools_dir(), BENCH.as_ref(), 0).unwrap();
    let other = plant.map(|tau| {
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
                    let cy = model::run(
                        d,
                        tau,
                        c,
                        (sl, &law(*e), sch),
                        (cycles, seed(set, c.name, *k)),
                    );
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
    out.into_inner().unwrap()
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
    // slower (480 weight sets); `GRID=below` (#465): the 5th, the 7th and
    // the 9th one or two steps below #453's lower edge (576 weight sets)
    let grids: [[&[f64]; 5]; 1] = if std::env::var("GRID").is_ok_and(|g| g == "below") {
        [[
            &[1.5, 2.0, 3.0],
            &[0.5, 0.625, 0.75],
            &[0.375, 0.5, 0.625, 0.75],
            &[0.5, 0.625, 0.75, 1.0],
            &[0.25, 0.375, 0.5, 0.625],
        ]]
    } else {
        [[
            &[1.0, 1.5, 2.0, 3.0],
            &[0.375, 0.5, 0.625, 0.75, 1.0],
            &[0.625, 0.75, 1.0],
            &[0.75, 1.0],
            &[0.5, 0.625, 0.75, 1.0],
        ]]
    };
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

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); a model sweep"]
fn the_weights_bracketed_and_held_out() {
    // #465, item 3 [model]: `WEIGHTS` against its 10 neighbours one step of
    // `GRID=below` away (each weight alone up or down) and #426's hold, on
    // the three seed sets that chose it, then on a held-out seed set
    // (`holdout465`, never run before #465) and on the second plant (all
    // four sets). The full grid (576 weight sets, `GRID=below`) gave the
    // same pick on the three sets
    let base = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };
    let mut laws: Laws = vec![
        ("#426 hold".into(), base, Schedule::State(SETTLE)),
        (
            format!("w {WEIGHTS:?}"),
            base,
            Schedule::Graded(SETTLE, WEIGHTS),
        ),
    ];
    let steps: [[f64; 2]; 5] = [
        [1.5, 3.0],
        [0.5, 0.75],
        [0.5, 0.75],
        [0.625, 1.0],
        [0.375, 0.625],
    ];
    for (q, s) in steps.iter().enumerate() {
        for &x in s {
            let mut w = WEIGHTS;
            w[q] = x;
            laws.push((format!("w {w:?}"), base, Schedule::Graded(SETTLE, w)));
        }
    }
    // per law over `sets`: runs out of the joint budget in the last 1024
    // cycles, the fewest cycles within it, the longest run out
    let total = |plant: Option<f64>, sets: &[&str]| -> Vec<(usize, usize, usize)> {
        let all: Vec<Vec<Sum>> = sets
            .iter()
            .map(|s| tally(&laws, 6144, 6, s, plant))
            .collect();
        (0..laws.len())
            .map(|l| {
                all.iter().fold((0, usize::MAX, 0), |a, x| {
                    let x = &x[l];
                    (
                        a.0 + x.joint_runs_out,
                        a.1.min(x.joint_min),
                        a.2.max(x.joint_longest),
                    )
                })
            })
            .collect()
    };
    let tuned = total(None, &["model453", "model426", "holdout3"]);
    let held = total(None, &["holdout465"]);
    let second = total(
        Some(1e-11),
        &["model453", "model426", "holdout3", "holdout465"],
    );
    eprintln!("| law | the 3 tuning sets (90 runs) | held out (30) | second plant (120) |");
    eprintln!("|---|---|---|---|");
    for (((n, _, _), t), (h, s)) in laws.iter().zip(&tuned).zip(held.iter().zip(&second)) {
        let f = |x: &(usize, usize, usize)| {
            format!("{} out, {} within, {} out in a row", x.0, x.1, x.2)
        };
        eprintln!("| {n} | {} | {} | {} |", f(t), f(h), f(s));
    }
    // the pick is bracketed: every neighbour leaves the budget in more runs
    assert_eq!(tuned[1].0, 4, "{tuned:?}");
    assert!(tuned[2..].iter().all(|x| x.0 > tuned[1].0), "{tuned:?}");
    // held out and on the second plant the weights leave it in 6 of 30 and
    // 23 of 120 runs (#426's hold: 20 and 64), with longer exits
    assert_eq!((held[1].0, held[1].2), (6, 555), "{held:?}");
    assert_eq!((second[1].0, second[1].2), (23, 712), "{second:?}");
    assert_eq!((held[0].0, second[0].0), (20, 64));
    assert!(held[0].2 < held[1].2 && second[0].2 < second[1].2);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (the bench store gives the design); a model sweep"]
fn a_guarded_hold_across_plants_and_held_out_sets() {
    // #474, item 1 [model, no stated predictive error for the hold]:
    // `GUARDED` with `WEIGHTS` was frozen on `model426` and `model453`
    // (main plant, 60 runs) before any run of `holdout3`, `holdout465`,
    // `holdout474`, or the second plant (`tau = 10 ps`).
    let base = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };
    let mut laws: Laws = vec![
        ("#426 hold".into(), base, Schedule::State(SETTLE)),
        (
            "#453 weights".into(),
            base,
            Schedule::Graded(SETTLE, WEIGHTS),
        ),
        (
            "#474 guarded (off 0.5)".into(),
            base,
            Schedule::Guarded(GUARDED, WEIGHTS),
        ),
    ];
    for off in [0.375, 0.625, 0.75, 0.875, 1.0] {
        laws.push((
            format!("guarded off {off}"),
            base,
            Schedule::Guarded(Settle { off, ..GUARDED }, WEIGHTS),
        ));
    }
    for on in [0.125, 0.375] {
        laws.push((
            format!("guarded on {on}"),
            base,
            Schedule::Guarded(Settle { on, ..GUARDED }, WEIGHTS),
        ));
    }
    let total = |plant: Option<f64>, sets: &[&str]| -> Vec<(usize, usize, usize)> {
        let all: Vec<Vec<Sum>> = sets
            .iter()
            .map(|s| tally(&laws, 6144, 6, s, plant))
            .collect();
        (0..laws.len())
            .map(|l| {
                all.iter().fold((0, usize::MAX, 0), |a, x| {
                    let x = &x[l];
                    (
                        a.0 + x.joint_runs_out,
                        a.1.min(x.joint_min),
                        a.2.max(x.joint_longest),
                    )
                })
            })
            .collect()
    };
    let tuned = total(None, &["model426", "model453"]);
    let h3 = total(None, &["holdout3"]);
    let h465 = total(None, &["holdout465"]);
    let h474 = total(None, &["holdout474"]);
    let held_all = total(None, &["holdout3", "holdout465", "holdout474"]);
    let sec4 = total(
        Some(1e-11),
        &["model453", "model426", "holdout3", "holdout465"],
    );
    let sec5 = total(
        Some(1e-11),
        &[
            "model453",
            "model426",
            "holdout3",
            "holdout465",
            "holdout474",
        ],
    );
    let cell = |x: &(usize, usize, usize)| {
        let (out, min_in, longest) = *x;
        format!("{out} out, {min_in} in, {longest} row")
    };
    eprintln!(
        "| law | tuned (60) | holdout3 (30) | holdout465 (30) | holdout474 (30) | held-out main (90) | 2nd plant 4 sets (120) | 2nd plant 5 sets (150) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    for i in 0..laws.len() {
        let name = &laws[i].0;
        let (c_t, c_3, c_465, c_474, c_ha, c_s4, c_s5) = (
            cell(&tuned[i]),
            cell(&h3[i]),
            cell(&h465[i]),
            cell(&h474[i]),
            cell(&held_all[i]),
            cell(&sec4[i]),
            cell(&sec5[i]),
        );
        eprintln!("| {name} | {c_t} | {c_3} | {c_465} | {c_474} | {c_ha} | {c_s4} | {c_s5} |");
    }
    // GUARDED bounds exit duration below both #426's hold and #453's weights
    // on the tuning sets, on the 90 untouched main-plant runs, and on the
    // second plant
    assert!(held_all[2].2 < held_all[0].2 && held_all[2].2 < held_all[1].2);
    assert!(sec5[2].2 < sec5[0].2 && sec5[2].2 < sec5[1].2);
}
