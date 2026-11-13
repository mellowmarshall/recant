//! Drift relock for the slow loop in ngspice (issue #383, item 2;
//! src/bank_relock.rs) at the 10 MHz #290 pick: #18's bank on φ3 with
//! #18's R–C rail, against #18's 143 and 286 ppm drifts and #295's 0.06%
//! trim offset, M = 32 and 128, with each harmonic's step a tenth of its
//! derived margin, alone and with a drift feed-forward whose reading is
//! 25% high or low. Run with
//! `cargo test --release -p recant-spice --test bank_relock -- --ignored --nocapture`.
//! Each 16-cycle ngspice segment is stored as it ends ([`STORE`]).

use recant_spice::asap7;
use recant_spice::bank_cosim as bc;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_margins::LVT_070;
use recant_spice::bank_relock::{Law, PLAIN, READING_ERROR, joint_on, relock_on};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_run::{self as sr, CASES, Case, Looped, Plant};
use std::sync::Mutex;

/// The bench's store (shared with tests/bank_cosim.rs).
const BENCH: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The segments' store (shared with tests/bank_slow.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow");

/// Noise seeds per case.
const SEEDS: usize = 3;

/// Loop runs at once (each holds one ngspice segment at a time).
const WORKERS: usize = 5;

/// The runs: case, loop, law, cycles.
fn groups() -> Vec<(Case, Slow, Law, usize)> {
    let mut g = Vec::new();
    let scaled = Law {
        scaled: true,
        ..PLAIN
    };
    for (m, n) in [(32, 1024), (128, 2048)] {
        let s = Slow { m, ..SLOW };
        // the trim offset must still hold with the larger step
        g.push((CASES[0], s, scaled, n));
        for c in &CASES[1..] {
            // the larger step alone, twice as long
            g.push((*c, s, scaled, 2 * n));
            for e in [READING_ERROR, -READING_ERROR] {
                let law = Law {
                    scaled: true,
                    ff: Some(e),
                    ..PLAIN
                };
                // every feed-forward run at least 2048 cycles: does the
                // relock stay?
                g.push((*c, s, law, n.max(2048)));
            }
        }
    }
    g
}

/// (The derived margins here are #383's on #269's `LVT` bench, the record's
/// own; issue #506.) The first cycle from which `m` cycles in a row are within the derived
/// margins (the first lock), and after it: the cycles out, the last cycle
/// out, and the 9th's worst |amplitude| (fraction) and |phase| (°).
fn after_lock(
    d: &recant_spice::bank::Design,
    cy: &[sr::Cycle],
    m: usize,
) -> Option<(usize, usize, Option<usize>, f64, f64)> {
    let ok: Vec<bool> = cy
        .iter()
        .map(|y| joint_on(d, y, &LVT_070.set, [1.0; 4]))
        .collect();
    let first = (0..cy.len().saturating_sub(m)).find(|&n| ok[n..n + m].iter().all(|x| *x))?;
    let out = (first..cy.len()).filter(|&n| !ok[n]).count();
    let last = (first..cy.len()).rev().find(|&n| !ok[n]);
    let w9 = cy[first..]
        .iter()
        .filter_map(|y| bc::errors(d, &y.v).last().copied())
        .fold((0.0f64, 0.0f64), |a, x| {
            (a.0.max(x.1.abs()), a.1.max(x.2.abs()))
        });
    Some((first, out, last, w9.0, w9.1))
}

/// The noise seed `n` of a run, from its own settings.
fn seed(c: &Case, s: &Slow, law: &Law, n: usize) -> u64 {
    let text = format!("{} {s:?} {law:?} seed {n}", c.name);
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_relocks_drift_with_a_scaled_step_and_feed_forward() {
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
    let runs: Vec<(Case, Slow, Law, usize, usize)> = groups()
        .into_iter()
        .flat_map(|(c, s, l, n)| (0..SEEDS).map(move |k| (c, s, l, n, k)))
        .collect();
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
                    let Some((c, sl, law, n, k)) = runs.get(i) else {
                        break;
                    };
                    let r = sr::run(p, c, sl, law, (*n, seed(c, sl, law, *k)), STORE.as_ref());
                    done.lock().expect("the results")[i] = Some(r);
                }
            }));
        }
    });
    let done = done.into_inner().expect("the results");
    let mut fails = Vec::new();
    for ((c, sl, law, n, k), r) in runs.iter().zip(done) {
        let r = match r.expect("every run") {
            Ok(r) => r,
            Err(e) => {
                fails.push(format!("{}: {e}", c.name));
                continue;
            }
        };
        let cy = &r.cycles;
        let never = |x: Option<usize>| x.map_or("never".into(), |n| n.to_string());
        let (rd, r18) = (relock_on(d, cy, &LVT_070.set), sr::relock(d, cy, false));
        let out_d = cy
            .iter()
            .filter(|y| !joint_on(d, y, &LVT_070.set, [1.0; 4]))
            .count();
        let band = cy[cy.len() - 256..]
            .iter()
            .map(|y| y.band)
            .fold(0.0, f64::max);
        let w9 = cy[cy.len() - 256..]
            .iter()
            .filter_map(|y| bc::errors(d, &y.v).last().copied())
            .fold((0.0f64, 0.0f64), |a, x| {
                (a.0.max(x.1.abs()), a.1.max(x.2.abs()))
            });
        eprintln!(
            "{} | M {} | {} | ff {} | seed {k} | {} cycles | relock (derived, LVT #383) {} | relock (#18) {} | out (derived, LVT #383) {out_d} | last 256: wave {:.4} %, k=9 {:.2} % / {:.2}°",
            c.name,
            sl.m,
            if law.scaled { "scaled" } else { "plain" },
            law.ff
                .map_or("none".into(), |e| format!("{:+.0}%", 100.0 * e)),
            cy.len(),
            never(rd),
            never(r18),
            100.0 * band,
            100.0 * w9.0,
            w9.1
        );
        if let Some(ff) = law.ff {
            let a = after_lock(d, cy, sl.m);
            eprintln!(
                "    after the first lock (M cycles in a row within the derived margins, LVT #383), ff {:+.0}% seed {k}: {}",
                100.0 * ff,
                a.map_or("never locked".into(), |(f, o, l, a9, p9)| format!(
                    "first lock at {f}, {o} cycles out after it, last out {}, k=9 worst after it {:.2} % / {:.2}°",
                    l.map_or("none".into(), |x| x.to_string()),
                    100.0 * a9,
                    p9
                ))
            );
        }
        if cy.len() != *n || cy.iter().any(|y| !y.band.is_finite()) {
            fails.push(format!("{}: {} cycles", c.name, cy.len()));
        }
    }
    eprintln!(
        "    runs: {}, cycles: {}",
        runs.len(),
        runs.iter().map(|r| r.3).sum::<usize>()
    );
    let (ended, wrong) = recant_spice::ngspice::audit();
    eprintln!("    ngspice segments run in this process: {ended}");
    fails.extend(wrong);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
