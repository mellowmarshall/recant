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
use recant_spice::bank_lock::{SUSTAINER, Sustainer};
use recant_spice::bank_lock_ballast::BALLAST;
use recant_spice::bank_report::{Case, case};
use recant_spice::bank_trace::{End, Stage, loads};

/// Cycles and time steps per cycle of the test's runs (the report runs
/// longer and finer, `recant-bank`).
const CYCLES: usize = 2048;
const STEPS: usize = 160;

/// The controller's interval here: the runs pass three updates.
const UPDATE: usize = 512;

fn check_bank_lock(cycles: usize, steps_per: usize, update_cycles: usize) {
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
    let data = loads(&steps, cycles, End::Lo, &stage).expect("loads");
    let mut distinct: Vec<u64> = data.iter().map(|c| c.to_bits()).collect();
    distinct.sort_unstable();
    distinct.dedup();
    // forward and uncompute, memory and control: three loads at the low end
    assert_eq!(distinct.len(), 3, "the load follows the classes");
    let pick = PICKS[0];
    let end = End::Lo;
    let sus = Sustainer {
        update_cycles,
        ..SUSTAINER
    };
    let with = case(
        Case::main(pick, end, Some(BALLAST)),
        &data,
        &stage,
        &sus,
        steps_per,
    );
    let without = case(Case::main(pick, end, None), &data, &stage, &sus, steps_per);
    // with the ballast: every cycle locked, the energy balances, η near
    // #142's budget
    assert_eq!(with.locked, cycles, "{with:?}");
    let a = &with.account.0;
    assert!(
        a.residual(with.enable).abs() < 1e-6 * a.clock_loss(),
        "{a:?}"
    );
    // η without the controller's share: the test updates 8× as often as the
    // report, so its controller costs 8× as much
    let ctl = a.controller / (a.ct_v2 * a.cycles as f64);
    assert!(
        a.eta() + ctl > 0.97 && a.eta() + ctl < 0.995,
        "{} {ctl}",
        a.eta()
    );
    assert!(a.ballast > 0.0 && with.enable > 0.0, "the ballast switches");
    // First-order boundary stored-energy approximation for the data load
    // capacitor between its initial mean-trim value and the final cycle's
    // class (assuming the data capacitor starts at `vdd` at `θ = 0`, yielding
    // `net/cell = 0.9995` at 512 cycles and `0.99976` at 2048 cycles, within ±1%).
    let mean_data = data.iter().sum::<f64>() / data.len() as f64;
    let boundary = 0.5 * (data[cycles - 1] - mean_data) * pick.vdd.powi(2);
    let net = a.delivered - a.recovered - boundary;
    assert!(
        a.recovered < a.delivered && net > a.cell * 0.99 && net < a.cell * 1.01,
        "net/cell={} {a:?}",
        net / a.cell
    );
    // without: lock is lost at once, and the fundamental's amplitude follows
    // the trace's load changes (a larger load, a smaller swing)
    assert!(without.first_unlock.is_some_and(|c| c < 8), "{without:?}");
    let follows = without.follows.expect("a varying load");
    assert!(follows < -0.5, "{follows}");
    // its energy balances too, charge sharing at the load changes included
    let b = &without.account.0;
    assert!(b.shared > 0.0);
    assert!(b.residual(0.0).abs() < 1e-4 * b.clock_loss(), "{b:?}");
    println!(
        "with ballast: eta {:.4}, worst wave {:.4}%; without: first unlock {:?}, follows {follows:.3}",
        a.eta(),
        100.0 * with.wave,
        without.first_unlock
    );
}

#[test]
fn bank_holds_lock_over_the_gcd_trace_only_with_ballast_sample() {
    check_bank_lock(512, 40, 128);
}

#[test]
#[ignore = "tier2"]
fn tier2_bank_holds_lock_over_the_gcd_trace_only_with_ballast() {
    let _budget = recant_meter::budget!();
    check_bank_lock(CYCLES, STEPS, UPDATE);
}

/// The stored gcd class trace of the ballast co-simulation (issue #724,
/// crates/recant-spice/tests/data/bank_trace_gcd.txt; recant-spice cannot
/// depend on this crate to record it): one class per line, the same run as
/// [`check_bank_lock`]'s. `RECANT_BLESS_TRACE=1` writes it.
#[test]
fn the_stored_gcd_trace_is_the_recorded_one() {
    let ir = Temp::with("suite.ll", suite_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let o = opts(&[12, 18], recant_syntax::runs::DEFAULT_FUEL, LIFT_BUDGET);
    let steps = record(file, Some("suite::arith::gcd"), &o).expect("the trace");
    let text: String = steps.iter().map(|s| format!("{s}\n")).collect();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-spice/tests/data/bank_trace_gcd.txt"
    );
    if std::env::var_os("RECANT_BLESS_TRACE").is_some() {
        std::fs::write(path, &text).expect("write the trace");
    }
    let stored = std::fs::read_to_string(path).expect("the stored trace");
    assert_eq!(stored, text, "stale: rerun with RECANT_BLESS_TRACE=1");
}
