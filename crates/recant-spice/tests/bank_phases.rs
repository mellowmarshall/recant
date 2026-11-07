//! All eight phases banked in one ngspice deck (issue #295, the 8-phase
//! item; src/bank_phases.rs) at both #290 picks, TT 25 °C, SRAM devices,
//! the median #17 wire. Run with
//! `cargo test --release -p recant-spice --test bank_phases -- --ignored --nocapture`.
//! The ngspice runs go through the bank co-simulation's run store in
//! cargo's test scratch directory ([`STORE`]), keyed by each deck's
//! fingerprint; every analysis runs again on read.

use recant_spice::asap7;
use recant_spice::bank_cosim::{self as bc, Pattern};
use recant_spice::bank_cosim_jobs::Ctx;
use recant_spice::bank_cosim_run::{COSIM_WAVES, Eta, clock_ratio};
use recant_spice::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG};
use recant_spice::bank_phases::{self as ph, Eight};
use recant_spice::clocks::TICKS;

/// The run store (shared with tests/bank_cosim.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The largest distance of a rail's mean from `Vdd/2`, fraction of `Vdd`
/// (as tests/bank_cosim.rs).
const DC_TOL: f64 = 0.005;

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
        "| phase | copies / rest pF | motional fJ | delivered / recovered fJ | net fJ | sustained − Δstored fJ | balance / motional | rail mean − Vdd/2 | worst wave | worst |amp| / |phase| ° |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|---|---|");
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
            "| φ{} | {} / {:.3} | {:.4} | {:.4} / {:.4} | {:+.4} | {:+.4} | {:+.2e} | {:+.5} | {:.5} | {:.4} / {:.3} |",
            r.ph,
            r.split.replicas,
            r.split.rest.c * 1e12,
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
            let eta = ph::of_rails(d, &e.cycles);
            let lead = &e.cycles[bc::PHASE];
            let one = Eta::of_cosim(d, lead);
            let balanced = Eta::balanced(d, lead, clock_ratio(&e.outcome));
            eprintln!(
                "η 8 phases {:.5}–{:.5} (clock loss / delivered {:.4}–{:.4}); from φ3 alone: balanced-rail estimate {:.5}–{:.5}, one-phase bound {:.5}–{:.5}; net / delivered over all eight rails {:.4}, all eight clocks (chain) {:.4}",
                eta.eta[0],
                eta.eta[1],
                eta.per_delivered[1],
                eta.per_delivered[0],
                balanced.eta[0],
                balanced.eta[1],
                one.eta[0],
                one.eta[1],
                1.0 - eta.recovered / eta.delivered,
                clock_ratio(&e.outcome)
            );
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
            // constant data: every rail's mean and harmonics in their margins
            if e.pattern == Pattern::Zeros {
                for (r, c) in e.rails.iter().zip(&e.cycles) {
                    let dc = c
                        .iter()
                        .map(|y| (y.v[0].re / d.pick.vdd - 0.5).abs())
                        .fold(0.0, f64::max);
                    if dc > DC_TOL {
                        fails.push(format!("all-0 φ{}: rail mean off by {dc}", r.ph));
                    }
                    for (k, a, p) in c.iter().flat_map(|y| bc::errors(d, &y.v)) {
                        if a.abs() > AMP_MARGIN || p.abs() > PHASE_MARGIN_DEG {
                            fails.push(format!("all-0 φ{} k={k}: {a} {p}", r.ph));
                        }
                    }
                }
            }
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
