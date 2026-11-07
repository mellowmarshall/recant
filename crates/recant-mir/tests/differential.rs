//! The R-MIR interpreter against core.bend's `exec`, in Bend 2: generated
//! well-formed programs (`support::programs`) and the examples' run lines,
//! each lowered once by recant-syntax to core terms and once to R-MIR. Each
//! program runs three ways: forward from its start store; the inverse after
//! the forward run; and the inverse (backward) from another store. The
//! outcomes, stores and stop reasons, must be equal.
//!
//! Ignored by default: it needs Bend 2 (`recant_syntax::corebend` says
//! where it looks). Run it with
//! `cargo test -p recant-mir --test differential -- --ignored --nocapture`.

mod support;

use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_mir::{lower::lower, wf};
use recant_syntax::corebend::{Exec, exec_all};
use recant_syntax::runs::Outcome;
use support::{examples, outcome, programs};

/// How many generated programs run.
const PROGRAMS: usize = 2000;
/// How many programs go into one Bend file.
const BATCH: usize = 100;

/// A program with its runs.
struct Job {
    name: String,
    src: String,
    fuel: u32,
    budget: u32,
    start: Vec<u32>,
    other: Vec<u32>,
}

/// The R-MIR outcomes of a job: forward, backward after it, backward from
/// the other store.
fn mir(j: &Job) -> Vec<Outcome> {
    let p = recant_syntax::parse(&j.src).unwrap_or_else(|d| panic!("{}: {d:?}", j.name));
    let m = lower(&p).unwrap_or_else(|d| panic!("{}: {d:?}", j.name));
    let c = wf::check(&m).unwrap_or_else(|e| panic!("{}: {e:?}", j.name));
    let (f, b) = (j.fuel, j.budget);
    let fwd = run(&c, Dir::Forward, f, b, &j.start);
    let back = match &fwd {
        Ok(end) => run(&c, Dir::Backward, f, b, end),
        // a stopped state stays stopped (core.bend law stop_kept)
        Err(why) => Err(*why),
    };
    let other = run(&c, Dir::Backward, f, b, &j.other);
    vec![outcome(fwd), outcome(back), outcome(other)]
}

/// The core.bend runs of a job.
fn execs(j: &Job) -> [Exec; 2] {
    let p = recant_syntax::parse(&j.src).unwrap_or_else(|d| panic!("{}: {d:?}", j.name));
    let t = recant_syntax::lower::lower(&p).unwrap_or_else(|d| panic!("{}: {d:?}", j.name));
    let exec = |inverse, and_back, start: &[u32]| Exec {
        procs: t.procs.clone(),
        prog: t.prog.clone(),
        inverse,
        and_back,
        fuel: j.fuel,
        budget: j.budget,
        start: start.to_vec(),
        vars: t.vars,
    };
    [exec(false, true, &j.start), exec(true, false, &j.other)]
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn interpreter_equals_core_bend() {
    let mut jobs = Vec::new();
    for ex in examples() {
        for (i, r) in ex.runs.iter().enumerate() {
            jobs.push(Job {
                name: format!("{} run {i}", ex.file),
                src: ex.src.clone(),
                fuel: r.fuel,
                budget: r.budget,
                other: r.start.clone(),
                start: r.start.clone(),
            });
        }
    }
    let examples = jobs.len();
    for (i, case) in programs(0xd1ff_0113, PROGRAMS).into_iter().enumerate() {
        jobs.push(Job {
            name: format!("program {i}:\n{}", case.src),
            src: case.src,
            fuel: case.fuel,
            budget: case.budget,
            start: case.start,
            other: case.other,
        });
    }
    let core = include_str!("../../../spec/core/core.bend");
    let mut tally = std::collections::BTreeMap::new();
    for batch in jobs.chunks(BATCH) {
        let xs: Vec<Exec> = batch.iter().flat_map(execs).collect();
        let got = exec_all(core, &xs, "recant-mir-differential").unwrap_or_else(|e| panic!("{e}"));
        for (j, pair) in batch.iter().zip(got.chunks(2)) {
            let want: Vec<Outcome> = pair.iter().flatten().cloned().collect();
            assert_eq!(
                mir(j),
                want,
                "{}\nfuel {} budget {}",
                j.name,
                j.fuel,
                j.budget
            );
            for o in &want {
                let key = match o {
                    Outcome::Ok(_) => "ok",
                    Outcome::Stop(why) => why.as_str(),
                };
                *tally.entry(key.to_string()).or_insert(0) += 1;
            }
        }
    }
    println!("{examples} example runs and {PROGRAMS} programs agree; outcomes {tally:?}");
    for why in [Stop::Assert, Stop::Fuel] {
        assert!(tally.get(why.name()).is_some_and(|&n| n > 50), "{tally:?}");
    }
    assert!(tally.get("ok").is_some_and(|&n| n > 200), "{tally:?}");
}
