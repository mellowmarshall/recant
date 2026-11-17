//! A drift relock that stays locked, in ngspice (issue #398, items 1 and
//! 2; src/bank_relock.rs): #18's bank on φ3 with #18's R–C rail at the
//! 10 MHz #290 pick, against #18's 143 and 286 ppm drifts and #295's 0.06%
//! trim offset, at M = 32. The law: each harmonic's step 0.05 of its
//! derived margin, turned by the plant's phase at the temperature
//! reading and sized from the plant's response over M cycles through its
//! envelope time; the proportional step 1.5 integral steps; the drift
//! feed-forward with a reading 25% high or low. The law was chosen on
//! the envelope model (src/bank_relock_model.rs) [model]. Each run is
//! 4096 cycles; the lock is counted against the derived margins and
//! against #383's joint budget (0.15 of every margin at once). Run with
//! `cargo test --release -p recant-spice --test bank_relock_turned -- --ignored --nocapture`.
//! Each 16-cycle ngspice segment is stored as it ends ([`STORE`]).

use recant_spice::asap7;
use recant_spice::bank_cosim as bc;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margins as ms;
use recant_spice::bank_relock::{Hold, Law, READING_ERROR, Tail, held, joint, share, tail};
use recant_spice::bank_settle::{GUARDED, SETTLE, Schedule, WEIGHTS};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::{self as sr, CASES, Case, Looped, Plant};
use std::sync::Mutex;

/// The bench's store (shared with tests/bank_cosim.rs).
const BENCH: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The segments' store (shared with tests/bank_slow.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow");

/// Noise seeds per case.
const SEEDS: usize = 3;

/// Cycles per run.
const CYCLES: usize = 4096;

/// Loop runs at once (each holds one ngspice segment, under 1 GB).
const WORKERS: usize = 2;

/// The loop: M = 32, steps 0.05 of the margin, proportional 1.5.
const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

/// The law with reading error `e`.
fn law(e: f64) -> Law {
    Law {
        scaled: true,
        ff: Some(e),
        turn: true,
        env: true,
    }
}

/// One run: case, loop, reading error, cycles, seed, hold schedule.
type Run = (Case, Slow, f64, usize, usize, Schedule);

/// The runs at M = 32, the hardest first.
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

/// The noise seed `n` of a run, from its own settings (not its hold
/// schedule: a held run is the same run as the unheld one up to the hold).
fn seed(c: &Case, s: &Slow, law: &Law, n: usize) -> u64 {
    let text = format!("{} {s:?} {law:?} seed {n}", c.name);
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// A lock's line: first lock, cycles out after it, last out.
fn line(h: Option<(usize, usize, Option<usize>)>) -> String {
    h.map_or("never".into(), |(f, o, l)| {
        format!(
            "first {f}, out after {o}, last out {}",
            l.map_or("none".into(), |x| x.to_string())
        )
    })
}

/// Column `q` of `drive`'s counts (0: #383's `LVT` judgment, 1: the
/// pick's device, 2: reading (c), 3: reading (d), the absolute budget of
/// issue #510, 4: reading (d) with the 9th's amplitude at [`CEILING_9A`]).
fn col(w: &[[Tail; 5]], q: usize) -> Vec<usize> {
    w.iter().map(|x| x[q].within).collect()
}

/// Issue #510's review: reading (d)'s 9th amplitude (`20 %`) is the edge of
/// the measured error range, not a crossing of `A`; the same device with it
/// at `15 %` shows how much the hold verdicts rest on that ceiling.
const CEILING_9A: f64 = 0.15;

/// Reading (d) at `10 MHz` with the 9th's amplitude at [`CEILING_9A`].
const CEILING: ms::Device = ms::Device {
    set: [
        ms::READING_D[0].set[0],
        ms::READING_D[0].set[1],
        ms::READING_D[0].set[2],
        (9, 45.0, CEILING_9A),
    ],
    ..ms::READING_D[0]
};

/// Reading (d)'s counts (issue #510, the absolute budget), printed: they
/// must be reading (c)'s `cc` on every run (the 9th's amplitude at
/// `0.15 × 20 %` binds both); returns the [`CEILING`] probe's counts.
fn reading_d(both: &[[Tail; 5]], cc: &[usize], fails: &mut Vec<String>) -> Vec<usize> {
    let (cd, ce) = (col(both, 3), col(both, 4));
    eprintln!("    reading (d), cycles within its joint budget over the last 1024: {cd:?}");
    eprintln!("    reading (d), 9th amplitude at 15 %: {ce:?}");
    if cd != cc {
        fails.push(format!("reading (d): {cd:?}"));
    }
    ce
}

/// A failed run's judgment.
const NONE: Tail = Tail {
    lock: None,
    within: 0,
    longest: 0,
    by_harmonic: [0; 5],
};

/// Run `runs` (through the store), print each and return the failures
/// and, per run, its cycles within the joint budget over the last 1024 (0
/// for a run that failed) on #383's `LVT` margins and share (the claims as
/// made) and on the pick's own device (issue #506).
fn drive(runs: &[Run]) -> (Vec<String>, Vec<[Tail; 5]>) {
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
    let done: Mutex<Vec<Option<Result<Looped, String>>>> =
        Mutex::new(runs.iter().map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (p, runs, next, done) = (&p, &runs, &next, &done);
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
                    if let Ok(r) = &r {
                        let ok: Vec<bool> =
                            r.cycles.iter().map(|y| sr::locked(d, y, true)).collect();
                        eprintln!(
                            "    done: {} M {} ff {e:+} seed {k}: first lock of the pick's margins {}",
                            c.name,
                            sl.m,
                            line(held(&ok, sl.m))
                        );
                    }
                    done.lock().expect("the results")[i] = Some(r);
                }
            }));
        }
    });
    let done = done.into_inner().expect("the results");
    let mut fails = Vec::new();
    let mut within = Vec::new();
    for ((c, sl, e, n, k, h), r) in runs.iter().zip(done) {
        let r = match r.expect("every run") {
            Ok(r) => r,
            Err(x) => {
                fails.push(format!("{}: {x}", c.name));
                within.push([NONE; 5]);
                continue;
            }
        };
        let cy = &r.cycles;
        // #383's LVT, the pick's device, reading (c) (steady tick/3200
        // READING_C as of #524; verdicts match old-window END_EFFECT_C) and reading (d)
        // (the absolute budget at the nominal target; issue #510)
        let devs = [
            &ms::LVT_070,
            ms::of_design(d),
            &ms::READING_C[0],
            &ms::READING_D[0],
            &CEILING,
        ];
        let t = devs.map(|dev| tail(d, cy, sl.m, dev));
        within.push(t);
        let tail = &cy[cy.len() - 1024..];
        let band = tail.iter().map(|y| y.band).fold(0.0, f64::max);
        let worst: Vec<String> = d
            .bank
            .harmonics()
            .enumerate()
            .map(|(q, h)| {
                let w = tail
                    .iter()
                    .map(|y| bc::errors(d, &y.v)[q])
                    .fold((0.0f64, 0.0f64), |a, x| {
                        (a.0.max(x.1.abs()), a.1.max(x.2.abs()))
                    });
                format!("k={h} {:.2} % / {:.2}°", 100.0 * w.0, w.1)
            })
            .collect();
        eprintln!(
            "{} | M {} | ff {:+.0}% | seed {k} | hold {h:?} (first held update ends cycle {:?}) | {} cycles | LVT (#383): derived {}, joint {} in the last 1024 (longest out {}) | the pick's device: derived {}, joint {} in the last 1024 (longest out {}) | reading (c): derived {}, joint {} | reading (d): derived {}, joint {} | last 1024: wave {:.3} %, {}",
            c.name,
            sl.m,
            100.0 * e,
            r.held,
            cy.len(),
            line(t[0].lock),
            t[0].within,
            t[0].longest,
            line(t[1].lock),
            t[1].within,
            t[1].longest,
            line(t[2].lock),
            t[2].within,
            line(t[3].lock),
            t[3].within,
            100.0 * band,
            worst.join(", ")
        );
        // #465: per 512 cycles, the cycles within the joint budget (the
        // pick's device) and the 9th's largest amplitude error
        let jt: Vec<bool> = cy.iter().map(|y| joint(d, y, share(d))).collect();
        let trace: Vec<String> = cy
            .chunks(512)
            .zip(jt.chunks(512))
            .map(|(y, j)| {
                let a9 = y
                    .iter()
                    .map(|y| bc::errors(d, &y.v)[4].1.abs())
                    .fold(0.0, f64::max);
                format!("{} ({:.1} %)", j.iter().filter(|x| **x).count(), 100.0 * a9)
            })
            .collect();
        eprintln!(
            "    per 512 cycles, within the joint budget (the 9th's largest amplitude error): {}",
            trace.join(", ")
        );
        if cy.len() != *n || cy.iter().any(|y| !y.band.is_finite()) {
            fails.push(format!("{}: {} cycles", c.name, cy.len()));
        }
    }
    let (ended, wrong) = recant_spice::ngspice::audit();
    eprintln!(
        "    runs: {}, ngspice segments run in this process: {ended}",
        runs.len()
    );
    fails.extend(wrong);
    (fails, within)
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_turned_law_relocks_drift_and_stays_locked() {
    let g = runs();
    let (mut fails, t) = drive(&g);
    // the claim as made (#383's LVT margins): every drift run locks and
    // never leaves them again (the trim offset leaves them up to cycle 205)
    let drift = |r: &Run| r.0.drift_ppm != 0.0;
    let lvt_ok = g
        .iter()
        .zip(&t)
        .filter(|(r, _)| drift(r))
        .all(|(_, t)| t[0].lock.is_some_and(|l| l.1 == 0));
    // issue #517: on the pick's steady margins (SRAM 0.70 V) every drift run
    // locks and stays; the trim offset leaves for 98 / 74 cycles (#506's
    // end-effect margins: every run left again, 446–1563 cycles out)
    let out: Vec<usize> = t.iter().filter_map(|t| t[1].lock.map(|l| l.1)).collect();
    let locks_c: Vec<_> = t.iter().map(|t| t[2].lock).collect();
    let locks_d: Vec<_> = t.iter().map(|t| t[3].lock).collect();
    eprintln!("    reading (d): the locks {locks_d:?}");
    eprintln!("    reading (c): the locks {locks_c:?}");
    // reading (c): as on LVT, every drift run locks and never leaves
    let c_ok = g
        .iter()
        .zip(&locks_c)
        .filter(|(r, _)| drift(r))
        .all(|(_, l)| l.is_some_and(|l| l.1 == 0));
    if !c_ok {
        fails.push(format!("reading (c): {locks_c:?}"));
    }
    // reading (d) (issue #510): every drift run locks and never leaves
    if locks_d != locks_c {
        fails.push(format!("reading (d): {locks_d:?}"));
    }
    eprintln!("    the pick's device: cycles out after the first lock {out:?}");
    let steady = g.iter().zip(&out).all(|(r, n)| !drift(r) || *n == 0);
    if !lvt_ok || out.len() != g.len() || !steady || out.iter().any(|n| *n > 98) {
        fails.push(format!(
            "the locks: LVT {lvt_ok}, the pick's device {out:?}"
        ));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn at_m_128_a_step_that_holds_the_trim_offset_relocks_slowly() {
    // the step 0.1 of the margin (twice M = 32's) holds the trim offset in
    // the model; 0.2 leaves a limit cycle [model]
    let s = Slow {
        m: 128,
        step: 0.1,
        ..LOOP
    };
    let mut g = Vec::new();
    for k in 0..SEEDS {
        g.push((CASES[0], s, READING_ERROR, CYCLES, k, Schedule::None));
        g.push((CASES[1], s, READING_ERROR, CYCLES, k, Schedule::None));
        g.push((CASES[2], s, READING_ERROR, CYCLES, k, Schedule::None));
    }
    let (fails, _) = drive(&g);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn acquire_then_hold_keeps_the_joint_budget() {
    // the M = 32 runs, from cycle 3072 [I] (chosen after these runs' first
    // locks, 2231 at most; the first held update ends cycle 3103) at a
    // quarter of the step, to 6144 cycles; the first 3072 cycles are the
    // unheld runs' own segments
    let h = Hold {
        after: 3 * CYCLES / 4,
        scale: 0.25,
    };
    let g: Vec<Run> = runs()
        .into_iter()
        .filter(|r| r.0.drift_ppm == 0.0 || r.2 > 0.0 || r.0.drift_ppm < -200.0)
        .map(|(c, s, e, _, k, _)| (c, s, e, 3 * CYCLES / 2, k, Schedule::Fixed(h)))
        .collect();
    let (fails, _) = drive(&g);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn a_state_driven_hold_on_new_seeds() {
    // #426, item 2: the fixed hold's two hardest cases (−286 ppm with the
    // reading 25% low: out for 120 cycles; the trim offset: out at the
    // last cycle), on seeds 3 to 5 (no run of them was seen before the
    // hold was chosen), 6144 cycles
    let g: Vec<Run> = runs()
        .into_iter()
        .filter(|r| r.0.drift_ppm == 0.0 || (r.0.drift_ppm < -200.0 && r.2 < 0.0))
        .map(|(c, s, e, _, k, _)| (c, s, e, 3 * CYCLES / 2, k + SEEDS, Schedule::State(SETTLE)))
        .collect();
    let (fails, _) = drive(&g);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn a_holding_step_per_harmonic_on_new_seeds() {
    // #453, item 2: #426's hold with each harmonic's holding step weighted
    // (WEIGHTS, picked on the envelope model), then #426's hold on the same
    // seeds for the comparison; #426's two hardest cases, on seeds 6 to 8
    // (no run of them was seen before the weights were picked), 6144
    // cycles. A run's segments up to the hold are the same for both.
    // Measured: the weights keep all 6 runs within the joint budget over
    // the last 1024 cycles (the 9th at most 2.14 %); #426's hold 0 of 6
    // (718–1008 cycles, the 9th up to 4.75 %)
    let pick: Vec<Run> = runs()
        .into_iter()
        .filter(|r| r.0.drift_ppm == 0.0 || (r.0.drift_ppm < -200.0 && r.2 < 0.0))
        .map(|(c, s, e, _, k, _)| {
            let h = Schedule::Graded(SETTLE, WEIGHTS);
            (c, s, e, 3 * CYCLES / 2, k + 2 * SEEDS, h)
        })
        .collect();
    let old: Vec<Run> = pick
        .iter()
        .map(|&(c, s, e, n, k, _)| (c, s, e, n, k, Schedule::State(SETTLE)))
        .collect();
    let (mut fails, both) = drive(&[pick.clone(), old].concat());
    let (within, mine) = (col(&both, 0), col(&both, 1));
    let cc = col(&both, 2);
    let ce = reading_d(&both, &cc, &mut fails);
    // the 9th's 20 % ceiling at 15 %: #453's weights still hold 6 of 6
    if ce[..pick.len()] != [1024; 6] {
        fails.push(format!("reading (d), 9th amplitude at 15 %: {ce:?}"));
    }
    eprintln!(
        "    the pick's device, cycles within its joint budget over the last 1024: {mine:?}; reading (c): {cc:?}"
    );
    // the claim: every weighted run within the joint budget for all of the
    // last 1024 cycles (#426's hold on the same seeds: 718–1008)
    // issue #517: on the pick's steady device 5 of 6 weighted runs hold (the
    // third 974; #506's end-effect device: none, at most 12 cycles)
    // reading (c) (the pick's device anchored to LVT's 2° rise): all 6 hold
    if cc[..pick.len()] != [1024; 6] {
        fails.push(format!("reading (c): {cc:?}"));
    }
    if mine
        != [
            1024, 1024, 974, 1024, 1024, 1024, 913, 714, 849, 803, 951, 950,
        ]
    {
        fails.push(format!("the pick's device: {mine:?}"));
    }
    for ((c, _, _, _, k, _), n) in pick.iter().zip(&within) {
        if *n < 1024 {
            fails.push(format!(
                "{} seed {k}: {n} of the last 1024 cycles within the joint budget",
                c.name
            ));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_holding_weights_on_the_other_cases() {
    // #465, item 3: #453's holding weights (WEIGHTS) on the cases its runs
    // left out: −286 ppm with the reading 25 % high, −143 ppm with it high
    // and low; on seeds 9 to 11 (new: no run of them was seen before), 6144
    // cycles. Measured: 8 of 9 runs within the joint budget for all of the
    // last 1024 cycles; −143 ppm read high on seed 9 within it for none of
    // them. That run again with #426's hold and with no hold (the same run
    // up to the hold), for the comparison
    let pick: Vec<Run> = runs()
        .into_iter()
        .filter(|r| r.0.drift_ppm < -100.0 && !(r.0.drift_ppm < -200.0 && r.2 < 0.0))
        .map(|(c, s, e, _, k, _)| {
            let h = Schedule::Graded(SETTLE, WEIGHTS);
            (c, s, e, 3 * CYCLES / 2, k + 3 * SEEDS, h)
        })
        .collect();
    assert_eq!(pick.len(), 3 * SEEDS);
    let (c, s, e, n, k, _) = pick[1];
    assert_eq!((c.drift_ppm, e, k), (-143.0, READING_ERROR, 9));
    let other = [
        (c, s, e, n, k, Schedule::State(SETTLE)),
        (c, s, e, n, k, Schedule::None),
    ];
    let (mut fails, both) = drive(&[pick.clone(), other.to_vec()].concat());
    let (within, mine) = (col(&both, 0), col(&both, 1));
    let cc = col(&both, 2);
    let ce = reading_d(&both, &cc, &mut fails);
    // issue #510's review: the verdict rests on the 9th's 20 % ceiling;
    // at 15 % #465's weights hold 7 of 9 (not 8)
    let held = ce[..pick.len()].iter().filter(|n| **n == 1024).count();
    if held != 7 {
        fails.push(format!("reading (d), 9th amplitude at 15 %: {ce:?}"));
    }
    eprintln!(
        "    the pick's device, cycles within its joint budget over the last 1024: {mine:?}; reading (c): {cc:?}"
    );
    let out: Vec<String> = pick
        .iter()
        .zip(&within)
        .filter(|x| *x.1 < 1024)
        .map(|((c, _, e, _, k, _), n)| format!("{} ff {e:+} seed {k}: {n}", c.name))
        .collect();
    eprintln!(
        "    the weights: {} of {} runs within the joint budget for all of the last 1024 cycles; out: {out:?}; the comparison, cycles within over the last 1024: #426's hold {}, no hold {}",
        pick.len() - out.len(),
        pick.len(),
        within[pick.len()],
        within[pick.len() + 1]
    );
    // issue #517: on the pick's steady device 6 of 9 hold (#506's end-effect
    // device: at most 20 of 1024 cycles)
    // reading (c): 8 of 9 hold (as on LVT)
    if cc != [1024, 95, 1024, 1024, 1024, 1024, 1024, 1024, 1024, 982, 447] {
        fails.push(format!("reading (c): {cc:?}"));
    }
    if mine != [1024, 0, 1024, 1024, 1024, 1024, 1024, 978, 1013, 982, 100] {
        fails.push(format!("the pick's device: {mine:?}"));
    }
    if out != ["drift -143 ppm ff +0.25 seed 9: 0"] {
        fails.push(format!("the runs out of the joint budget: {out:?}"));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_guarded_hold_on_seed_9() {
    // #474, item 1 (diagnostic replay on #465's failing seed 9, reported
    // separately from unseen seeds 12–13): −143 ppm with the reading 25 %
    // high on seed 9, 6144 cycles, under `GUARDED` + `WEIGHTS`, alongside
    // the stored runs under #453's `Graded(SETTLE, WEIGHTS)` (0 of 1024)
    // and #426's `State(SETTLE)` (982 of 1024, 36 out in a row).
    let n = 3 * CYCLES / 2;
    let g = [
        (
            CASES[1],
            LOOP,
            READING_ERROR,
            n,
            9,
            Schedule::Guarded(GUARDED, WEIGHTS),
        ),
        (
            CASES[1],
            LOOP,
            READING_ERROR,
            n,
            9,
            Schedule::Graded(SETTLE, WEIGHTS),
        ),
        (CASES[1], LOOP, READING_ERROR, n, 9, Schedule::State(SETTLE)),
    ];
    let (mut fails, both) = drive(&g);
    let (within, mine) = (col(&both, 0), col(&both, 1));
    let cc = col(&both, 2);
    let ce = reading_d(&both, &cc, &mut fails);
    // the 9th's 20 % ceiling at 15 %: guarded / #453 / #426
    if ce != [1024, 73, 931] {
        fails.push(format!("reading (d), 9th amplitude at 15 %: {ce:?}"));
    }
    eprintln!(
        "    the pick's device, cycles within its joint budget over the last 1024: {mine:?}; reading (c): {cc:?}"
    );
    let (w_guarded, w_graded, w_state) = (within[0], within[1], within[2]);
    eprintln!(
        "    seed 9 (-143 ppm, ff +25%, diagnostic): guarded {w_guarded}/1024 within, #453 weights {w_graded}/1024, #426 hold {w_state}/1024"
    );
    if cc != [1024, 95, 982] {
        fails.push(format!("reading (c): {cc:?}"));
    }
    if mine != [1024, 0, 982] {
        fails.push(format!("the pick's device: {mine:?}"));
    }
    if within != [1024, 0, 982] {
        fails.push(format!("seed 9 within counts: {within:?}"));
    }
    assert!(fails.is_empty(), "{joined}", joined = fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn a_guarded_hold_across_cases_on_new_seeds() {
    // #474, item 1: `Schedule::Guarded(GUARDED, WEIGHTS)` (frozen on
    // `model426` and `model453` before any run of seeds 12–14) across all
    // 5 cases (−286 ppm read ±25 %, −143 ppm read ±25 %, and the 0.06 %
    // trim offset) on unseen seeds 12, 13 and 14 (15 runs, 3 unseen seeds
    // per case), 6144 cycles.
    // Measured: 11 of 15 runs stay within the joint budget for all 1024 of
    // the last 1024 cycles; 4 exit briefly and recover before cycle 6143
    // (979/1024, longest out 45 cycles on −143 ppm read +25 % seed 12;
    // 958/1024, longest out 66 cycles on the 0.06 % trim offset seed 13;
    // 943/1024, longest out 45 cycles on −286 ppm read +25 % seed 14;
    // 810/1024, longest out 196 cycles on the 0.06 % trim offset seed 14).
    let pick: Vec<Run> = runs()
        .into_iter()
        .map(|(c, s, e, _, k, _)| {
            let h = Schedule::Guarded(GUARDED, WEIGHTS);
            (c, s, e, 3 * CYCLES / 2, k + 4 * SEEDS, h)
        })
        .collect();
    assert_eq!(pick.len(), 15);
    let (mut fails, both) = drive(&pick);
    let (within, mine) = (col(&both, 0), col(&both, 1));
    let cc = col(&both, 2);
    let ce = reading_d(&both, &cc, &mut fails);
    // the 9th's 20 % ceiling at 15 %: 11 of 15 hold (12 at 20 %)
    if ce.iter().filter(|n| **n == 1024).count() != 11 {
        fails.push(format!("reading (d), 9th amplitude at 15 %: {ce:?}"));
    }
    eprintln!(
        "    the pick's device, cycles within its joint budget over the last 1024: {mine:?}; reading (c): {cc:?}"
    );
    let out: Vec<String> = pick
        .iter()
        .zip(&within)
        .filter(|x| *x.1 < 1024)
        .map(|((c, _, e, _, k, _), n)| {
            let cname = c.name;
            format!("{cname} ff {e:+} seed {k}: {n}/1024")
        })
        .collect();
    let kept = pick.len() - out.len();
    let total = pick.len();
    eprintln!(
        "    guarded on unseen seeds 12–14: {kept} of {total} runs at 1024/1024 within the joint budget; out: {out:?}"
    );
    let want = [
        "drift -143 ppm ff +0.25 seed 12: 979/1024",
        "trim offset 0.06% ff +0.25 seed 13: 958/1024",
        "drift -286 ppm ff +0.25 seed 14: 943/1024",
        "trim offset 0.06% ff +0.25 seed 14: 810/1024",
    ];
    if out != want {
        fails.push(format!("unseen seeds 12–14 out: {out:?}, want {want:?}"));
    }
    // issue #517: on the pick's steady device (share 0.15) 8 of 15 hold, the
    // lowest 810 (#506's end-effect device, share 0.05: none, at most 17)
    // reading (c): 12 of 15 hold (LVT: 11 of 15)
    let c_want = [
        1024, 1024, 1024, 979, 1024, 1024, 1024, 1024, 988, 1024, 810, 1024, 1024, 1024, 1024,
    ];
    if cc != c_want {
        fails.push(format!("reading (c): {cc:?}"));
    }
    if mine
        != [
            1024, 1000, 1009, 976, 1024, 992, 920, 1024, 882, 1024, 810, 1024, 1024, 1024, 1024,
        ]
    {
        fails.push(format!("the pick's device: {mine:?}"));
    }
    assert!(fails.is_empty(), "{joined}", joined = fails.join("\n"));
}
