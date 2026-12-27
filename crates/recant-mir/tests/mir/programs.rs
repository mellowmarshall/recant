//! R-MIR on real programs: the examples of spec/lang/examples with their
//! stated results, and generated well-formed programs.
//!
//! - Every `// run:` line runs forward to its stated result, and when the
//!   run finishes, backward from the result to the start, bit for bit.
//! - Backward running is running the inverse program.
//! - The inverse of the inverse is the original, and the inverse of a
//!   lowered module is checked.
//! - The printed form reads back to the same module and prints the same.
//! - Every value is live from its definition to its one consumer, then
//!   clean.

use crate::support;

use recant_ast::runs::Outcome;
use recant_mir::charge::{Charge, Pos};
use recant_mir::interp::{Ran, State, run_seen};
use recant_mir::interp::{Stop, run};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Module};
use recant_mir::{invert, lower::lower, parse::parse, print::print, wf};
use support::{all_examples, examples, outcome, programs};

fn module(name: &str, src: &str) -> Module {
    let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{name}: {ds:?}"))
}

fn module_file(name: &str, path: &std::path::Path, src: &str) -> Module {
    let p = recant_syntax::parse_file(path, src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{name}: {ds:?}"))
}

/// The properties of the form that hold for every program.
fn form_holds(name: &str, m: &Module) {
    let c = wf::check(m).unwrap_or_else(|e| panic!("{name}: {e:?}\n{}", print(m)));
    let inv = invert::module(m);
    assert_eq!(&invert::module(&inv), m, "{name}: inv(inv(m)) == m");
    for p in m.procs.iter().chain([&m.main]) {
        assert_eq!(
            &invert::proc(&invert::proc(p)),
            p,
            "{name}: inv(inv({}))",
            p.name
        );
    }
    let mut both = m.clone();
    both.procs = m.procs.iter().map(invert::proc).collect();
    for x in [&inv, &both] {
        if let Err(e) = wf::check(x) {
            panic!(
                "{name}: the inverse is not well formed: {e:?}\n{}",
                print(x)
            );
        }
    }
    let text = print(m);
    let back = parse(&text).unwrap_or_else(|e| panic!("{name}: {e}\n{text}"));
    assert_eq!(&back, m, "{name}: the printed form reads back:\n{text}");
    assert_eq!(print(&back), text, "{name}: printing is stable");
    for (p, info) in c.procs() {
        assert_eq!(
            info.lifetimes.iter().map(|b| b.len()).sum::<usize>(),
            info.values,
            "{name}: every value of {} has a lifetime",
            p.name
        );
        for (b, (v, l)) in info
            .lifetimes
            .iter()
            .enumerate()
            .flat_map(|(b, ls)| ls.iter().map(move |vl| (b, vl)))
        {
            assert_eq!(l.block, b, "{name}: %{} lives in its block", v.0);
            assert!(
                l.def < l.last_use,
                "{name}: %{} is used after its definition",
                v.0
            );
            assert_eq!(l.charge(l.block, l.def), Some(Charge::Live));
            assert_eq!(l.charge(l.block, l.last_use), Some(Charge::Clean));
            assert_eq!(l.charge(l.block, Pos::Tail), Some(Charge::Clean));
        }
    }
}

pub(crate) const HEAVY_SCOPED: &[&str] =
    &["aead.rc", "aes.rc", "ekf_q16.rc", "poly1305.rc", "sha2.rc"];

pub(crate) fn is_heavy_scoped(ex: &support::Example) -> bool {
    ex.path
        .parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n == "scoped")
        && HEAVY_SCOPED.contains(&ex.file.as_str())
}

fn run_forward_checked(
    c: &wf::Checked,
    fuel: u32,
    budget: u32,
    start: &[u32],
) -> (Result<Vec<u32>, Stop>, bool) {
    let Some(st) = State::flat(c.module().vars.len(), start) else {
        return (Err(Stop::Check), false);
    };
    let mut burned = false;
    let fwd = run_seen(c, Dir::Forward, fuel, budget, st, |s| {
        if let Ran::Instr(Oriented::Flag {
            op: FlagOp::Burn, ..
        }) = s.ran
        {
            burned = true;
        }
    })
    .map(|s| s.words());
    (fwd, burned)
}

fn check_example_runs(ex: &support::Example) -> usize {
    let m = module_file(&ex.file, &ex.path, &ex.src);
    form_holds(&ex.file, &m);
    let c = wf::check(&m).expect("checked");
    for r in &ex.runs {
        let (fwd, saw_burn) = run_forward_checked(&c, r.fuel, r.budget, &r.start);
        assert_eq!(
            outcome(fwd.clone()),
            r.want,
            "{}: forward from {:?}",
            ex.file,
            r.start
        );
        assert!(
            fwd.is_ok() || !r.horizon,
            "{}: `with horizon` on a run that stops, from {:?}",
            ex.file,
            r.start
        );
        if let Ok(end) = fwd {
            assert_eq!(
                r.horizon, saw_burn,
                "{}: `with horizon` from {:?}",
                ex.file, r.start
            );
            let want = match r.horizon {
                false => Ok(r.start.clone()),
                true => Err(Stop::Horizon),
            };
            let back = run(&c, Dir::Backward, r.fuel, r.budget, &end);
            assert_eq!(back, want, "{}: backward to the start", ex.file);
        }
    }
    ex.runs.len()
}

#[test]
fn every_example_runs_to_its_stated_result_and_back() {
    let mut count = 0;
    for ex in all_examples().into_iter().filter(|ex| !is_heavy_scoped(ex)) {
        count += check_example_runs(&ex);
    }
    assert!(count >= 17, "every example states a result: {count}");
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy scoped example sweep"]
fn heavy_scoped_examples_run_to_their_stated_results_and_back() {
    let mut seen = 0;
    for ex in all_examples().into_iter().filter(is_heavy_scoped) {
        assert!(
            check_example_runs(&ex) > 0,
            "{}: expected run lines",
            ex.file
        );
        seen += 1;
    }
    assert_eq!(seen, HEAVY_SCOPED.len());
}

/// The fibonacci example stops for lack of fuel at fuel 5 (its run line);
/// with fuel 0 even a program that does nothing stops (core.bend `halt`).
#[test]
fn no_fuel_stops_at_once() {
    let m = module("skip", "x\nprocedure main\n  skip\n");
    let c = wf::check(&m).expect("checked");
    for dir in [Dir::Forward, Dir::Backward] {
        assert_eq!(run(&c, dir, 0, 0, &[7]), Err(Stop::Fuel));
        assert_eq!(run(&c, dir, 1, 0, &[7]), Ok(vec![7]));
    }
    // fewer words than variables is a store of the wrong width; words past
    // the variables are the data memory
    assert_eq!(run(&c, Dir::Forward, 1, 0, &[]), Err(Stop::Check));
    assert_eq!(run(&c, Dir::Forward, 1, 0, &[7, 8]), Ok(vec![7, 8]));
    assert!(examples().iter().any(|e| {
        e.runs
            .iter()
            .any(|r| r.want == Outcome::Stop("SFuel".into()))
    }));
}

/// Deep recursion stops for lack of fuel at any fuel: the interpreter's
/// activations are not Rust calls.
#[test]
fn deep_recursion_stops_without_overflow() {
    let m = module(
        "recursion",
        "x\nprocedure p\n  x += 1;\n  call p\nprocedure main\n  call p\n",
    );
    let c = wf::check(&m).expect("checked");
    for dir in [Dir::Forward, Dir::Backward] {
        assert_eq!(run(&c, dir, 200_000, 0, &[0]), Err(Stop::Fuel));
    }
}

#[test]
fn generated_programs_keep_the_laws() {
    let mut stops = [0usize; 7];
    for (i, case) in programs(0x5eed_0113, 400).iter().enumerate() {
        let name = format!("program {i}:\n{}", case.src);
        let m = module(&name, &case.src);
        form_holds(&name, &m);
        let c = wf::check(&m).expect("checked");
        let inv = invert::module(&m);
        let ci = wf::check(&inv).expect("checked");
        for s in [&case.start, &case.other] {
            let (f, b) = (case.fuel, case.budget);
            let fwd = run(&c, Dir::Forward, f, b, s);
            // L1: the inverse after a finished run gives back the start
            if let Ok(end) = &fwd {
                assert_eq!(run(&c, Dir::Backward, f, b, end), Ok(s.clone()), "{name}");
            }
            // the backward run is the forward run of the inverse, both ways
            assert_eq!(
                run(&c, Dir::Backward, f, b, s),
                run(&ci, Dir::Forward, f, b, s),
                "{name}"
            );
            assert_eq!(fwd, run(&ci, Dir::Backward, f, b, s), "{name}");
            if let Err(why) = fwd {
                stops[why as usize] += 1;
            }
        }
    }
    // a checked program never stops on a run-time check (core law L3)
    assert_eq!(stops[Stop::Check as usize], 0);
    assert!(
        stops[Stop::Assert as usize] > 50 && stops[Stop::Fuel as usize] > 50,
        "{stops:?}"
    );
}
