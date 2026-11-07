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
use recant_spice::bank_phases::{self as ph, Drivers, Eight};
use recant_spice::clocks::TICKS;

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
        "| phase | copies / rest pF | real share | motional fJ | delivered / recovered fJ | net fJ | sustained − Δstored fJ | balance / motional | rail mean − Vdd/2 | worst wave | worst |amp| / |phase| ° |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|---|---|---|");
    let sus = ph::sustained(&e.cycles);
    for (r, (c, s)) in e.rails.iter().zip(e.cycles.iter().zip(&sus)) {
        let n = c.len() as f64;
        let m = |f: &dyn Fn(&bc::CoCycle) -> f64| c.iter().map(f).sum::<f64>() / n;
        let res = m(&|x| x.res);
        let worst = c.iter().flat_map(|y| bc::errors(d, &y.v));
        let (a, p) = worst.fold((0.0f64, 0.0f64), |acc, x| {
            (acc.0.max(x.1.abs()), acc.1.max(x.2.abs()))
        });
        eprintln!(
            "| φ{} | {} / {:.3} | {:.3} | {:.4} | {:.4} / {:.4} | {:+.4} | {:+.4} | {:+.2e} | {:+.5} | {:.5} | {:.4} / {:.3} |",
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
            p
        );
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn eight_banked_phases_carry_the_real_block() {
    // every failure is collected, so both picks and every run print
    let mut fails = Vec::new();
    for i in 0..2 {
        let cx = Ctx::new(&asap7::tools_dir(), STORE.as_ref(), i).unwrap();
        let blocks = cx.blocks(STORE.as_ref()).unwrap();
        let runs = ph::measure(
            &cx,
            STORE.as_ref(),
            &blocks,
            &[Pattern::Random, Pattern::Zeros],
            COSIM_WAVES,
        )
        .unwrap();
        let d = &cx.design;
        for e in &runs {
            print(&cx, e);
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
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
