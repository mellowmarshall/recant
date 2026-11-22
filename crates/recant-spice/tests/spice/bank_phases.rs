//! All eight phases banked in one ngspice deck (issue #295, the 8-phase
//! item; src/bank_phases.rs) at both #290 picks, TT 25 °C, SRAM devices,
//! the median #17 wire. Run with
//! `cargo test --release -p recant-spice --test bank_phases -- --ignored --nocapture`.
//! The ngspice runs go through the bank co-simulation's run store in
//! cargo's test scratch directory ([`STORE`]), keyed by each deck's
//! fingerprint; every analysis runs again on read. The helper clamps and
//! the slice's inputs stay ideal sources on the bank's target wave.

use recant_spice::asap7;
use recant_spice::bank::C_REF;
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_jobs::{Ctx, block_of};
use recant_spice::bank_cosim_run::{self as run, COSIM_WAVES, Eta, clock_ratio, per_cycle_c};
use recant_spice::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
use recant_spice::bank_phases::{self as ph, Drivers, Eight};
use recant_spice::clocks::TICKS;
use recant_spice::ngspice_budget as budget;

/// The run store (shared with tests/bank_cosim.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The largest distance of a rail's copies plus its rest from `C_REF` at
/// the fundamental, fraction (the copies' capacitance taken from that
/// phase's own measured block current).
const LOAD_TOL: f64 = 1e-6;

/// The largest distance between a phase's replaced energy in the η account
/// and what its sustainer supplied, fraction of the energy delivered to its
/// rail load (the trapezoid sums' error follows the energy moved, 60 times
/// the motional loss; measured up to 6e-4, 2026-11-07).
const BALANCE: f64 = 1e-3;

fn print(cx: &Ctx, e: &Eight) {
    let d = &cx.design;
    eprintln!(
        "### {} — 8 phases banked, {} (functional {}, used {:.3})",
        d.pick.name,
        e.pattern.name(),
        e.outcome.functional(),
        e.outcome.used()
    );
    eprintln!(
        "| phase | copies / rest pF | real share | motional fJ | delivered / recovered fJ | net fJ | sustained − Δstored fJ | balance / motional | rail mean − Vdd/2 | worst wave | worst |amp| (k) / |phase| ° (k) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|---|---|---|");
    let sus = ph::sustained(&e.cycles);
    for (r, (c, s)) in e.rails.iter().zip(e.cycles.iter().zip(&sus)) {
        let n = c.len() as f64;
        let m = |f: &dyn Fn(&bc::CoCycle) -> f64| c.iter().map(f).sum::<f64>() / n;
        let res = m(&|x| x.res);
        // the worst amplitude and phase error over every harmonic, with the
        // harmonic that has it
        let errs: Vec<(usize, f64, f64)> = c.iter().flat_map(|y| bc::errors(d, &y.v)).collect();
        let (ka, a) = errs
            .iter()
            .map(|x| (x.0, x.1.abs()))
            .fold((0, 0.0f64), |m, x| if x.1 > m.1 { x } else { m });
        let (kp, p) = errs
            .iter()
            .map(|x| (x.0, x.2.abs()))
            .fold((0, 0.0f64), |m, x| if x.1 > m.1 { x } else { m });
        eprintln!(
            "| φ{} | {} / {:.3} | {:.3} | {:.4} | {:.4} / {:.4} | {:+.4} | {:+.4} | {:+.2e} | {:+.5} | {:.5} | {:.4} (k={}) / {:.3} (k={}) |",
            r.ph,
            r.split.replicas,
            r.split.rest.c * 1e12,
            r.split.replicas as f64 * r.split.c_block / C_REF,
            res * 1e15,
            m(&|x| x.delivered) * 1e15,
            m(&|x| x.recovered) * 1e15,
            m(&|x| x.delivered - x.recovered) * 1e15,
            s * 1e15,
            m(&|x| x.residual()) / res,
            c.iter()
                .map(|y| y.v[0].re / d.pick.vdd - 0.5)
                .fold(0.0, |a: f64, x| if x.abs() > a.abs() { x } else { a }),
            c.iter().map(|y| y.wave).fold(0.0, f64::max),
            a,
            ka,
            p,
            kp
        );
    }
}

/// The worst values over every phase of `e` (value, phase, harmonic):
/// amplitude error, phase error, rail mean from `Vdd/2`, wave error; and
/// the phases out of #18's margins (any harmonic over 2% or 2°).
fn summary(cx: &Ctx, e: &Eight) {
    let d = &cx.design;
    let mut amp = (0.0f64, 0, 0);
    let mut deg = (0.0f64, 0, 0);
    let mut mean = (0.0f64, 0);
    let mut wave = (0.0f64, 0);
    let mut out = Vec::new();
    for (r, c) in e.rails.iter().zip(&e.cycles) {
        let mut bad = false;
        for y in c {
            for (k, a, p) in bc::errors(d, &y.v) {
                if a.abs() > amp.0 {
                    amp = (a.abs(), r.ph, k);
                }
                if p.abs() > deg.0 {
                    deg = (p.abs(), r.ph, k);
                }
                bad |= a.abs() > AMP_MARGIN || p.abs() > PHASE_MARGIN_DEG;
            }
            // every #18 margin counts, the in-band wave included (bank_lock::locked)
            bad |= y.band > WAVE_MARGIN;
            let m = (y.v[0].re / d.pick.vdd - 0.5).abs();
            if m > mean.0 {
                mean = (m, r.ph);
            }
            if y.wave > wave.0 {
                wave = (y.wave, r.ph);
            }
        }
        if bad {
            out.push(format!("φ{}", r.ph));
        }
    }
    eprintln!(
        "    worst over the phases: amplitude {:.4} (φ{}, k={}), phase {:.3}° (φ{}, k={}), rail mean {:.5} of Vdd (φ{}), wave {:.5} (φ{}); out of #18's margins: {}",
        amp.0,
        amp.1,
        amp.2,
        deg.0,
        deg.1,
        deg.2,
        mean.0,
        mean.1,
        wave.0,
        wave.1,
        out.join(" ")
    );
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn eight_banked_phases_carry_the_real_block() {
    // every failure is collected, so both picks and every run print
    let mut fails = Vec::new();
    let picks: Vec<Ctx> = (0..2)
        .map(|i| Ctx::new(&asap7::tools_dir(), STORE.as_ref(), i).unwrap())
        .collect();
    // both picks at once: their runs share the co-simulation's ngspice pool
    let ledger = budget::Ledger::default();
    let measured: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = picks
            .iter()
            .map(|cx| {
                let ledger = &ledger;
                s.spawn(recant_meter::carry(move || {
                    budget::recording(ledger, || {
                        let blocks = cx.blocks(STORE.as_ref())?;
                        let patterns = [Pattern::Random, Pattern::Zeros];
                        let runs =
                            ph::measure(cx, STORE.as_ref(), &blocks, &patterns, COSIM_WAVES)?;
                        Ok::<_, String>((blocks, runs))
                    })
                }))
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("a pick")).collect()
    });
    for (cx, m) in picks.iter().zip(measured) {
        let (blocks, runs) = m.unwrap();
        let d = &cx.design;
        for e in &runs {
            print(cx, e);
            summary(cx, e);
            let eta = |dr: Drivers| ph::of_rails(d, &e.cycles, dr);
            let (each, back, shared) = (
                eta(Drivers::Each),
                eta(Drivers::TakeBack),
                eta(Drivers::Shared),
            );
            let lead = &e.cycles[bc::PHASE];
            let one = Eta::of_cosim(d, lead);
            let balanced = Eta::balanced(d, lead, clock_ratio(&e.outcome));
            let (model, _, _) = run::model(d, &cx.stage, 64);
            let x = ph::replaced(&e.cycles);
            eprintln!(
                "η 8 phases, one driver per phase (1/e − 1 both ways, conservative) {:.5}–{:.5} (clock loss / delivered {:.4}–{:.4}); taking back at (1 − e) {:.5}–{:.5}; one shared driver {:.5}–{:.5}",
                each.eta[0],
                each.eta[1],
                each.per_delivered[1],
                each.per_delivered[0],
                back.eta[0],
                back.eta[1],
                shared.eta[0],
                shared.eta[1]
            );
            eprintln!(
                "    per cycle: motional {:.4} pJ, Σ|replaced| {:.4} pJ, Σ replaced {:.4} pJ; from φ3 alone: balanced-rail estimate {:.5}–{:.5}, one-phase bound {:.5}–{:.5}; #18's R–C model {:.5}–{:.5}; net / delivered over all eight rails {:.4}, all eight clocks (chain) {:.4}",
                each.res * 1e12,
                x.iter().map(|v| v.abs()).sum::<f64>() * 1e12,
                x.iter().sum::<f64>() * 1e12,
                balanced.eta[0],
                balanced.eta[1],
                one.eta[0],
                one.eta[1],
                model.eta[0],
                model.eta[1],
                1.0 - each.recovered / each.delivered,
                clock_ratio(&e.outcome)
            );
            // every rail carries its own phase's load: the copies of the
            // block's measured capacitance on that phase plus the rest
            let random = block_of(&blocks, Pattern::Random);
            for r in &e.rails {
                let c = per_cycle_c(d, &random.rails[r.ph]);
                let c = c.iter().sum::<f64>() / c.len() as f64;
                let total = r.split.replicas as f64 * c + r.split.rest.c;
                if (total / C_REF - 1.0).abs() > LOAD_TOL {
                    fails.push(format!("φ{}: copies plus rest {total:e} F", r.ph));
                }
            }
            if !e.outcome.functional() {
                fails.push(format!(
                    "{}: not functional {:?}",
                    e.pattern.name(),
                    e.outcome
                ));
            }
            // every phase is banked
            if !e.rails.iter().map(|r| r.ph).eq(0..TICKS) {
                fails.push(format!("{}: banked phases differ", e.pattern.name()));
            }
            // the η account replaces, on every phase, what that phase's
            // sustainer supplied: energy one rail gives back on another is
            // neither lost nor counted twice
            let sus = ph::sustained(&e.cycles);
            for ((r, c), (rep, s)) in e
                .rails
                .iter()
                .zip(&e.cycles)
                .zip(ph::replaced(&e.cycles).iter().zip(&sus))
            {
                let del = c.iter().map(|x| x.delivered).sum::<f64>() / c.len() as f64;
                if (rep - s).abs() >= BALANCE * del {
                    fails.push(format!(
                        "{} φ{}: replaced {rep:e}, sustained {s:e}, delivered {del:e}",
                        e.pattern.name(),
                        r.ph
                    ));
                }
            }
            // the settled open-loop drives (from the block on the ideal
            // wave) are reported: with every rail banked they leave the 9th
            // harmonic's margin and the rail-mean tolerance (the table); the
            // closed loop is tests/bank_loop.rs
        }
    }
    // every run this test made stays within the peak memory it was
    // admitted by, and above half of it (else the measurement, or the
    // estimate, is off)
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
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
