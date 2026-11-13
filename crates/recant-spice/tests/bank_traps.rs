//! Traps on the coupled 8-phase deck (issue #398, item 3;
//! src/bank_even.rs): #383's recommended knob, one undriven BVD resonator
//! of C_m 100 fF at 2ω, 4ω and 6ω on each rail, with each bank's odd
//! resonators trimmed again for the traps ([`be::with_traps`]), in one
//! ngspice deck with all eight phases banked and the real block (random
//! pattern) at the 10 MHz #290 pick, TT 25 °C. Against the same deck
//! without traps: the even content on every rail, the odd harmonics
//! against their derived margins, the chain's checks, η, the trapped
//! residual's ΔE/D on #269's bench and G. Both decks run 6 pattern waves
//! (7 cycles; #370's 20-wave runs need about 1.6 GB, over this host's 1 GB
//! per run). A trap's envelope (Q 3500: about 560, 280 and 190 cycles at
//! 2ω, 4ω and 6ω [model]) is far longer than the run, so the trapped deck
//! starts every rail at the rail model's even steady state
//! ([`recant_spice::bank_cosim_deck::Rail::even`]). A trap's current then
//! moves only about 1% in the run, so the trapped even content is mostly
//! that start read back [model]; the deck checks the block's even current
//! and the rest of the node, not the trap. (A first run from the odd wave
//! alone read 8.50 mV on φ5 against 8.63 mV without traps; it is not
//! stored.) Run with
//! `cargo test --release -p recant-spice --test bank_traps -- --ignored --nocapture`.

use recant_spice::asap7;
use recant_spice::bank::{C_REF, Cx};
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS};
use recant_spice::bank_lock::SUSTAINER;
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_margins as ms;
use recant_spice::bank_phases::{self as ph, Drivers, Eight};
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_cost as cost;
use recant_spice::clocks::TICKS;
use recant_spice::ngspice_budget as budget;

/// The run store (shared with tests/bank_cosim.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The bench's store (shared with tests/bank_margin.rs).
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

/// The traps' motional capacitance, F (#383's pick).
const CM: f64 = 100e-15;

/// Pattern waves per deck.
const WAVES: usize = 6;

/// Per rail: the mean even phasors `v[2], v[4], v[6]` over the cycles, V.
fn evens(e: &Eight) -> Vec<[Cx; 3]> {
    e.cycles
        .iter()
        .map(|c| {
            let n = c.len() as f64;
            EVENS.map(|k| {
                c.iter()
                    .fold(Cx::default(), |a, y| a + y.v[k])
                    .scale(1.0 / n)
            })
        })
        .collect()
}

/// The random pattern's energy per cycle over the rails: delivered and
/// kept by the block, J (as tests/bank_even.rs).
fn energy(blocks: &[Block]) -> (f64, f64) {
    let b = block_of(blocks, Pattern::Random);
    b.rails.iter().fold((0.0, 0.0), |a, r| {
        let n = r.len() as f64;
        let del = r.iter().map(|x| x.delivered).sum::<f64>() / n;
        let rec = r.iter().map(|x| x.recovered).sum::<f64>() / n;
        (a.0 + del, a.1 + del - rec)
    })
}

/// Per odd harmonic over every rail and cycle: the worst |amplitude| and
/// |phase| error over its derived margin.
fn odd(d: &recant_spice::bank::Design, e: &Eight) -> Vec<(usize, f64, f64)> {
    d.bank
        .harmonics()
        .enumerate()
        .map(|(q, k)| {
            let (a, p) = ms::margin_in(&ms::of_design(d).set, k);
            let w = e
                .cycles
                .iter()
                .flatten()
                .map(|y| bc::errors(d, &y.v)[q])
                .fold((0.0f64, 0.0f64), |m, x| {
                    (m.0.max(x.1.abs() / a), m.1.max(x.2.abs() / p))
                });
            (k, w.0, w.1)
        })
        .collect()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn traps_on_the_coupled_eight_phase_deck() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, STORE.as_ref(), 0).unwrap();
    let mut trapped = Ctx::new(&tools, STORE.as_ref(), 0).unwrap();
    trapped.design = be::with_traps(&plain.design, CM);
    let blocks = plain.blocks(STORE.as_ref()).unwrap();
    let ledger = budget::Ledger::default();
    let runs: Vec<Eight> = std::thread::scope(|s| {
        let hs: Vec<_> = [&plain, &trapped]
            .into_iter()
            .map(|cx| {
                let (ledger, blocks) = (&ledger, &blocks);
                s.spawn(recant_meter::carry(move || {
                    budget::recording(ledger, || {
                        ph::measure(cx, STORE.as_ref(), blocks, &[Pattern::Random], WAVES)
                    })
                }))
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a run").unwrap().remove(0))
            .collect()
    });
    let d = &plain.design;
    let vdd = d.pick.vdd;
    let mut fails = Vec::new();
    let ev: Vec<Vec<[Cx; 3]>> = runs.iter().map(evens).collect();
    eprintln!(
        "### even content per rail, k=2/4/6, mV (mean phasor over the cycles): plain | traps C_m {:.0} fF",
        CM * 1e15
    );
    for (p, (a, b)) in ev[0].iter().zip(&ev[1]).enumerate() {
        let f = |v: &[Cx; 3]| {
            v.iter()
                .map(|x| format!("{:.2}", x.abs() * 1e3))
                .collect::<Vec<_>>()
                .join(" / ")
        };
        eprintln!("    φ{p}: {} | {}", f(a), f(b));
    }
    // the trapped deck starts at the rail model's even steady state: the
    // start [model] against the measured mean, and the 2nd harmonic's
    // first and last cycle (a drift away from the start is the model's
    // error, filled at the traps' envelope rate)
    let sh = |v: Cx| format!("{:.2} mV ∠{:.0}°", v.abs() * 1e3, v.arg().to_degrees());
    for (r, c) in runs[1].rails.iter().zip(&runs[1].cycles) {
        let st = r.even.expect("a trapped rail starts at its even state");
        let (first, last) = (c[0].v[2], c[c.len() - 1].v[2]);
        eprintln!(
            "    traps φ{}: start [model] k=2 {}, k=4 {}, k=6 {}; measured k=2 first cycle {}, last {} (|Δ| {:.3} mV over {} cycles)",
            r.ph,
            sh(st[0]),
            sh(st[1]),
            sh(st[2]),
            sh(first),
            sh(last),
            (last - first).abs() * 1e3,
            c.len() - 1
        );
    }
    let worst = |v: &[[Cx; 3]]| {
        (0..TICKS)
            .max_by(|&a, &b| v[a][0].abs().total_cmp(&v[b][0].abs()))
            .expect("rails")
    };
    let (wp, wt) = (worst(&ev[0]), worst(&ev[1]));
    eprintln!(
        "    worst rail (k=2): plain φ{wp} {:.2} mV, traps φ{wt} {:.2} mV; ratio of the worst k=2: {:.3}",
        ev[0][wp][0].abs() * 1e3,
        ev[1][wt][0].abs() * 1e3,
        ev[1][wt][0].abs() / ev[0][wp][0].abs()
    );
    for (name, cx, e) in [("plain", &plain, &runs[0]), ("traps", &trapped, &runs[1])] {
        let w: Vec<String> = odd(&cx.design, e)
            .iter()
            .map(|(k, a, p)| format!("k={k} {a:.2} / {p:.2}"))
            .collect();
        eprintln!(
            "    {name}: functional {}, cycles {}; worst odd error over its derived margin (amplitude / phase), every rail and cycle: {}",
            e.outcome.functional(),
            e.cycles[0].len(),
            w.join(", ")
        );
        if !e.outcome.functional() {
            fails.push(format!("{name}: not functional {:?}", e.outcome));
        }
    }
    // the trapped residual on #269's bench (both picks' ramps)
    let res = be::even_of(ev[1][wt], vdd);
    let unt = be::even_of(ev[0][wp], vdd);
    let mut jobs: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        jobs.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
            (ramp, Some(Error::Even(res))),
            (ramp, Some(Error::Even(unt))),
        ]);
    }
    let pts = bm::measure_jobs(&tools, MARGIN.as_ref(), &jobs).unwrap();
    let rise = |ramp: f64, e: Error| bm::rise(&pts, ramp, e).unwrap();
    let rs: Vec<[f64; 3]> = RAMPS
        .iter()
        .map(|&r| {
            [
                rise(r, Error::Even(unt)),
                rise(r, Error::Even(res)),
                rise(r, Error::Phase(3, 2.0)),
            ]
        })
        .collect();
    for (r, x) in RAMPS.iter().zip(&rs) {
        eprintln!(
            "    bench (ramp {r}): ΔE/D rise, points: plain worst rail {:+.3} ({:.2}× the 2° cost), traps worst rail {:+.3} ({:.2}×)",
            100.0 * x[0],
            x[0] / x[2],
            100.0 * x[1],
            x[1] / x[2]
        );
    }
    // η, measured on each deck (the traps' motional loss is in it); the
    // controller is charged per resonator, so the trapped η counts 8 per
    // rail where 5 are driven
    let (del, kept) = energy(&blocks);
    let ct_v2 = TICKS as f64 * (d.c0() + C_REF) * vdd * vdd;
    let ctl_extra = TICKS as f64
        * (SUSTAINER.controller_per_cycle(trapped.design.res.len())
            - SUSTAINER.controller_per_cycle(d.res.len()))
        / ct_v2;
    eprintln!(
        "    the trapped η's charge for 3 undriven resonators' controllers per rail: {ctl_extra:.2e} of 8 C_T V²"
    );
    let eta = |e: &Eight, dr: Drivers, c: &Ctx| ph::of_rails(&c.design, &e.cycles, dr).eta;
    let drs = [Drivers::Each, Drivers::Shared];
    let ep = drs.map(|dr| eta(&runs[0], dr, &plain));
    let et = drs.map(|dr| eta(&runs[1], dr, &trapped));
    // G against #370's account without the even content (#383's rule):
    // the plain deck's η, no rise; the trapped deck's η and its rise
    // (10 MHz, clamped at 0)
    let base = ep.map(|e| cost::loss_per_op(kept, del, e));
    let none = ep.map(|e| cost::loss_per_op(kept + rs[0][0].max(0.0) * del, del, e));
    let trap = et.map(|e| cost::loss_per_op(kept + rs[0][1].max(0.0) * del, del, e));
    for (n, name) in ["one driver per phase", "shared"].iter().enumerate() {
        eprintln!(
            "    {name}: η plain {:.5}–{:.5}, traps {:.5}–{:.5}; loss per op, fJ: #370's account {:.3}–{:.3}, plain with its even rise {:.3}–{:.3}, traps {:.3}–{:.3}; G plain ×{:.2}–{:.2}, traps ×{:.2}–{:.2}",
            ep[n][0],
            ep[n][1],
            et[n][0],
            et[n][1],
            base[n][1] * 1e15,
            base[n][0] * 1e15,
            none[n][1] * 1e15,
            none[n][0] * 1e15,
            trap[n][1] * 1e15,
            trap[n][0] * 1e15,
            (base[n][0] / none[n][0]).min(base[n][1] / none[n][1]),
            (base[n][0] / none[n][0]).max(base[n][1] / none[n][1]),
            (base[n][0] / trap[n][0]).min(base[n][1] / trap[n][1]),
            (base[n][0] / trap[n][0]).max(base[n][1] / trap[n][1])
        );
    }
    // with the slow loop (M = 32, tests/bank_relock_turned.rs) in place of
    // #18's controller on every phase, its energy [I] per bank_slow_cost
    let (lo, hi) = cost::COST.per_cycle(&Slow { m: 32, ..SLOW });
    for (name, cx, e) in [("plain", &plain, &runs[0]), ("traps", &trapped, &runs[1])] {
        let r: Vec<String> = drs
            .iter()
            .enumerate()
            .map(|(n, &dr)| {
                let open = ph::of_rails(&cx.design, &e.cycles, dr);
                let x = [lo, hi].map(|p| cost::eta(&cx.design, &open, p));
                // the loop's high energy with the low η end, and back
                let et = [x[1][0], x[0][1]];
                let l = cost::loss_per_op(kept + if name == "traps" { rs[0][1].max(0.0) } else { rs[0][0].max(0.0) } * del, del, et);
                format!(
                    "{dr:?}: η {:.5}–{:.5}, loss per op {:.3}–{:.3} fJ, G against #370's account with #18's controller (the controller swap is in it) ×{:.2}–{:.2}",
                    et[0],
                    et[1],
                    l[1] * 1e15,
                    l[0] * 1e15,
                    (base[n][0] / l[0]).min(base[n][1] / l[1]),
                    (base[n][0] / l[0]).max(base[n][1] / l[1])
                )
            })
            .collect();
        eprintln!(
            "    {name}, slow loop M = 32 ({:.1}–{:.1} fJ per phase per cycle [I]): {}",
            lo * 1e15,
            hi * 1e15,
            r.join("; ")
        );
    }
    eprintln!(
        "    block per cycle over the rails: delivered {:.4} fJ, kept {:.4} fJ",
        del * 1e15,
        kept * 1e15
    );
    let (peaks, bad) = budget::check(&ledger);
    for p in peaks {
        let mib = |b: u64| b as f64 / (1 << 20) as f64;
        eprintln!(
            "peak {}: {:.0} MiB of {:.0} MiB",
            p.key,
            mib(p.measured),
            mib(p.estimate)
        );
    }
    fails.extend(bad);
    if ev[1][wt][0].abs() >= ev[0][wp][0].abs() {
        fails.push("the traps do not lower the worst rail's 2nd harmonic".into());
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
