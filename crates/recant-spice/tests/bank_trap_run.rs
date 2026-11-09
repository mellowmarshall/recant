//! The traps' steady state, the first real test of the trap (issue #426,
//! items 3 to 5; src/bank_trap_run.rs): the worst rail of #398's coupled
//! deck (φ5, random pattern, 10 MHz #290 pick, TT 25 °C) as a reduced
//! deck: its bank with the traps of C_m 100 fF (the odd resonators trimmed
//! again for them), its R–C rest with the block copies' equivalent load,
//! and the block's measured even current (the block run on the calibrated
//! ASAP7 cards) as a source, its cycles in a fresh random order per pass.
//! The traps start EMPTY. 3072 cycles (5.5 envelopes at 2ω) per run: 3
//! source orders with no drift, one at −143 and one at −286 ppm (the
//! traps drifted with the bank, the odd drive relocked). One run without
//! traps checks the reduced deck against the rail model and the coupled
//! deck. The steady state is the last 512 cycles; the test asserts the
//! fill (1/e within the 2ω envelope ± 5 %), the residual (the rail model
//! at the source's gain within 2 %, under drift 4 %) and the traps' loss
//! (1 %). The steady state's mean and its worst k = 2 cycle go on #269's
//! bench, with G as #398's, like for like. Run with
//! `cargo test --release -p recant-spice --test bank_trap_run -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_cosim::Pattern;
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_cost as cost;
use recant_spice::bank_trap_run::{self as tr, TrapCycle, Trapped};
use recant_spice::clocks::TICKS;
use std::sync::Mutex;

/// The run store of the coupled decks and the block (tests/bank_traps.rs).
const COSIM: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The bench's store.
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

/// The reduced runs' store.
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-trap");

/// The traps' motional capacitance, F (#383's pick).
const CM: f64 = 100e-15;

/// The rail (#398's worst).
const PH: usize = 5;

/// Cycles per trapped run (5.5 envelopes at 2ω).
const CYCLES: usize = 3072;

/// The steady state: the last cycles of a run (cycles 2560–3071).
const STEADY: usize = 512;

/// The 1/e fill of the 2nd harmonic, cycles: the 2ω trap's envelope (557
/// cycles [model]) ± 5 %.
const FILL: (usize, usize) = (529, 585);

/// The residual against the rail model at the source's gain, % per
/// harmonic: with no drift, and under drift.
const RESIDUAL: (f64, f64) = (2.0, 4.0);

/// The trap loss against the rail model, fraction.
const LOSS: f64 = 0.01;

/// Source orders with no drift.
const SEEDS: u64 = 3;

/// ngspice runs at once (each under 1 GB).
const WORKERS: usize = 2;

/// A run's cycles, or its error.
type Got = Result<Vec<TrapCycle>, String>;

/// A run's steady state: drift, mean even phasors, the worst cycle's,
/// source order.
type Steady = (f64, [Cx; 3], [Cx; 3], usize);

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

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_traps_fill_from_empty_on_the_reduced_deck() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, COSIM.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let blocks = plain.blocks(COSIM.as_ref()).unwrap();
    let tau = plain.stage.tau;
    let vdd = plain.design.pick.vdd;
    let block = block_of(&blocks, Pattern::Random);
    // the rails as #398's decks have them
    let rails_p = ph::rails(&plain.design, &blocks, Pattern::Random, tau).unwrap();
    let rails_t = ph::rails(&trapped.design, &blocks, Pattern::Random, tau).unwrap();
    let (sp, st) = (&rails_p[PH].split, &rails_t[PH].split);
    let (rp, rt) = (tr::reduced(sp), tr::reduced(st));
    let source: Vec<[Cx; 3]> = block.rails[PH]
        .iter()
        .map(|c| EVENS.map(|k| c.i[k].scale(st.replicas as f64)))
        .collect();
    let mean_i = recant_spice::bank_cosim::mean_current(&block.rails[PH]);
    eprintln!(
        "### φ{PH}: {} block cycles, {} copies; the source's mean |R I_k|, k=2/4/6: {} µA",
        source.len(),
        st.replicas,
        EVENS
            .map(|k| format!("{:.2}", mean_i[k].abs() * st.replicas as f64 * 1e6))
            .join(" / ")
    );
    let mk = |cx: &'static Ctx, split| Trapped {
        tools: cx.bench.tools(),
        temp: cx.bench.setup.temp,
        design: &cx.design,
        timing: &cx.timing,
        ph: PH,
        split,
        source: &source,
        trim: None,
    };
    let (plain, trapped) = (Box::leak(Box::new(plain)), Box::leak(Box::new(trapped)));
    let (tp, tt) = (mk(plain, &rp), mk(trapped, &rt));
    // the runs: (label, deck, ppm, seed, cycles)
    let mut jobs: Vec<(String, &Trapped, f64, u64, usize)> =
        vec![("no traps".into(), &tp, 0.0, 0, 512)];
    for s in 0..SEEDS {
        jobs.push(("traps 0 ppm".into(), &tt, 0.0, s, CYCLES));
    }
    for ppm in [-286.0, -143.0] {
        jobs.push((format!("traps {ppm} ppm"), &tt, ppm, 0, CYCLES));
    }
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<Got>>> = Mutex::new(jobs.iter().map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            let (jobs, next, done, source) = (&jobs, &next, &done, &source);
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = {
                        let mut n = next.lock().expect("the queue");
                        *n += 1;
                        *n - 1
                    };
                    let Some((name, r, ppm, seed, n)) = jobs.get(i) else {
                        break;
                    };
                    let seq = tr::order(source.len(), *n, 0x426 + seed);
                    let got = tr::run(r, *ppm, &seq, STORE.as_ref());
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
    // the rail model's steady state for the block's mean current
    let model = |cx: &Ctx, split: &recant_spice::bank_cosim::Split, ppm: f64| {
        let d = cx.design.shifted(ppm);
        EVENS.map(|k| {
            be::voltage(
                be::rail_y(&d, split, tau, &[], k),
                split.replicas,
                mean_i[k],
            )
        })
    };
    // the source's PWL passes harmonic k at sinc²(πk/PWL) (0.14 / 0.57 /
    // 1.28 % low at k = 2/4/6): the model is compared at that gain
    let gain = |v: [Cx; 3]| {
        let mut i = 0;
        v.map(|x| {
            i += 1;
            x.scale(tr::pwl_gain(EVENS[i - 1]))
        })
    };
    let pct = |a: &[Cx; 3], b: &[Cx; 3]| -> [f64; 3] {
        [0, 1, 2].map(|q| 100.0 * (a[q].abs() / b[q].abs() - 1.0))
    };
    let np = &done[0];
    let m0 = mean(&np[np.len() - 256..]);
    let g0 = gain(model(plain, sp, 0.0));
    eprintln!(
        "    no traps, the last 256 of 512 cycles: mean {} mV (coupled deck #398: 8.63 / 5.05 / 2.20 mV; rail model {} mV, at the source's gain {} mV; deck over it {:+.2?} %)",
        mv(&m0),
        mv(&model(plain, sp, 0.0)),
        mv(&g0),
        pct(&m0, &g0)
    );
    if pct(&m0, &g0).iter().any(|x| x.abs() > 0.5) {
        fails.push("the plain reduced deck is not the rail model at the source's gain".into());
    }
    let mut steady: Vec<Steady> = Vec::new();
    for ((name, _, ppm, seed, n), c) in jobs.iter().zip(&done).skip(1) {
        // the steady state: the last STEADY cycles (the fill's 16-cycle
        // mean is 0.20 mV from steady at cycle 2048, 0.03 mV at 3056)
        let tail = &c[c.len() - STEADY..];
        let fin = mean(tail);
        let seq = tr::order(source.len(), *n, 0x426 + seed);
        let first = c.len() - STEADY;
        let w = (0..STEADY)
            .max_by(|&a, &b| tail[a].v[2].abs().total_cmp(&tail[b].v[2].abs()))
            .unwrap();
        let wc = EVENS.map(|k| tail[w].v[k]);
        let top = |k: usize| tail.iter().map(|y| y.v[k].abs()).fold(0.0, f64::max);
        let lo = tail.iter().map(|y| y.v[2].abs()).fold(f64::MAX, f64::min);
        // per block cycle (source index): the spread of its own cycles
        let within = (0..source.len())
            .map(|i| {
                let v: Vec<f64> = (0..STEADY)
                    .filter(|&q| seq[first + q] == i)
                    .map(|q| tail[q].v[2].abs())
                    .collect();
                v.iter().fold(0.0f64, |m, x| m.max(*x)) - v.iter().fold(f64::MAX, |m, x| m.min(*x))
            })
            .fold(0.0, f64::max);
        let win = |a: usize| {
            c[a..a + 16]
                .iter()
                .fold(Cx::default(), |s, y| s + y.v[2])
                .scale(1.0 / 16.0)
        };
        let d0 = (win(0) - fin[0]).abs();
        let tfill = (0..c.len() - 16)
            .step_by(16)
            .find(|&a| (win(a) - fin[0]).abs() <= d0 / std::f64::consts::E);
        let at: Vec<String> = [0, 64, 557, 1114, 2048, 2560, CYCLES - 16]
            .iter()
            .map(|&a| {
                format!(
                    "{a}: {:.3} ({:.3} from steady)",
                    win(a).abs() * 1e3,
                    (win(a) - fin[0]).abs() * 1e3
                )
            })
            .collect();
        let loss: f64 =
            tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / STEADY as f64;
        // the rail model's trap loss: the drifted design's own traps
        let dd = trapped.design.shifted(*ppm);
        let ts: Vec<_> = dd.res.iter().filter(|r| r.k % 2 == 0).copied().collect();
        let (_, lm) = be::trap_cost(&dd, &ts, model(trapped, st, *ppm));
        let gm = gain(model(trapped, st, *ppm));
        eprintln!(
            "{name} seed {seed}: steady (cycles {first}–{}) mean {} mV, rail model at the source's gain {} mV (deck over it {:+.2?} %); k=2 per cycle {:.3}–{:.3} mV, worst k=2 cycle {} mV (cycle {}, block cycle {}), largest k=4 {:.3} mV, k=6 {:.3} mV; within one block cycle k=2 spreads by {:.3} mV at most; k=2 window means (mV) {}; 1/e fill at cycle {tfill:?}; trap loss {:.3} fJ per cycle (rail model {:.3} fJ, {:+.2} %)",
            c.len() - 1,
            mv(&fin),
            mv(&gm),
            pct(&fin, &gm),
            lo * 1e3,
            tail[w].v[2].abs() * 1e3,
            mv(&wc),
            first + w,
            seq[first + w],
            top(4) * 1e3,
            top(6) * 1e3,
            within * 1e3,
            at.join(", "),
            loss * 1e15,
            lm * 1e15,
            100.0 * (loss / lm - 1.0),
        );
        if !fin.iter().all(|x| x.abs().is_finite()) || c.len() != CYCLES {
            fails.push(format!("{name} seed {seed}: {} cycles", c.len()));
        }
        // the trap against the model: its fill, its residual, its loss
        if !tfill.is_some_and(|t| (FILL.0..=FILL.1).contains(&t)) {
            fails.push(format!(
                "{name} seed {seed}: 1/e fill at {tfill:?}, not within {FILL:?}"
            ));
        }
        let band = if *ppm == 0.0 { RESIDUAL.0 } else { RESIDUAL.1 };
        if pct(&fin, &gm).iter().any(|x| x.abs() > band) {
            fails.push(format!(
                "{name} seed {seed}: the residual is not the model's within {band} %"
            ));
        }
        if (loss / lm - 1.0).abs() > LOSS {
            fails.push(format!(
                "{name} seed {seed}: the trap loss is not the model's"
            ));
        }
        steady.push((*ppm, fin, wc, *seed as usize));
    }
    // #269's bench: per drift, the worst mean and the worst k=2 cycle over
    // the source orders, against the 3rd's 2°
    let worst = |ppm: f64, f: &dyn Fn(&Steady) -> [Cx; 3]| {
        steady
            .iter()
            .filter(|x| x.0 == ppm)
            .map(f)
            .max_by(|a, b| a[0].abs().total_cmp(&b[0].abs()))
            .unwrap()
    };
    let mut errs: Vec<(String, [Cx; 3])> = Vec::new();
    for ppm in [0.0, -143.0, -286.0] {
        errs.push((format!("{ppm} ppm mean"), worst(ppm, &|x| x.1)));
        errs.push((format!("{ppm} ppm worst cycle"), worst(ppm, &|x| x.2)));
    }
    errs.push(("no traps".into(), m0));
    let mut bj: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        bj.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        bj.extend(
            errs.iter()
                .map(|(_, v)| (ramp, Some(Error::Even(be::even_of(*v, vdd))))),
        );
    }
    // two jobs at a time: at most 2 ngspice runs at once (a stored point
    // returns at once)
    let pts: Vec<bm::Point> = bj
        .chunks(WORKERS)
        .flat_map(|c| bm::measure_jobs(&tools, MARGIN.as_ref(), c).unwrap())
        .collect();
    let rise = |ramp: f64, e: Error| bm::rise(&pts, ramp, e).unwrap();
    let mut rise10 = Vec::new();
    for (name, v) in &errs {
        let r: Vec<String> = RAMPS
            .iter()
            .map(|&ramp| {
                let (x, y) = (
                    rise(ramp, Error::Even(be::even_of(*v, vdd))),
                    rise(ramp, Error::Phase(3, 2.0)),
                );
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
    // G (#142's), like for like with #398: the coupled decks' η (stored
    // runs), the bench rise at 10 MHz clamped at 0, times D; the plain
    // deck's η for the row without traps; under drift the traps' extra
    // loss on every rail, by the rail model [model] (on φ5 within 0.6 %
    // of the deck), taken off η (over eight C_T V², as the bank's loss)
    let runs_p = ph::measure(plain, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let runs_t = ph::measure(trapped, COSIM.as_ref(), &blocks, &[Pattern::Random], 6).unwrap();
    let (del, kept) = energy(&blocks);
    let extra = |ppm: f64| -> f64 {
        let at = |ppm: f64| -> f64 {
            let dd = trapped.design.shifted(ppm);
            let ts: Vec<_> = dd.res.iter().filter(|r| r.k % 2 == 0).copied().collect();
            rails_t
                .iter()
                .map(|r| {
                    let mi = recant_spice::bank_cosim::mean_current(&block.rails[r.ph]);
                    let v = EVENS.map(|k| {
                        be::voltage(
                            be::rail_y(&dd, &r.split, tau, &[], k),
                            r.split.replicas,
                            mi[k],
                        )
                    });
                    be::trap_cost(&dd, &ts, v).1
                })
                .sum()
        };
        at(ppm) - at(0.0)
    };
    let ct_v2 = TICKS as f64 * (trapped.design.c0() + C_REF) * vdd * vdd;
    for ppm in [-143.0, -286.0] {
        eprintln!(
            "    the traps' extra loss at {ppm} ppm over the 8 rails [model]: {:.2} fJ per cycle, η lower by {:.2e}",
            extra(ppm) * 1e15,
            extra(ppm) / ct_v2
        );
    }
    for dr in [Drivers::Each, Drivers::Shared] {
        let ep = ph::of_rails(&plain.design, &runs_p[0].cycles, dr).eta;
        let et = ph::of_rails(&trapped.design, &runs_t[0].cycles, dr).eta;
        let base = cost::loss_per_op(kept, del, ep);
        let g = |r: f64, x: f64, eta: [f64; 2]| {
            let l = cost::loss_per_op(kept + r.max(0.0) * del, del, eta.map(|e| e - x / ct_v2));
            format!(
                "{:.3}–{:.3} fJ, G ×{:.2}–{:.2}",
                l[1] * 1e15,
                l[0] * 1e15,
                (base[0] / l[0]).min(base[1] / l[1]),
                (base[0] / l[0]).max(base[1] / l[1])
            )
        };
        let r: Vec<String> = errs
            .iter()
            .zip(&rise10)
            .map(|((name, _), r)| {
                let ppm = [-143.0, -286.0]
                    .into_iter()
                    .find(|p| name.starts_with(&format!("{p} ")));
                let row = match (name.as_str(), ppm) {
                    ("no traps", _) => g(*r, 0.0, ep),
                    (_, Some(p)) => format!(
                        "{} (the no-drift trap loss: {})",
                        g(*r, extra(p), et),
                        g(*r, 0.0, et)
                    ),
                    _ => g(*r, 0.0, et),
                };
                format!("{name}: {row}")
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
    // item 1: the slow loop at M = 32 against M = 128 in place of #18's
    // controller, the plain deck (no even content), like for like
    for dr in [Drivers::Each, Drivers::Shared] {
        let open = ph::of_rails(&plain.design, &runs_p[0].cycles, dr);
        let at = |m: usize| {
            let (lo, hi) = cost::COST.per_cycle(&Slow { m, ..SLOW });
            let x = [lo, hi].map(|p| cost::eta(&plain.design, &open, p));
            let et = [x[1][0], x[0][1]];
            (lo, hi, et, cost::loss_per_op(kept, del, et))
        };
        let (a, b) = (at(32), at(128));
        eprintln!(
            "    {dr:?}, slow loop: M = 32 {:.1}–{:.1} fJ per phase per cycle, η {:.5}–{:.5}, loss per op {:.4}–{:.4} fJ; M = 128 {:.1}–{:.1} fJ, η {:.5}–{:.5}, {:.4}–{:.4} fJ; G of M = 128 against M = 32 ×{:.4}–{:.4}",
            a.0 * 1e15,
            a.1 * 1e15,
            a.2[0],
            a.2[1],
            a.3[1] * 1e15,
            a.3[0] * 1e15,
            b.0 * 1e15,
            b.1 * 1e15,
            b.2[0],
            b.2[1],
            b.3[1] * 1e15,
            b.3[0] * 1e15,
            (a.3[0] / b.3[0]).min(a.3[1] / b.3[1]),
            (a.3[0] / b.3[0]).max(a.3[1] / b.3[1])
        );
    }
    let (made, bad) = recant_spice::ngspice::audit();
    eprintln!("    ngspice runs in this process: {made}");
    fails.extend(bad);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
