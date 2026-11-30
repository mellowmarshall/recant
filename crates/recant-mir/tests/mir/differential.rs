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

use crate::support;

use recant_mir::interp::{State, Stop, run_state};
use recant_mir::ir::Dir;
use recant_mir::{lower::lower, wf};
use recant_syntax::corebend::{Exec, Parks, exec_all_flagged};
use recant_syntax::runs::Outcome;
use support::{all_examples, memory_programs, outcome, programs};

/// How many generated programs run, without and with memory, park and
/// burn statements.
const PROGRAMS: usize = 2000;
const MEMORY_PROGRAMS: usize = 600;
/// How many programs go into one Bend file.
const BATCH: usize = 100;

/// A program with its runs.
struct Job {
    name: String,
    path: Option<std::path::PathBuf>,
    src: String,
    fuel: u32,
    budget: u32,
    start: Vec<u32>,
    other: Vec<u32>,
}

fn parse_job(j: &Job) -> recant_syntax::ast::Program {
    let parsed = match &j.path {
        Some(p) => recant_syntax::parse_file(p, &j.src),
        None => recant_syntax::parse(&j.src),
    };
    parsed.unwrap_or_else(|d| panic!("{}: {d:?}", j.name))
}

/// The R-MIR outcomes of a job, each with the park flags of its store:
/// forward, backward after it, backward from the other store.
fn mir(j: &Job) -> Vec<(Outcome, Parks)> {
    let p = parse_job(j);
    let m = lower(&p).unwrap_or_else(|d| panic!("{}: {d:?}", j.name));
    let c = wf::check(&m).unwrap_or_else(|e| panic!("{}: {e:?}", j.name));
    let (f, b) = (j.fuel, j.budget);
    let n = m.vars.len();
    let start = State::flat(n, &j.start).expect("a store of the program's width");
    let fwd = run_state(&c, Dir::Forward, f, b, start);
    // the inverse runs on the forward run's end store, park flags included
    // (core.bend's there_back)
    let back = match &fwd {
        Ok(end) => run_state(&c, Dir::Backward, f, b, end.clone()),
        // a stopped state stays stopped (core.bend law stop_kept)
        Err(why) => Err(*why),
    };
    let other = State::flat(n, &j.other).expect("a store of the program's width");
    let other = run_state(&c, Dir::Backward, f, b, other);
    let flagged = |r: Result<State, Stop>| {
        let parks = r.as_ref().map_or(Vec::new(), State::parks);
        (outcome(r.map(|s| s.words())), parks)
    };
    vec![flagged(fwd), flagged(back), flagged(other)]
}

/// The core.bend runs of a job.
fn execs(j: &Job) -> [Exec; 2] {
    let p = parse_job(j);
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
    for ex in all_examples() {
        for (i, r) in ex.runs.iter().enumerate() {
            jobs.push(Job {
                name: format!("{} run {i}", ex.file),
                path: Some(ex.path.clone()),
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
            path: None,
            src: case.src,
            fuel: case.fuel,
            budget: case.budget,
            start: case.start,
            other: case.other,
        });
    }
    let cases = memory_programs(0xd1ff_0315, MEMORY_PROGRAMS);
    for (i, case) in cases.into_iter().enumerate() {
        jobs.push(Job {
            name: format!("memory program {i}:\n{}", case.src),
            path: None,
            src: case.src,
            fuel: case.fuel,
            budget: case.budget,
            start: case.start,
            other: case.other,
        });
    }
    let core = include_str!("../../../../spec/core/core.bend");
    let mut tally = std::collections::BTreeMap::new();
    for batch in jobs.chunks(BATCH) {
        let xs: Vec<Exec> = batch.iter().flat_map(execs).collect();
        let got = exec_all_flagged(core, &xs, "recant-mir-differential")
            .unwrap_or_else(|e| panic!("{e}"));
        for (j, pair) in batch.iter().zip(got.chunks(2)) {
            let want: Vec<(Outcome, Parks)> = pair.iter().flatten().cloned().collect();
            assert_eq!(
                mir(j),
                want,
                "{}\nfuel {} budget {}",
                j.name,
                j.fuel,
                j.budget
            );
            for (o, parks) in &want {
                if parks.iter().any(Option::is_some) {
                    *tally
                        .entry("ok, parked at the end".to_string())
                        .or_insert(0) += 1;
                }
                let key = match o {
                    Outcome::Ok(_) => "ok",
                    Outcome::Stop(why) => why.as_str(),
                };
                *tally.entry(key.to_string()).or_insert(0) += 1;
            }
        }
    }
    println!(
        "{examples} example runs, {PROGRAMS} programs and {MEMORY_PROGRAMS} memory programs agree; outcomes {tally:?}"
    );
    for why in [Stop::Assert, Stop::Fuel, Stop::Parked] {
        assert!(tally.get(why.name()).is_some_and(|&n| n > 50), "{tally:?}");
    }
    for why in [Stop::Mem, Stop::Null, Stop::Horizon] {
        assert!(tally.get(why.name()).is_some_and(|&n| n > 10), "{tally:?}");
    }
    assert!(tally.get("ok").is_some_and(|&n| n > 200), "{tally:?}");
    // the park flags of an end store are compared too (core.bend StPark)
    let parked = tally.get("ok, parked at the end");
    assert!(parked.is_some_and(|&n| n > 20), "{tally:?}");
}
