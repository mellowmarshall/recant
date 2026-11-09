//! A trim for the traps under drift (issue #453, item 1;
//! src/bank_trap_trim.rs): #426's reduced deck of φ5 (tests/bank_trap_run.rs:
//! the bank with its traps of C_m 100 fF, the R–C rest with the block
//! copies' equivalent load, the block's measured even current as a source
//! in a fresh random order per pass, the traps EMPTY at cycle 0, 3072
//! cycles, the steady state the last 512), with each trap's L_m retuned
//! from the temperature reading. The reading is 25 % high and 25 % low
//! (the trap then sits +71.5 / −71.5 ppm off at −286 ppm), 3 source
//! orders each, at −286 and −143 ppm; at 0 ppm the trim does nothing
//! (#426's stored runs are the control), and #426's untrimmed drift runs
//! are the reference. The test asserts the residual (the rail model at the
//! source's gain within 4 %), the traps' loss (1 %), and that the trim
//! cuts the −286 ppm residual to within 1.3× of no drift. The steady
//! state's mean and its worst k = 2 cycle go on #269's bench, with G as
//! #426's, like for like. Measured (13 new runs, 2496 segments, 22 min at
//! 2 runs at once, test process peak 878 MiB): at −286 ppm the trimmed
//! k = 2 mean is 1.248 mV (reading high) and 1.447 mV (reading low), ×1.04
//! and ×1.20 no drift's 1.202 (untrimmed ×3.06); every trimmed vector
//! costs −0.03× to −0.12× the 3rd's 2° on the bench. `the_trim_on_phi2`:
//! the same on φ2 (6 new runs, 479 s): 1.171 / 1.358 mV trimmed at
//! −286 ppm, no drift 1.129; its residual costs +0.14× to +0.19×. Run with
//! `cargo test --release -p recant-spice --test bank_trap_trim -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Cx, Design};
use recant_spice::bank_cosim::{Pattern, Split, mean_current};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_relock::READING_ERROR;
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_run::{self as tr, TrapCycle, Trapped};
use recant_spice::bank_trap_trim::{Trim, detune, retuned};
use recant_spice::clocks::TICKS;
use std::sync::Mutex;

/// The run store of the coupled decks and the block (tests/bank_traps.rs).
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The bench's store.
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

/// The reduced runs' store (#426's).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

/// The traps' motional capacitance, F (#383's pick).
const CM: f64 = 100e-15;

/// The rail (#398's worst).
const PH: usize = 5;

/// Cycles per run (5.5 envelopes at 2ω).
const CYCLES: usize = 3072;

/// The steady state: the last cycles of a run (cycles 2560–3071).
const STEADY: usize = 512;

/// Source orders per trimmed case.
const SEEDS: u64 = 3;

/// The residual against the rail model at the source's gain, %.
const RESIDUAL: f64 = 4.0;

/// The trap loss against the rail model, fraction.
const LOSS: f64 = 0.01;

/// The trimmed −286 ppm mean k = 2 residual against no drift's, at most.
const TRIMMED: f64 = 1.3;

/// The actuator's series resistances costed by the rail model, Ω.
const RS: [f64; 3] = [0.5, 1.0, 2.0];

/// ngspice runs at once (each under 1 GB).
const WORKERS: usize = 2;

/// A run: label, drift, the trim, source order.
type Job = (String, f64, Option<Trim>, u64);

/// A run's cycles, or its error.
type Got = Result<Vec<TrapCycle>, String>;

/// A residual on the bench: label, drift, the trim, the even phasors,
/// measured (else the rail model's).
type Bench = (String, f64, Option<Trim>, [Cx; 3], bool);

/// A run's steady state: label, drift, the trim, the mean even phasors,
/// the worst k = 2 cycle's.
type Steady = (String, f64, Option<Trim>, [Cx; 3], [Cx; 3]);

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

/// The mean even phasors over `c`.
fn mean(c: &[TrapCycle]) -> [Cx; 3] {
    let n = c.len() as f64;
    EVENS.map(|k| {
        c.iter()
            .fold(Cx::default(), |a, y| a + y.v[k])
            .scale(1.0 / n)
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
fn a_trim_from_the_reading_holds_the_traps_under_drift() {
    // the runs: no drift (the trim does nothing: #426's stored runs), the
    // untrimmed drift runs (#426's, stored), the trimmed drift runs
    let mut jobs: Vec<Job> = (0..SEEDS)
        .map(|s| {
            (
                "0 ppm (trim: no change)".into(),
                0.0,
                read(READING_ERROR),
                s,
            )
        })
        .collect();
    for ppm in [-286.0, -143.0] {
        jobs.push((format!("{ppm} ppm untrimmed"), ppm, None, 0));
        for err in [READING_ERROR, -READING_ERROR] {
            for s in 0..SEEDS {
                jobs.push((
                    format!("{ppm} ppm trim, reading {err:+}"),
                    ppm,
                    read(err),
                    s,
                ));
            }
        }
    }
    jobs.push(("-286 ppm trim, reading exact".into(), -286.0, read(0.0), 0));
    check(PH, &jobs);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_trim_on_phi2() {
    // #453, item 3: the next rail (φ2, 1.08 mV at k = 2 [model]): 3 source
    // orders with no drift, −286 ppm untrimmed and trimmed with the reading
    // 25 % high and low (one source order each)
    let mut jobs: Vec<Job> = (0..SEEDS)
        .map(|s| {
            (
                "0 ppm (trim: no change)".into(),
                0.0,
                read(READING_ERROR),
                s,
            )
        })
        .collect();
    jobs.push(("-286 ppm untrimmed".into(), -286.0, None, 0));
    for err in [READING_ERROR, -READING_ERROR] {
        jobs.push((
            format!("-286 ppm trim, reading {err:+}"),
            -286.0,
            read(err),
            0,
        ));
    }
    check(2, &jobs);
}

/// The trim's runs `jobs` on rail `ph`: the rail model, the deck, the
/// bench, η and G.
fn check(ph: usize, jobs: &[Job]) {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let tau = plain.stage.tau;
    let vdd = plain.design.pick.vdd;
    let block = block_of(&blocks, Pattern::Random);
    let rails_t = ph::rails(&trapped.design, &blocks, Pattern::Random, tau).unwrap();
    let st = &rails_t[ph].split;
    let rt = tr::reduced(st);
    let source: Vec<[Cx; 3]> = block.rails[ph]
        .iter()
        .map(|c| EVENS.map(|k| c.i[k].scale(st.replicas as f64)))
        .collect();
    let mi = mean_current(&block.rails[ph]);
    let d = &trapped.design;
    let plant =
        |ppm: f64, t: Option<Trim>| t.map_or_else(|| d.shifted(ppm), |t| retuned(d, ppm, t));
    // the rail model first [model]: the residual against the trap's
    // detune, and the actuator's series resistance
    let m0 = model(d, st, tau, &mi);
    eprintln!(
        "### φ{ph}, the rail model at the source's gain [model]: no drift {} mV",
        mv(&gain(m0))
    );
    for ppm in [-286.0, -143.0] {
        let mut row = vec![format!(
            "untrimmed {}",
            mv(&gain(model(&d.shifted(ppm), st, tau, &mi)))
        )];
        for err in [-0.5, -0.375, -0.25, -0.125, 0.0, 0.125, 0.25, 0.375, 0.5] {
            let v = gain(model(&plant(ppm, read(err)), st, tau, &mi));
            row.push(format!(
                "err {err:+} (detune {:+.2} ppm): {} (k=2 ×{:.3} no drift)",
                detune(ppm, err),
                mv(&v),
                v[0].abs() / gain(m0)[0].abs()
            ));
        }
        eprintln!("    {ppm} ppm: {}", row.join("; "));
    }
    for rs in RS {
        let p = plant(0.0, Some(Trim { err: 0.0, rs }));
        let v = model(&p, st, tau, &mi);
        eprintln!(
            "    actuator {rs} Ω per trap, no drift [model]: {} mV (k=2 ×{:.3}), φ{ph}'s trap-branch loss {:.3} fJ per cycle (no actuator {:.3})",
            mv(&gain(v)),
            v[0].abs() / m0[0].abs(),
            trap_loss(&p, v) * 1e15,
            trap_loss(d, m0) * 1e15
        );
    }
    let trimmed = Trapped {
        tools: trapped.bench.tools(),
        temp: trapped.bench.setup.temp,
        design: d,
        timing: &trapped.timing,
        ph,
        split: &rt,
        source: &source,
        trim: None,
    };
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Got>>> = Mutex::new(jobs.iter().map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (jobs, next, done, source, trimmed) = (&jobs, &next, &done, &source, &trimmed);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some((name, ppm, trim, seed)) = jobs.get(i) else {
                        break;
                    };
                    let r = Trapped {
                        trim: *trim,
                        ..*trimmed
                    };
                    let seq = tr::order(source.len(), CYCLES, 0x426 + seed);
                    let got = tr::run(&r, *ppm, &seq, STORE.as_ref());
                    eprintln!(
                        "    done: {name} seed {seed}: {:?}",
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
    // per run: (label, drift, trim, mean, the worst k = 2 cycle)
    let mut steady: Vec<Steady> = Vec::new();
    for ((name, ppm, trim, seed), c) in jobs.iter().zip(&done) {
        let tail = &c[c.len() - STEADY..];
        let fin = mean(tail);
        let w = (0..STEADY)
            .max_by(|&a, &b| tail[a].v[2].abs().total_cmp(&tail[b].v[2].abs()))
            .unwrap();
        let wc = EVENS.map(|k| tail[w].v[k]);
        let lo = tail.iter().map(|y| y.v[2].abs()).fold(f64::MAX, f64::min);
        let p = plant(*ppm, *trim);
        let gm = gain(model(&p, st, tau, &mi));
        let loss = tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / STEADY as f64;
        let lm = trap_loss(&p, model(&p, st, tau, &mi));
        let win = |a: usize| {
            c[a..a + 16]
                .iter()
                .fold(Cx::default(), |s, y| s + y.v[2])
                .scale(1.0 / 16.0)
                .abs()
                * 1e3
        };
        // the fill's tail in the window: the k = 2 16-cycle mean's distance
        // from the window's mean, and the worst k = 2 cycle of its second
        // half (#453 review)
        let off = |a: usize| {
            (c[a..a + 16]
                .iter()
                .fold(Cx::default(), |s, y| s + y.v[2])
                .scale(1.0 / 16.0)
                - fin[0])
                .abs()
                * 1e3
        };
        let late = tail[STEADY / 2..]
            .iter()
            .map(|y| y.v[2].abs())
            .fold(0.0, f64::max);
        eprintln!(
            "    {name} seed {seed}: k=2 mean phasor at {:.1}°; k=2 16-cycle mean from the window's mean at 2560 / 2944: {:.3} / {:.3} mV; worst k=2 cycle of cycles 2816–3071 {:.3} mV",
            fin[0].arg().to_degrees(),
            off(2560),
            off(2944),
            late * 1e3
        );
        eprintln!(
            "{name} seed {seed}: steady mean {} mV, rail model at the source's gain {} mV (deck over it {:+.2?} %); k=2 per cycle {:.3}–{:.3} mV, worst k=2 cycle {} mV (cycle {}); k=2 16-cycle means at 557 / 1114 / 2560 / 3056: {:.3} / {:.3} / {:.3} / {:.3} mV; trap loss {:.3} fJ per cycle (rail model {:.3}, {:+.2} %)",
            mv(&fin),
            mv(&gm),
            pct(&fin, &gm),
            lo * 1e3,
            tail[w].v[2].abs() * 1e3,
            mv(&wc),
            CYCLES - STEADY + w,
            win(557),
            win(1114),
            win(2560),
            win(CYCLES - 16),
            loss * 1e15,
            lm * 1e15,
            100.0 * (loss / lm - 1.0)
        );
        if c.len() != CYCLES || pct(&fin, &gm).iter().any(|x| x.abs() > RESIDUAL) {
            fails.push(format!(
                "{name} seed {seed}: the residual is not the model's within {RESIDUAL} %"
            ));
        }
        if (loss / lm - 1.0).abs() > LOSS {
            fails.push(format!(
                "{name} seed {seed}: the trap loss is not the model's"
            ));
        }
        steady.push((name.clone(), *ppm, *trim, fin, wc));
    }
    // the trim against no drift and against no trim, k = 2 mean
    let k2 = |tag: &str| {
        steady
            .iter()
            .filter(|x| x.0 == tag)
            .map(|x| x.3[0].abs())
            .fold(0.0, f64::max)
    };
    let zero = k2("0 ppm (trim: no change)");
    for ppm in [-286.0, -143.0]
        .into_iter()
        .filter(|p| jobs.iter().any(|j| j.1 == *p))
    {
        let worst = [READING_ERROR, -READING_ERROR]
            .map(|e| k2(&format!("{ppm} ppm trim, reading {e:+}")))
            .into_iter()
            .fold(0.0, f64::max);
        let un = k2(&format!("{ppm} ppm untrimmed"));
        eprintln!(
            "    {ppm} ppm, k=2 mean: trimmed at worst {:.3} mV (×{:.2} no drift), untrimmed {:.3} mV (×{:.2})",
            worst * 1e3,
            worst / zero,
            un * 1e3,
            un / zero
        );
        if ppm == -286.0 && !(worst < TRIMMED * zero && worst < 0.5 * un) {
            fails.push(format!("{ppm} ppm: the trim does not hold the residual"));
        }
    }
    // #269's bench: per case the worst mean and worst k = 2 cycle over the
    // source orders, against the 3rd's 2°
    // (label, drift, trim, the vector, measured)
    let mut errs: Vec<Bench> = Vec::new();
    let mut tags: Vec<&Steady> = Vec::new();
    for x in &steady {
        if !tags.iter().any(|t| t.0 == x.0) {
            tags.push(x);
        }
    }
    for t in &tags {
        let of = |f: &dyn Fn(&Steady) -> [Cx; 3]| {
            steady
                .iter()
                .filter(|x| x.0 == t.0)
                .map(f)
                .max_by(|a, b| a[0].abs().total_cmp(&b[0].abs()))
                .unwrap()
        };
        errs.push((format!("{}, mean", t.0), t.1, t.2, of(&|x| x.3), true));
        errs.push((
            format!("{}, worst k=2 cycle", t.0),
            t.1,
            t.2,
            of(&|x| x.4),
            true,
        ));
    }
    // the reading's error bar [model vectors on the measured bench]: the
    // rail model's mean at −286 ppm with the reading 37.5 % and 50 % off
    for err in [-0.5, -0.375, 0.375, 0.5] {
        let v = gain(model(&plant(-286.0, read(err)), st, tau, &mi));
        errs.push((
            format!("-286 ppm trim, reading {err:+} [model mean]"),
            -286.0,
            read(err),
            v,
            false,
        ));
    }
    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        bj.extend(
            errs.iter()
                .map(|x| (ramp, Some(Error::Even(be::even_of(x.3, vdd))))),
        );
    }
    let pts: Vec<bm::Point> = bj
        .chunks(WORKERS)
        .flat_map(|c| bm::measure_jobs(&tools, MARGIN.as_ref(), c).unwrap())
        .collect();
    let rise = |ramp: f64, e: Error| bm::rise(&pts, ramp, e).unwrap();
    let mut rise10 = Vec::new();
    for (name, _, _, v, _) in &errs {
        let r: Vec<String> = RAMPS
            .iter()
            .map(|&ramp| {
                let x = rise(ramp, Error::Even(be::even_of(*v, vdd)));
                let y = rise(ramp, Error::Phase(3, 2.0));
                format!(
                    "ramp {ramp:e}: {:+.3} points ({:+.2}× the 2° cost)",
                    100.0 * x,
                    x / y
                )
            })
            .collect();
        rise10.push(rise(RAMPS[0], Error::Even(be::even_of(*v, vdd))));
        eprintln!("    bench, {name} ({} mV): {}", mv(v), r.join("; "));
    }
    // G (#142's), like for like with #426: the trapped coupled deck's η
    // (stored runs), the bench rise at 10 MHz clamped at 0, times D; under
    // drift the traps' extra loss on every rail by the rail model [model],
    // taken off η (over eight C_T V², as the bank's loss)
    let runs_p = ph::measure(&plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(&trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let (del, kept) = energy(&blocks);
    let all = |ppm: f64, t: Option<Trim>| -> f64 {
        let p = plant(ppm, t);
        rails_t
            .iter()
            .map(|r| {
                trap_loss(
                    &p,
                    model(&p, &r.split, tau, &mean_current(&block.rails[r.ph])),
                )
            })
            .sum()
    };
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
    for (name, ppm, t, _, _) in errs.iter().filter(|x| x.4) {
        let (ppm, t) = (*ppm, *t);
        eprintln!(
            "    the traps' extra loss over the 8 rails [model], {name}: {:.3} fJ per cycle, η lower by {:.2e}",
            (all(ppm, t) - all(0.0, None)) * 1e15,
            (all(ppm, t) - all(0.0, None)) / ct_v2
        );
    }
    for rs in RS {
        let x = all(0.0, Some(Trim { err: 0.0, rs })) - all(0.0, None);
        eprintln!(
            "    actuator {rs} Ω per trap: the traps' extra loss over the 8 rails [model] {:.3} fJ per cycle, η lower by {:.2e}",
            x * 1e15,
            x / ct_v2
        );
    }
    for dr in [Drivers::Each, Drivers::Shared] {
        let ep = ph::of_rails(&plain.design, &runs_p[0].cycles, dr).eta;
        let et = ph::of_rails(d, &runs_t[0].cycles, dr).eta;
        let base = cost::loss_per_op(kept, del, ep);
        let r: Vec<String> = errs
            .iter()
            .zip(&rise10)
            .filter(|x| x.0.4)
            .map(|((name, ppm, t, _, _), r)| {
                let x = all(*ppm, *t) - all(0.0, None);
                let l = cost::loss_per_op(kept + r.max(0.0) * del, del, et.map(|e| e - x / ct_v2));
                format!(
                    "{name}: {:.3}–{:.3} fJ, G ×{:.2}–{:.2}",
                    l[1] * 1e15,
                    l[0] * 1e15,
                    (base[0] / l[0]).min(base[1] / l[1]),
                    (base[0] / l[0]).max(base[1] / l[1])
                )
            })
            .collect();
        eprintln!(
            "    {dr:?} (#18's controller; η plain {:.5}–{:.5}, traps {:.5}–{:.5}; #370's account {:.3}–{:.3} fJ): {}",
            ep[0],
            ep[1],
            et[0],
            et[1],
            base[1] * 1e15,
            base[0] * 1e15,
            r.join("; ")
        );
    }
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
