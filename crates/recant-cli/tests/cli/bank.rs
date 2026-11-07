//! The power clock's bank over a recorded instruction-mix trace (issue
//! #18, slice 3; crates/recant-spice/src/bank_report.rs): the PISA-T class
//! trace of the lifted suite kernel `gcd`, recorded through the profile's
//! watcher, drives the rail load; with the ballast the bank holds lock and
//! its energy balances, without it the waveform follows the trace's load
//! changes and lock is lost.

use crate::profile::{LIFT_BUDGET, opts, suite_ir};
use crate::support::Temp;
use recant_cli::profile::{Class, profile};
use recant_cli::profile_trace::record;
use recant_spice::bank::PICKS;
use recant_spice::bank_lock::BALLAST;
use recant_spice::bank_report::{Case, case};
use recant_spice::bank_trace::{End, Stage, loads};

/// Cycles and time steps per cycle of the test's runs (the report runs
/// longer and finer, `recant-bank`).
const CYCLES: usize = 2048;
const STEPS: usize = 128;

#[test]
fn bank_holds_lock_over_the_gcd_trace_only_with_ballast() {
    let ir = Temp::with("suite.ll", suite_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let func = "suite::arith::gcd";
    let o = opts(&[12, 18], recant_syntax::runs::DEFAULT_FUEL, LIFT_BUDGET);
    let steps = record(file, Some(func), &o).expect("the trace");
    // the trace is the profile's PISA-T run, step by step
    let (p, _) = profile(file, Some(func), &o, false).expect("profile");
    assert_eq!(steps.len() as u64, p.pisa.steps);
    let memory = steps.iter().filter(|s| **s == "memory").count() as u64;
    assert_eq!(memory, p.pisa.get(Class::Memory));
    let stage = Stage::of_data().expect("stage");
    let data = loads(&steps, CYCLES, End::Lo, &stage).expect("loads");
    let mut distinct: Vec<u64> = data.iter().map(|c| c.to_bits()).collect();
    distinct.sort_unstable();
    distinct.dedup();
    // forward and uncompute, memory and control: three loads at the low end
    assert_eq!(distinct.len(), 3, "the load follows the classes");
    let pick = PICKS[0];
    let end = End::Lo;
    let with = case(
        Case {
            pick,
            end,
            ballast: Some(BALLAST),
        },
        &data,
        &stage,
        STEPS,
    );
    let without = case(
        Case {
            pick,
            end,
            ballast: None,
        },
        &data,
        &stage,
        STEPS,
    );
    // with the ballast: every cycle locked, the energy balances, η near
    // #142's budget
    assert_eq!(with.locked, CYCLES, "{with:?}");
    let a = &with.account.0;
    assert!(
        a.residual(with.enable).abs() < 1e-6 * a.clock_loss(),
        "{a:?}"
    );
    assert!(a.eta() > 0.97 && a.eta() < 0.99, "{}", a.eta());
    assert!(a.ballast > 0.0 && with.enable > 0.0, "the ballast switches");
    assert!(a.recovered < a.delivered && a.delivered - a.recovered > a.cell * 0.99);
    // without: lock is lost at once, and the fundamental's amplitude follows
    // the trace's load changes (a larger load, a smaller swing)
    assert!(without.first_unlock.is_some_and(|c| c < 8), "{without:?}");
    let follows = without.follows.expect("a varying load");
    assert!(follows < -0.5, "{follows}");
    println!(
        "with ballast: eta {:.4}, worst wave {:.4}%; without: first unlock {:?}, follows {follows:.3}",
        a.eta(),
        100.0 * with.wave,
        without.first_unlock
    );
}
