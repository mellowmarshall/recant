//! The backend certificates on the real programs: every procedure of the
//! examples and every lifted function that slice 1's encoder takes,
//! compiled by `recant-backend`; `backend` and `backend-back` for each are
//! built here, and proved in the audit run's cross-check
//! (tests/backend_audit, #170): the solver suite proves the structural
//! `backend-sim` instead. A refuted one fails
//! with what the emulator and the interpreter do on the counterexample. A
//! negative control on the same real code: a program against the R-MIR of
//! its inverse is refuted, and the emulator and the interpreter confirm
//! the counterexample. Needs Z3 for the proofs (scripts/smt/setup.sh).

use crate::proofs::word;
use crate::support::{Built, LIMIT, SPILLED_LIFTED, built, compiled_lifted, examples, z3};
use recant_backend::exec::Outcome as Emu;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::invert;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::cert::{self, Certificate, Outcome};

/// Fuel for the interpreter (loop-free: one unit per call level).
const FUEL: u32 = 64;

/// The certificates of every program slice 1 accepts.
fn certificates(all: &[Built]) -> Vec<Certificate> {
    let mut certs = Vec::new();
    for b in all {
        let c = wf::check(&b.module).expect("checked");
        let one = backend(&c, &b.compiled, &b.name).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        let two = backend_back(&b.compiled, &b.name).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        certs.push(one);
        certs.push(two);
    }
    certs
}

/// Every program slice 1 accepts compiles and encodes on both sides,
/// without the solver; each query has the same text when built twice.
fn check_backend_encoded(all: &[Built]) {
    let (a, b) = (certificates(all), certificates(all));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{} {:?}", x.name, x.claim);
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_every_program_slice_1_accepts_is_compiled_and_encoded() {
    let _budget = recant_meter_budgets::budget!();
    let (all, refused) = built();
    for (name, e) in &refused {
        println!("backend: not compiled: {name}: {e}");
    }
    assert!(refused.is_empty(), "the backend spills: nothing is refused");
    check_backend_encoded(&all);
    println!(
        "backend: {} programs compiled and encoded, {} refused by the backend",
        all.len(),
        refused.len()
    );
    assert!(all.len() >= 20, "{} programs", all.len());
}

/// Tier 1 representative: first, last, and every 5th compiled example encoded twice.
#[test]
fn program_slice_1_sample_is_compiled_and_encoded() {
    let exs: Vec<Built> = crate::support::compiled_examples()
        .into_iter()
        .filter(|b| crate::support::encodes(&wf::check(&b.module).expect("checked")))
        .collect();
    let last = exs.len().saturating_sub(1);
    let sample: Vec<Built> = exs
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i == last || *i % 5 == 0)
        .map(|(_, b)| b)
        .collect();
    assert!(!sample.is_empty());
    check_backend_encoded(&sample);
}

/// Every lifted function, loops included, on recant-emu against the
/// interpreter: each start whose R-MIR run finishes at fuel and budget
/// [`FUEL`] ends on the emulator with the same store and every other
/// register and data word 0, and the emulator's backward run from that end
/// gives the start back, as R-MIR's does; at least two starts of each
/// finish. [`SPILLED_LIFTED`] of them need the spilled layout.
#[test]
fn every_lifted_function_runs_on_the_emulator_as_on_the_interpreter() {
    let all = compiled_lifted();
    let (mut spilled, mut finished, mut stopped) = (0, 0, 0);
    for b in &all {
        let c = wf::check(&b.module).expect("checked");
        let p = &b.compiled;
        spilled += usize::from(p.layout.is_spilled());
        let mut both_ways = 0;
        for st in &b.starts {
            let Ok(end) = run(&c, Dir::Forward, FUEL, FUEL, st) else {
                stopped += 1;
                continue;
            };
            assert_eq!(run(&c, Dir::Backward, FUEL, FUEL, &end).as_ref(), Ok(st));
            let fwd = p.run(p.load(st, EmuDir::Forward), LIMIT);
            assert_eq!(fwd, Emu::Done(end.clone()), "{} from {st:x?}", b.name);
            let back = p.run(p.load(&end, EmuDir::Backward), LIMIT);
            assert_eq!(back, Emu::Done(st.clone()), "{} back from {end:x?}", b.name);
            both_ways += 1;
        }
        assert!(both_ways >= 2, "{}: {both_ways} starts finish", b.name);
        finished += both_ways;
    }
    println!(
        "emulator: {} lifted functions ({spilled} spilled), {finished} starts finish both ways, {stopped} stop in R-MIR at fuel {FUEL}",
        all.len()
    );
    assert_eq!(spilled, SPILLED_LIFTED, "spilled lifted functions");
}

/// A wrong backend claim on real code: the compiled ChaCha quarter round
/// against the R-MIR of its inverse. It is refuted, and on the
/// counterexample the emulator's forward run gives the R-MIR forward run's
/// store, not the inverse's.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_backend_claim_is_refuted_with_a_real_counterexample() {
    let ex = examples()
        .into_iter()
        .find(|e| e.file == "chacha_quarter_round.rc")
        .expect("the example");
    let c = wf::check(&ex.module).expect("checked");
    let p = recant_backend::compile(&c).expect("compiles");
    let mut inv = ex.module.clone();
    inv.main = invert::proc(&ex.module.main);
    let ci = wf::check(&inv).expect("checked");
    let wrong = backend(&ci, &p, "the quarter round against its inverse").expect("built");
    let Outcome::Refuted(cex) = cert::prove(&z3(), &wrong).expect("decided").outcome else {
        panic!("the wrong claim is not refuted");
    };
    let start: Vec<u32> = (0..cex.len()).map(|i| word(&cex, i)).collect();
    let forward = run(&c, Dir::Forward, FUEL, 0, &start).expect("runs");
    let inverse = run(&ci, Dir::Forward, FUEL, 0, &start).expect("runs");
    let emu = p.run(p.load(&start, EmuDir::Forward), LIMIT);
    println!("refuted: from {start:x?} recant-emu gives {emu:x?}, the inverse R-MIR {inverse:x?}");
    assert_eq!(emu, Emu::Done(forward));
    assert_ne!(emu, Emu::Done(inverse));
}
