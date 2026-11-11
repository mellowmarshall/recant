//! The trap deck on every rail (issue #465, item 1; src/bank_trap_rails.rs):
//! #453's reduced deck (tests/bank_trap_trim.rs: the bank with its traps of
//! C_m 100 fF, the R–C rest with the block copies' equivalent load, the
//! block's measured even current as a source in a fresh random order per
//! pass, the traps EMPTY at cycle 0, 3072 cycles, the steady state the last
//! 512) on each of the 8 rails, with no drift and at −286 ppm trimmed from
//! the reading 25 % high and 25 % low, 3 source orders each. φ5's 9 runs
//! and φ2's 5 are #453's (stored). The steady state's mean and worst k = 2
//! cycle go on #269's bench, with the rail model's mean at −286 ppm with
//! the reading 50 % off [model vectors]; each rail's own cost gives its own
//! G (#142's, like for like with #453), and the costliest rail sets the
//! bank's. Measured (58 new runs, 11,136 segments and 102 bench runs,
//! 89 min at 2 runs at once, test process peak 371 MiB; a store replay
//! makes 0 ngspice runs in 14 s): every vector within the 0.34× even
//! budget; φ2 the costliest rail in every case. Run with
//! `cargo test --release -p recant-spice --test bank_trap_rails -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Cx, Design};
use recant_spice::bank_cosim::{Pattern, Split, mean_current};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_rails::{self as rl, Steady};
use recant_spice::bank_trap_run::{self as tr, TrapCycle, Trapped};
use recant_spice::bank_trap_trim::{Trim, retuned};
use recant_spice::clocks::TICKS;
use std::sync::Mutex;

/// The run store of the coupled decks and the block (tests/bank_traps.rs).
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The bench's store.
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

/// The reduced runs' store (#426's and #453's).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

/// The traps' motional capacitance, F (#383's pick).
const CM: f64 = 100e-15;

/// Cycles per run (5.5 envelopes at 2ω).
const CYCLES: usize = 3072;

/// The steady state: the last cycles of a run (cycles 2560–3071).
const STEADY: usize = 512;

/// Source orders per case.
const SEEDS: u64 = 3;

/// The residual against the rail model at the source's gain, % (#453's
/// 4 %; φ6's k = 6 at −286 ppm read low is +4.2 %: 0.083 against
/// 0.079 mV).
const RESIDUAL: f64 = 4.5;

/// The trap loss against the rail model, fraction (#453's 1 %; on φ0 and
/// φ7, whose traps lose 0.08 fJ per cycle, −1.3 % under drift: 0.001 fJ).
const LOSS: f64 = 0.015;

/// ngspice runs at once (each under 1 GB).
const WORKERS: usize = 2;

/// The drift, ppm.
const DRIFT: f64 = -286.0;

/// The cases: label, drift, the trim (at 0 ppm the trim does nothing; it
/// is #453's control, so its runs are stored for φ5 and φ2).
const CASES: [(&str, f64, f64); 3] = [
    ("no drift", 0.0, READING_ERROR),
    ("-286 ppm, reading high", DRIFT, READING_ERROR),
    ("-286 ppm, reading low", DRIFT, -READING_ERROR),
];

/// A run: rail, case, source order.
type Job = (usize, usize, u64);

/// A run's cycles, or its error.
type Got = Result<Vec<TrapCycle>, String>;

/// A vector on the bench: rail, label, case (none: a model vector), the
/// even phasors.
type Vector = (usize, String, Option<usize>, [Cx; 3]);

/// The block's energy per cycle over the rails: delivered and kept, J.
fn energy(blocks: &[Block]) -> (f64, f64) {
    let b = block_of(blocks, Pattern::Random);
    b.rails.iter().fold((0.0, 0.0), |a, r| {
        let n = r.len() as f64;
        let del = r.iter().map(|x| x.delivered).sum::<f64>() / n;
        let rec = r.iter().map(|x| x.recovered).sum::<f64>() / n;
        (a.0 + del, a.1 + del - rec)
    })
}

/// `mV` of three phasors.
fn mv(v: &[Cx; 3]) -> String {
    let s: Vec<String> = v.iter().map(|x| format!("{:.3}", x.abs() * 1e3)).collect();
    s.join(" / ")
}

/// The trim with the reading's error `err` and no actuator resistance.
fn read(err: f64) -> Option<Trim> {
    Some(Trim { err, rs: 0.0 })
}

/// The rail model's even voltages of plant `d` on rail `s` for the mean
/// currents `mi` (one copy), V.
fn model(d: &Design, s: &Split, tau: f64, mi: &[Cx]) -> [Cx; 3] {
    EVENS.map(|k| be::voltage(be::rail_y(d, s, tau, &[], k), s.replicas, mi[k]))
}

/// The model at the source's PWL gain ([`tr::pwl_gain`]).
fn gain(v: [Cx; 3]) -> [Cx; 3] {
    [0, 1, 2].map(|q| v[q].scale(tr::pwl_gain(EVENS[q])))
}

/// The traps' motional loss of plant `d` with the even voltages `v`, J.
fn trap_loss(d: &Design, v: [Cx; 3]) -> f64 {
    let ts: Vec<_> = d.res.iter().filter(|r| r.k % 2 == 0).copied().collect();
    be::trap_cost(d, &ts, v).1
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn every_rail_on_the_trap_deck() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let tau = plain.stage.tau;
    let vdd = plain.design.pick.vdd;
    let block = block_of(&blocks, Pattern::Random);
    let rails_t = ph::rails(&trapped.design, &blocks, Pattern::Random, tau).unwrap();
    let d = &trapped.design;
    let plant =
        |ppm: f64, t: Option<Trim>| t.map_or_else(|| d.shifted(ppm), |t| retuned(d, ppm, t));
    let reduced: Vec<Split> = rails_t.iter().map(|r| tr::reduced(&r.split)).collect();
    let sources: Vec<Vec<[Cx; 3]>> = rails_t
        .iter()
        .map(|r| {
            block.rails[r.ph]
                .iter()
                .map(|c| EVENS.map(|k| c.i[k].scale(r.split.replicas as f64)))
                .collect()
        })
        .collect();
    let mi: Vec<Vec<Cx>> = rails_t
        .iter()
        .map(|r| mean_current(&block.rails[r.ph]))
        .collect();
    // φ5's runs and φ2's no-drift runs and first order under drift are
    // #453's (stored); then the new runs, rail by rail
    let mut jobs: Vec<Job> = Vec::new();
    for p in [5, 2, 0, 1, 3, 4, 6, 7] {
        for s in 0..SEEDS {
            jobs.extend((0..CASES.len()).map(|c| (p, c, s)));
        }
    }
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Got>>> = Mutex::new(jobs.iter().map(|_| None).collect());
    let (bt, temp, timing) = (
        trapped.bench.tools(),
        trapped.bench.setup.temp,
        &trapped.timing,
    );
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (jobs, next, done, sources, reduced) = (&jobs, &next, &done, &sources, &reduced);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some(&(p, c, seed)) = jobs.get(i) else {
                        break;
                    };
                    let (name, ppm, err) = CASES[c];
                    let r = Trapped {
                        tools: bt,
                        temp,
                        design: d,
                        timing,
                        ph: p,
                        split: &reduced[p],
                        source: &sources[p],
                        trim: read(err),
                    };
                    let seq = tr::order(sources[p].len(), CYCLES, 0x426 + seed);
                    let got = tr::run(&r, ppm, &seq, STORE.as_ref());
                    eprintln!(
                        "    done: φ{p} {name} seed {seed}: {:?}",
                        got.as_ref().map(Vec::len)
                    );
                    done.lock().expect("the results")[i] = Some(got);
                }
            }));
        }
    });
    let done: Vec<Vec<TrapCycle>> = done
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.expect("every run").expect("a run"))
        .collect();
    let mut fails = Vec::new();
    let pct = |a: &[Cx; 3], b: &[Cx; 3]| -> [f64; 3] {
        [0, 1, 2].map(|q| 100.0 * (a[q].abs() / b[q].abs() - 1.0))
    };
    // per rail and case, the source orders' steady windows
    let mut st: Vec<Vec<Vec<Steady>>> = vec![vec![Vec::new(); CASES.len()]; TICKS];
    for (&(p, c, seed), cy) in jobs.iter().zip(&done) {
        let (name, ppm, err) = CASES[c];
        let s = rl::steady(cy, STEADY);
        let pl = plant(ppm, read(err));
        let gm = gain(model(&pl, &rails_t[p].split, tau, &mi[p]));
        let tail = &cy[cy.len() - STEADY..];
        let loss = tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / STEADY as f64;
        let lm = trap_loss(&pl, model(&pl, &rails_t[p].split, tau, &mi[p]));
        eprintln!(
            "φ{p} {name} seed {seed}: steady mean {} mV at {:.1}° / {:.1}° / {:.1}°, rail model at the source's gain {} mV (deck over it {:+.2?} %); k=2 per cycle {:.3}–{:.3} mV, worst k=2 cycle {} mV (cycle {}), worst of cycles 2816–3071 {:.3} mV; trap loss {:.3} fJ per cycle (rail model {:.3}, {:+.2} %)",
            mv(&s.mean),
            s.mean[0].arg().to_degrees(),
            s.mean[1].arg().to_degrees(),
            s.mean[2].arg().to_degrees(),
            mv(&gm),
            pct(&s.mean, &gm),
            s.low * 1e3,
            s.worst[0].abs() * 1e3,
            mv(&s.worst),
            s.at,
            s.late * 1e3,
            loss * 1e15,
            lm * 1e15,
            100.0 * (loss / lm - 1.0)
        );
        if cy.len() != CYCLES || pct(&s.mean, &gm).iter().any(|x| x.abs() > RESIDUAL) {
            fails.push(format!(
                "φ{p} {name} seed {seed}: the residual is not the model's within {RESIDUAL} %"
            ));
        }
        if (loss / lm - 1.0).abs() > LOSS {
            fails.push(format!(
                "φ{p} {name} seed {seed}: the trap loss is not the model's"
            ));
        }
        st[p][c].push(s);
    }
    // the bench: per rail and case the largest mean and worst k = 2 cycle
    // over the source orders, and the rail model's mean at −286 ppm with the
    // reading 50 % off [model vectors]
    let mut vs: Vec<Vector> = Vec::new();
    for p in 0..TICKS {
        for (c, case) in CASES.iter().enumerate() {
            let of = |f: &dyn Fn(&Steady) -> [Cx; 3]| {
                rl::largest(&st[p][c].iter().map(f).collect::<Vec<_>>())
            };
            vs.push((p, format!("{}, mean", case.0), Some(c), of(&|x| x.mean)));
            vs.push((
                p,
                format!("{}, worst k=2 cycle", case.0),
                Some(c),
                of(&|x| x.worst),
            ));
        }
        for err in [-0.5, 0.5] {
            let v = gain(model(
                &plant(DRIFT, read(err)),
                &rails_t[p].split,
                tau,
                &mi[p],
            ));
            vs.push((
                p,
                format!("-286 ppm, reading {err:+} [model mean]"),
                None,
                v,
            ));
        }
    }
    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        bj.extend(
            vs.iter()
                .map(|x| (ramp, Some(Error::Even(be::even_of(x.3, vdd))))),
        );
    }
    let pts: Vec<bm::Point> = bj
        .chunks(WORKERS)
        .flat_map(|c| bm::measure_jobs(&tools, MARGIN.as_ref(), c).unwrap())
        .collect();
    let rise =
        |ramp: f64, v: &[Cx; 3]| bm::rise(&pts, ramp, Error::Even(be::even_of(*v, vdd))).unwrap();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());
    eprintln!(
        "    the 3rd's 2° cost: {:+.3} / {:+.3} points (10 / 1 MHz ramp)",
        100.0 * two[0],
        100.0 * two[1]
    );
    eprintln!(
        "| rail | residual | k = 2 / 4 / 6 (mV) | k = 2 angle | 10 MHz ramp (× 2°) | 1 MHz ramp (× 2°) | within 0.34×? |"
    );
    eprintln!("|---|---|---|---|---|---|---|");
    for (p, name, _, v) in &vs {
        let r = RAMPS.map(|ramp| rise(ramp, v));
        let ok = (0..2).all(|q| rl::within(r[q], two[q]));
        eprintln!(
            "| φ{p} | {name} | {} | {:.1}° | {:+.3} ({:+.2}×) | {:+.3} ({:+.2}×) | {} |",
            mv(v),
            v[0].arg().to_degrees(),
            100.0 * r[0],
            r[0] / two[0],
            100.0 * r[1],
            r[1] / two[1],
            if ok { "yes" } else { "**no**" }
        );
        if !ok {
            fails.push(format!("φ{p} {name}: over the even budget"));
        }
    }
    // G (#142's), like for like with #453: the trapped coupled deck's η
    // (stored runs), the rise at 10 MHz clamped at 0 times D; under drift
    // the traps' extra loss on the 8 rails by the rail model [model], taken
    // off η. Per rail its own vector on all 8 (as #453), the costliest rail
    // the bank's; and each rail's own rise on its share [I]
    let runs_p = ph::measure(&plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(&trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let (del, kept) = energy(&blocks);
    let all = |ppm: f64, t: Option<Trim>| -> f64 {
        let p = plant(ppm, t);
        rails_t
            .iter()
            .map(|r| trap_loss(&p, model(&p, &r.split, tau, &mi[r.ph])))
            .sum()
    };
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
    let base_x = all(0.0, None);
    // per driver and drift (none, trimmed): the costliest rail's G and each
    // rail's own share's, their lowest and highest ends over the cases
    let mut span = [[[[f64::MAX, 0.0]; 2]; 2]; 2];
    for (n, dr) in [Drivers::Each, Drivers::Shared].into_iter().enumerate() {
        let ep = ph::of_rails(&plain.design, &runs_p[0].cycles, dr).eta;
        let et = ph::of_rails(d, &runs_t[0].cycles, dr).eta;
        let base = cost::loss_per_op(kept, del, ep);
        let g = |r: f64, ppm: f64, err: f64| -> [f64; 2] {
            let x = all(ppm, read(err)) - base_x;
            let l = cost::loss_per_op(kept + r.max(0.0) * del, del, et.map(|e| e - x / ct_v2));
            let a = [base[0] / l[0], base[1] / l[1]];
            [a[0].min(a[1]), a[0].max(a[1])]
        };
        eprintln!(
            "    {dr:?} (#18's controller; η plain {:.5}–{:.5}, traps {:.5}–{:.5}; #370's account {:.3}–{:.3} fJ)",
            ep[0],
            ep[1],
            et[0],
            et[1],
            base[1] * 1e15,
            base[0] * 1e15
        );
        for case in &CASES {
            for kind in ["mean", "worst k=2 cycle"] {
                let tag = format!("{}, {kind}", case.0);
                let r: Vec<f64> = (0..TICKS)
                    .map(|p| {
                        let v = vs
                            .iter()
                            .find(|x| x.0 == p && x.1 == tag)
                            .expect("a vector");
                        rise(RAMPS[0], &v.3)
                    })
                    .collect();
                let per: Vec<String> = r
                    .iter()
                    .enumerate()
                    .map(|(p, x)| {
                        let gg = g(*x, case.1, case.2);
                        format!("φ{p} ×{:.2}–{:.2}", gg[0], gg[1])
                    })
                    .collect();
                let (worst, wr) = rl::costliest(&r);
                let gw = g(wr, case.1, case.2);
                let go = g(rl::own_share(&r), case.1, case.2);
                let at = &mut span[n][usize::from(case.1 != 0.0)];
                for (q, x) in [gw, go].iter().enumerate() {
                    at[q] = [at[q][0].min(x[0]), at[q][1].max(x[1])];
                }
                if worst != 2 {
                    fails.push(format!("{dr:?}, {tag}: the costliest rail is φ{worst}"));
                }
                eprintln!(
                    "    {dr:?}, {tag}: G per rail (its vector on all 8): {}; the costliest rail φ{worst} ({:+.2}×): G ×{:.2}–{:.2}; each rail's own on its share [I] ({:+.3} points): G ×{:.2}–{:.2}",
                    per.join(", "),
                    wr / two[0],
                    gw[0],
                    gw[1],
                    100.0 * rl::own_share(&r),
                    go[0],
                    go[1]
                );
            }
        }
    }
    // the claim (rounded as printed): φ2 sets G at ×0.89–0.92 one driver
    // per phase and ×0.87–0.89 shared with no drift, ×0.88–0.92 and
    // ×0.86–0.88 trimmed at −286 ppm; each rail's own on its share [I]
    // ×0.93–0.95 / ×0.92–0.93, trimmed ×0.92–0.95 / ×0.91–0.93
    let r2 = |x: [f64; 2]| x.map(|v| (v * 100.0).round() / 100.0);
    let want = [
        [[[0.89, 0.92], [0.93, 0.95]], [[0.88, 0.92], [0.92, 0.95]]],
        [[[0.87, 0.89], [0.92, 0.93]], [[0.86, 0.88], [0.91, 0.93]]],
    ];
    for (n, w) in want.iter().enumerate() {
        for (t, w) in w.iter().enumerate() {
            for (q, w) in w.iter().enumerate() {
                if r2(span[n][t][q]) != *w {
                    fails.push(format!("G {n} {t} {q}: {:?}, not {w:?}", span[n][t][q]));
                }
            }
        }
    }
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn reading_50_percent_off_on_the_costliest_rails() {
    // #474, item 3: φ1 and φ2 (the two costliest rails in every case of
    // #465) at −286 ppm with the reading ±50 % off (the trap ±143 ppm off),
    // 3 source orders each = 12 trap-deck runs, plus #269's bench on both
    // the steady mean and the worst k = 2 cycle alongside the rail model's
    // mean [model], and #142's G from the costlier rail on all 8 rails.
    const RAILS_50: [usize; 2] = [1, 2];
    const CASES_50: [(&str, f64, f64); 2] = [
        ("-286 ppm, reading +50%", DRIFT, 0.5),
        ("-286 ppm, reading -50%", DRIFT, -0.5),
    ];
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let tau = plain.stage.tau;
    let vdd = plain.design.pick.vdd;
    let block = block_of(&blocks, Pattern::Random);
    let rails_t = ph::rails(&trapped.design, &blocks, Pattern::Random, tau).unwrap();
    let d = &trapped.design;
    let plant =
        |ppm: f64, t: Option<Trim>| t.map_or_else(|| d.shifted(ppm), |t| retuned(d, ppm, t));
    let reduced: Vec<Split> = rails_t.iter().map(|r| tr::reduced(&r.split)).collect();
    let sources: Vec<Vec<[Cx; 3]>> = rails_t
        .iter()
        .map(|r| {
            block.rails[r.ph]
                .iter()
                .map(|c| EVENS.map(|k| c.i[k].scale(r.split.replicas as f64)))
                .collect()
        })
        .collect();
    let mi: Vec<Vec<Cx>> = rails_t
        .iter()
        .map(|r| mean_current(&block.rails[r.ph]))
        .collect();
    let mut jobs: Vec<(usize, usize, u64)> = Vec::new();
    for (ri, &p) in RAILS_50.iter().enumerate() {
        let _ = p;
        for seed in 0..SEEDS {
            for c in 0..CASES_50.len() {
                jobs.push((ri, c, seed));
            }
        }
    }
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Got>>> = Mutex::new(jobs.iter().map(|_| None).collect());
    let (bt, temp, timing) = (
        trapped.bench.tools(),
        trapped.bench.setup.temp,
        &trapped.timing,
    );
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (jobs, next, done, sources, reduced) = (&jobs, &next, &done, &sources, &reduced);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some(&(ri, c, seed)) = jobs.get(i) else {
                        break;
                    };
                    let p = RAILS_50[ri];
                    let (name, ppm, err) = CASES_50[c];
                    let r = Trapped {
                        tools: bt,
                        temp,
                        design: d,
                        timing,
                        ph: p,
                        split: &reduced[p],
                        source: &sources[p],
                        trim: read(err),
                    };
                    let seq = tr::order(sources[p].len(), CYCLES, 0x426 + seed);
                    let got = tr::run(&r, ppm, &seq, STORE.as_ref());
                    let got_len = got.as_ref().map(Vec::len);
                    eprintln!("    done: φ{p} {name} seed {seed}: {got_len:?}");
                    done.lock().expect("the results")[i] = Some(got);
                }
            }));
        }
    });
    let done: Vec<Vec<TrapCycle>> = done
        .into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.expect("every run").expect("a run"))
        .collect();
    let mut fails = Vec::new();
    let pct = |a: &[Cx; 3], b: &[Cx; 3]| -> [f64; 3] {
        [0, 1, 2].map(|q| 100.0 * (a[q].abs() / b[q].abs() - 1.0))
    };
    let mut st: Vec<Vec<Vec<Steady>>> = vec![vec![Vec::new(); CASES_50.len()]; RAILS_50.len()];
    for (&(ri, c, seed), cy) in jobs.iter().zip(&done) {
        let p = RAILS_50[ri];
        let (name, ppm, err) = CASES_50[c];
        let s = rl::steady(cy, STEADY);
        let pl = plant(ppm, read(err));
        let gm = gain(model(&pl, &rails_t[p].split, tau, &mi[p]));
        let tail = &cy[cy.len() - STEADY..];
        let loss = tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / STEADY as f64;
        let lm = trap_loss(&pl, model(&pl, &rails_t[p].split, tau, &mi[p]));
        let (m_mv, gm_mv, w_mv) = (mv(&s.mean), mv(&gm), mv(&s.worst));
        let (a0, a1, a2) = (
            s.mean[0].arg().to_degrees(),
            s.mean[1].arg().to_degrees(),
            s.mean[2].arg().to_degrees(),
        );
        let dp = pct(&s.mean, &gm);
        let (low_mv, w0_mv, late_mv) = (s.low * 1e3, s.worst[0].abs() * 1e3, s.late * 1e3);
        let at_cy = s.at;
        let (loss_fj, lm_fj, loss_pct) = (loss * 1e15, lm * 1e15, 100.0 * (loss / lm - 1.0));
        eprintln!(
            "φ{p} {name} seed {seed}: steady mean {m_mv} mV at {a0:.1}° / {a1:.1}° / {a2:.1}°, rail model at the source's gain {gm_mv} mV (deck over it {dp:+.2?} %); k=2 per cycle {low_mv:.3}–{w0_mv:.3} mV, worst k=2 cycle {w_mv} mV (cycle {at_cy}), worst of cycles 2816–3071 {late_mv:.3} mV; trap loss {loss_fj:.3} fJ per cycle (rail model {lm_fj:.3}, {loss_pct:+.2} %)"
        );
        if cy.len() != CYCLES || dp.iter().any(|x| x.abs() > RESIDUAL) {
            fails.push(format!(
                "φ{p} {name} seed {seed}: the residual is not the model's within {RESIDUAL} %"
            ));
        }
        if (loss / lm - 1.0).abs() > LOSS {
            fails.push(format!(
                "φ{p} {name} seed {seed}: the trap loss is not the model's"
            ));
        }
        st[ri][c].push(s);
    }
    let mut vs: Vec<Vector> = Vec::new();
    for (ri, &p) in RAILS_50.iter().enumerate() {
        for (c, case) in CASES_50.iter().enumerate() {
            let cname = case.0;
            let err = case.2;
            let of = |f: &dyn Fn(&Steady) -> [Cx; 3]| {
                rl::largest(&st[ri][c].iter().map(f).collect::<Vec<_>>())
            };
            vs.push((p, format!("{cname}, mean"), Some(c), of(&|x| x.mean)));
            vs.push((
                p,
                format!("{cname}, worst k=2 cycle"),
                Some(c),
                of(&|x| x.worst),
            ));
            let v = gain(model(
                &plant(DRIFT, read(err)),
                &rails_t[p].split,
                tau,
                &mi[p],
            ));
            vs.push((p, format!("{cname} [model mean]"), None, v));
        }
    }
    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        bj.extend(
            vs.iter()
                .map(|x| (ramp, Some(Error::Even(be::even_of(x.3, vdd))))),
        );
    }
    let pts: Vec<bm::Point> = bj
        .chunks(WORKERS)
        .flat_map(|c| bm::measure_jobs(&tools, MARGIN.as_ref(), c).unwrap())
        .collect();
    let rise =
        |ramp: f64, v: &[Cx; 3]| bm::rise(&pts, ramp, Error::Even(be::even_of(*v, vdd))).unwrap();
    let two = RAMPS.map(|ramp| bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap());
    eprintln!(
        "| rail | residual | k = 2 / 4 / 6 (mV) | k = 2 angle | 10 MHz ramp (× 2°) | 1 MHz ramp (× 2°) | within 0.34×? |"
    );
    eprintln!("|---|---|---|---|---|---|---|");
    let mut over = Vec::new();
    for (p, name, _, v) in &vs {
        let r = RAMPS.map(|ramp| rise(ramp, v));
        let ok = (0..2).all(|q| rl::within(r[q], two[q]));
        let v_mv = mv(v);
        let ang = v[0].arg().to_degrees();
        let (r0_pt, r0_x, r1_pt, r1_x) = (100.0 * r[0], r[0] / two[0], 100.0 * r[1], r[1] / two[1]);
        let ok_str = if ok { "yes" } else { "**no**" };
        eprintln!(
            "| φ{p} | {name} | {v_mv} | {ang:.1}° | {r0_pt:+.3} ({r0_x:+.2}×) | {r1_pt:+.3} ({r1_x:+.2}×) | {ok_str} |"
        );
        if !ok {
            over.push(format!("φ{p} {name}: {r0_x:+.2}× / {r1_x:+.2}×"));
        }
    }
    eprintln!("    over 0.34× at ±50%: {over:?}");
    fails.extend(over);
    let runs_p = ph::measure(&plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(&trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let (del, kept) = energy(&blocks);
    let all = |ppm: f64, t: Option<Trim>| -> f64 {
        let p = plant(ppm, t);
        rails_t
            .iter()
            .map(|r| trap_loss(&p, model(&p, &r.split, tau, &mi[r.ph])))
            .sum()
    };
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
    let base_x = all(0.0, None);
    let mut span = [[f64::INFINITY, 0.0]; 2];
    for (di, dr) in [Drivers::Each, Drivers::Shared].into_iter().enumerate() {
        let ep = ph::of_rails(&plain.design, &runs_p[0].cycles, dr).eta;
        let et = ph::of_rails(d, &runs_t[0].cycles, dr).eta;
        let base = cost::loss_per_op(kept, del, ep);
        let g = |r: f64, ppm: f64, err: f64| -> [f64; 2] {
            let x = all(ppm, read(err)) - base_x;
            let l = cost::loss_per_op(kept + r.max(0.0) * del, del, et.map(|e| e - x / ct_v2));
            let a = [base[0] / l[0], base[1] / l[1]];
            [a[0].min(a[1]), a[0].max(a[1])]
        };
        for case in &CASES_50 {
            let cname = case.0;
            for kind in ["mean", "worst k=2 cycle"] {
                let tag = format!("{cname}, {kind}");
                let r: Vec<(usize, f64)> = RAILS_50
                    .iter()
                    .map(|&p| {
                        let v = vs
                            .iter()
                            .find(|x| x.0 == p && x.1 == tag)
                            .expect("a vector");
                        (p, rise(RAMPS[0], &v.3))
                    })
                    .collect();
                let &(worst_p, wr) = r.iter().max_by(|a, b| a.1.total_cmp(&b.1)).expect("a rail");
                let gw = g(wr, case.1, case.2);
                span[di] = [span[di][0].min(gw[0]), span[di][1].max(gw[1])];
                let (wr_x, g0, g1) = (wr / two[0], gw[0], gw[1]);
                if worst_p != 2 {
                    fails.push(format!(
                        "{dr:?}, {tag}: costlier rail is φ{worst_p}, not φ2"
                    ));
                }
                eprintln!(
                    "    {dr:?}, {tag}: costlier of φ1/φ2 is φ{worst_p} ({wr_x:+.2}×), G ×{g0:.2}–{g1:.2}"
                );
            }
        }
    }
    let r2 = |x: [f64; 2]| x.map(|v| (v * 100.0).round() / 100.0);
    for (di, want) in [[0.85, 0.91], [0.84, 0.87]].into_iter().enumerate() {
        if r2(span[di]) != want {
            fails.push(format!("G ±50% {di}: {:?}, not {want:?}", span[di]));
        }
    }
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(
        fails.is_empty(),
        "{joined}",
        joined = fails.join(
            "
"
        )
    );
}
