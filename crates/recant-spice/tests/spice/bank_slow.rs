//! The slow sign-LMS loop in ngspice (issue #370, items 3 and 4;
//! src/bank_slow.rs, src/bank_slow_run.rs, src/bank_slow_segment.rs,
//! src/bank_slow_cost.rs) at the 10 MHz #290 pick: #18's bank on φ3 with #18's R–C rail, against
//! #295's 0.06% trim offset and #18's 143 and 286 ppm drifts, M = 32 and
//! 128. Run with
//! `cargo test --release -p recant-spice --test bank_slow -- --ignored --nocapture`.
//! Each 16-cycle ngspice segment is stored as it ends ([`STORE`]).

use recant_spice::asap7;
use recant_spice::bank::Design;
use recant_spice::bank_cosim as bc;
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_lock::WAVE_MARGIN;
use recant_spice::bank_margins::LVT_070;
use recant_spice::bank_relock::{PLAIN, joint_on, relock_on};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_cost::{self as cost, COST};
use recant_spice::bank_slow_run::{self as sr, CASES, Case, Cycle, Plant};

/// The bench's store (shared with tests/bank_cosim.rs).
const BENCH: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The segments' store.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-slow");

/// Noise seeds per case (the comparators' noise decides the relock).
const SEEDS: usize = 3;

/// The window the settled error is judged on, cycles.
const TAIL: usize = 256;

/// The runs: case, loop, cycles. The drifts at M = 32 and the trim offset
/// at M = 128 run as long as relock needs (the integral steps to the case's
/// drive, printed); the drifts at M = 128 need 62,000–119,000 and run 1024.
/// `M = 128, step 0.4` has M = 32's drive step per update (`δ ∝ step/M`).
fn groups() -> Vec<(Case, Slow, usize)> {
    let mut g = Vec::new();
    for (c, n) in CASES.iter().zip([1024, 8192, 8192]) {
        g.push((*c, SLOW, n));
    }
    for (c, n) in CASES.iter().zip([4096, 1024, 1024]) {
        g.push((*c, Slow { m: 128, ..SLOW }, n));
    }
    for c in CASES {
        g.push((
            c,
            Slow {
                m: 128,
                step: 0.4,
                ..SLOW
            },
            2048,
        ));
    }
    // the comparators' offset at the top of its range, with and without
    // chopping
    for chop in [true, false] {
        let s = Slow {
            offset: 5e-3,
            chop,
            ..SLOW
        };
        g.push((CASES[0], s, 1024));
    }
    // the causes of a failing loop: a gear on the integral step (doubled
    // while the sign repeats, up to 16 times), and no proportional step
    g.push((CASES[0], Slow { gears: 4, ..SLOW }, 1024));
    g.push((CASES[0], Slow { p: 0.0, ..SLOW }, 1024));
    g
}

/// The noise seed `n` of a run: from its own settings, not its place
/// (seed 0 is the first slice's).
fn seed(c: &Case, s: &Slow, n: usize) -> u64 {
    let text = match n {
        0 => format!("{} {s:?}", c.name),
        _ => format!("{} {s:?} seed {n}", c.name),
    };
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The worst |amplitude| and |phase| error of each harmonic over `c`.
fn worst(d: &Design, c: &[Cycle]) -> String {
    let mut w: Vec<(usize, f64, f64)> = d.bank.harmonics().map(|k| (k, 0.0, 0.0)).collect();
    for y in c {
        for (n, (_, a, p)) in bc::errors(d, &y.v).into_iter().enumerate() {
            w[n].1 = w[n].1.max(a.abs());
            w[n].2 = w[n].2.max(p.abs());
        }
    }
    let band = c.iter().map(|y| y.band).fold(0.0, f64::max);
    let s: Vec<String> = w
        .iter()
        .map(|x| format!("{}:{:.4}/{:.3}°", x.0, x.1, x.2))
        .collect();
    format!(
        "in-band wave {band:.5} (margin {WAVE_MARGIN}); {}",
        s.join(" ")
    )
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_slow_loop_relocks_against_trim_offset_and_drift() {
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
    let runs: Vec<(Case, Slow, usize, usize)> = groups()
        .into_iter()
        .flat_map(|(c, sl, n)| (0..SEEDS).map(move |k| (c, sl, n, k)))
        .collect();
    let done: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = runs
            .iter()
            .map(|(c, sl, n, k)| {
                let p = &p;
                let sd = seed(c, sl, *k);
                s.spawn(recant_meter::carry(move || {
                    sr::run(p, c, sl, &PLAIN, (*n, sd), STORE.as_ref())
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a loop run"))
            .collect()
    });
    let mut fails = Vec::new();
    for ((c, sl, n, k), r) in runs.iter().zip(done) {
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                fails.push(format!("{}: {e}", c.name));
                continue;
            }
        };
        let cy = &r.cycles;
        let never = |x: Option<usize>| x.map_or("never".into(), |n| n.to_string());
        let out = cy.iter().filter(|y| !sr::locked(d, y, false)).count();
        let out_d = cy
            .iter()
            .filter(|y| !joint_on(d, y, &LVT_070.set, [1.0; 4]))
            .count();
        if *k == 0 {
            eprintln!(
                "### {}, M {}, step {}, gears {}, p {}, offset {} mV{}, noise {} mV ({} cycles, {} updates per seed)",
                c.name,
                sl.m,
                sl.step,
                sl.gears,
                sl.p,
                sl.offset * 1e3,
                if sl.chop { " chopped" } else { "" },
                sl.noise * 1e3,
                cy.len(),
                r.drives.len() - 1
            );
            for (i, w) in cy.chunks(sl.m.max(cy.len() / 16)).enumerate() {
                eprintln!(
                    "    seed 0, cycles {}–{}: {}",
                    i * w.len(),
                    (i + 1) * w.len() - 1,
                    worst(d, w)
                );
            }
        }
        eprintln!(
            "    seed {k}: out of #18's margins on {out} cycles, locked from {}; out of the derived margins (#383's LVT) on {out_d}, locked from {}; last {TAIL} cycles: {}",
            never(sr::relock(d, cy, false)),
            never(relock_on(d, cy, &LVT_070.set)),
            worst(d, &cy[cy.len() - TAIL..])
        );
        if cy.len() != *n || cy.iter().any(|y| !y.band.is_finite()) {
            fails.push(format!("{}: {} cycles", c.name, cy.len()));
        }
    }
    // the integral steps from the nominal drive to the drive that holds
    // each case's plant: the updates (and cycles) a relock needs at least
    for c in CASES {
        let (want, from) = (sr::needed(d, p.tau, &c), sr::nominal(d, p.tau));
        for m in [32, 128] {
            let (_, dh) = Slow { m, ..SLOW }.deltas(d);
            let (k, n) = d
                .bank
                .harmonics()
                .zip(want.j.iter().zip(&from.j))
                .zip(&dh)
                .map(|((k, (a, b)), s)| {
                    let x = *a - *b;
                    (k, x.re.abs().max(x.im.abs()) / s)
                })
                .fold((0, 0.0f64), |a, x| if x.1 > a.1 { x } else { a });
            eprintln!(
                "### {}, M {m}: the drive must move by {n:.0} integral steps (k={k}): at least {:.0} cycles to relock",
                c.name,
                n * m as f64
            );
        }
    }
    // item 4: the loop's energy per phase and the kT floor per update
    for m in [32, 128] {
        let s = Slow { m, ..SLOW };
        let (lo, hi) = COST.per_cycle(&s);
        eprintln!(
            "### energy, M {m} (per phase per cycle, [I]): comparisons 8 × {:.0}–{:.0} fJ, counters {:.0}–{:.0} fJ, drive step {:.0}–{:.0} fJ / {m}: {:.1}–{:.1} fJ",
            COST.comparison.0 * 1e15,
            COST.comparison.1 * 1e15,
            COST.counters.0 * 1e15,
            COST.counters.1 * 1e15,
            COST.step.0 * 1e15,
            COST.step.1 * 1e15,
            lo * 1e15,
            hi * 1e15
        );
        let f: Vec<String> = cost::floor(d)
            .iter()
            .map(|(k, a, b)| {
                format!(
                    "k={k} {:.3}–{:.3} fJ per update, {:.3}–{:.3} fJ per cycle",
                    a * 1e15,
                    b * 1e15,
                    a / m as f64 * 1e15,
                    b / m as f64 * 1e15
                )
            })
            .collect();
        eprintln!("    kT floor: {}", f.join("; "));
    }
    // the segments are admitted by the process's budget one ngspice run
    // at a time; every run ended within its estimate
    let (ended, wrong) = recant_spice::ngspice::audit();
    eprintln!("    ngspice segments run in this process: {ended}");
    fails.extend(wrong);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
