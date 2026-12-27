use crate::cli_json::parse;
use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const CLEAN: &str = "a b\n\nprocedure main\n  b += a\n";

const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";

const CLEAN_DOC: &str = "//! Clean.
//!
//! ```recant
//! a b
//! procedure main
//!   b += a
//! // run: [3, 0] -> [3, 3]
//! ```

a b

/// Main.
procedure main
  b += a
";

const BURN_DOC: &str = "//! Burning.
//!
//! ```recant
//! a b
//! procedure main
//!   if a == 0 then skip else b += a; burn a fi b == 0
//! // run: [3, 0] -> [0, 3] with horizon
//! ```

a b

/// Main.
procedure main
  b += a
";

fn suite() -> Temp {
    let dir = Temp::new("zero-burn-parity");
    fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in [
        ("clean.rc", CLEAN),
        ("burn.rc", BURN),
        ("clean_doc.rc", CLEAN_DOC),
        ("burn_doc.rc", BURN_DOC),
    ] {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn run(dir: &Path, args: &[&str], code: Exit) -> Ran {
    let r = recant_in(dir, args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

const RUN_MODES: &[&[&str]] = &[
    &[],
    &["--opt"],
    &["--backward"],
    &["--round-trip"],
    &["--engine", "both"],
    &["--engine", "emu"],
    &["--trace"],
    &["--named"],
    &["--json"],
    &["--json", "--opt", "--round-trip"],
];

#[test]
fn run_zero_burn_passes_clean_and_refuses_burn_before_execution() {
    let dir = suite();
    for mode in RUN_MODES {
        let mut args = vec!["run", "clean.rc", "--store", "3,0", "--zero-burn"];
        args.extend_from_slice(mode);
        let ok = run(dir.path(), &args, Exit::Ok);
        assert!(!ok.out.is_empty(), "{args:?}: {ok:?}");
        let plain: Vec<&str> = args
            .iter()
            .copied()
            .filter(|a| *a != "--zero-burn")
            .collect();
        assert_eq!(recant_in(dir.path(), &plain).out, ok.out, "{args:?}");
        args[1] = "burn.rc";
        let refused = run(dir.path(), &args, Exit::Diagnostics);
        assert!(refused.out.is_empty(), "{args:?}: {refused:?}");
        assert!(
            refused
                .err
                .contains("--zero-burn failed: burn.rc contains 1 burn/unburn instruction(s)"),
            "{args:?}: {refused:?}"
        );
        args.retain(|a| *a != "--zero-burn");
        assert!(!recant_in(dir.path(), &args).out.is_empty(), "{args:?}");
    }
}

#[test]
fn fuzz_zero_burn_passes_clean_kernel() {
    let dir = suite();
    for extra in [
        &[][..],
        &["--opt"],
        &["--json"],
        &["--named"],
        &["--replay", "3,0"],
    ] {
        let mut args = vec!["fuzz", "clean.rc", "--zero-burn", "--iterations", "8"];
        args.extend_from_slice(extra);
        let r = run(dir.path(), &args, Exit::Ok);
        if extra == ["--json"] {
            let d = parse(&r.out);
            assert!(
                d.field("passed").as_bool()
                    && d.field("zero_burn").as_bool()
                    && d.field("failure").is_null()
            );
        } else {
            assert!(r.out.starts_with("PASS "), "{args:?}: {r:?}");
        }
    }
    let r = run(
        dir.path(),
        &["fuzz", "clean.rc", "--json", "--iterations", "4"],
        Exit::Ok,
    );
    let d = parse(&r.out);
    assert!(d.field("passed").as_bool() && !d.field("zero_burn").as_bool());
}

#[test]
fn fuzz_zero_burn_fails_burning_kernel_before_any_input() {
    let dir = suite();
    let human = run(
        dir.path(),
        &["fuzz", "burn.rc", "--zero-burn"],
        Exit::Diagnostics,
    );
    assert!(human.out.starts_with("FAIL "), "{human:?}");
    assert!(human.out.contains("checked=0"), "{human:?}");
    assert!(
        human
            .out
            .contains("zero_burn: burn.rc contains 1 burn/unburn instruction(s)\n"),
        "{human:?}"
    );
    let replay = human
        .out
        .lines()
        .find_map(|l| l.strip_prefix("replay: "))
        .unwrap();
    assert!(replay.ends_with(" --zero-burn"), "{human:?}");
    let json = run(
        dir.path(),
        &["fuzz", "burn.rc", "--zero-burn", "--json", "--opt"],
        Exit::Diagnostics,
    );
    let d = parse(&json.out);
    let f = d.field("failure");
    assert!(
        !d.field("passed").as_bool()
            && d.field("checked").as_i64() == 0
            && d.field("zero_burn").as_bool()
            && d.field("opt").as_bool()
    );
    assert_eq!(f.field("property").as_str(), "zero_burn");
    assert!(f.field("shrunk_input").as_arr().is_empty() && !f.field("shrunk").as_bool());
    let detail = f.field("detail").as_str();
    let run_line = f.field("run_line").as_str();
    assert!(detail.contains("burn.rc contains 1 burn/unburn instruction(s)"));
    assert!(run_line.contains("--opt --zero-burn") && detail.ends_with(run_line));

    let replayed = run(
        dir.path(),
        &["fuzz", "burn.rc", "--zero-burn", "--replay", "3,0"],
        Exit::Diagnostics,
    );
    assert!(
        replayed
            .out
            .contains("--engine both --max-steps 100000 --zero-burn --replay 3,0\n"),
        "{replayed:?}"
    );
    let words: Vec<&str> = replay.split_whitespace().skip(1).collect();
    let again = run(
        dir.path(),
        &words
            .iter()
            .map(|w| w.trim_matches('\''))
            .collect::<Vec<_>>(),
        Exit::Diagnostics,
    );
    assert_eq!(again.out, human.out);
    run(
        dir.path(),
        &["fuzz", "burn.rc", "--iterations", "4"],
        Exit::Ok,
    );
}

#[test]
fn doc_test_zero_burn_engine_and_opt() {
    let dir = suite();
    for extra in [
        &[][..],
        &["--engine", "both"],
        &["--engine", "emu"],
        &["--opt"],
        &["--engine", "both", "--opt"],
    ] {
        let mut args = vec!["doc", "clean_doc.rc", "--test", "--zero-burn"];
        args.extend_from_slice(extra);
        let r = run(dir.path(), &args, Exit::Ok);
        assert!(
            r.out.contains("1 doc-tests: 1 passed, 0 failed"),
            "{args:?}: {r:?}"
        );
        args[1] = "burn_doc.rc";
        let r = run(dir.path(), &args, Exit::Diagnostics);
        assert!(
            r.out
                .contains("FAILED burn_doc.rc:3 (module): --zero-burn failed"),
            "{args:?}: {r:?}"
        );
        args.push("--json");
        let r = run(dir.path(), &args, Exit::Diagnostics);
        let d = parse(&r.out);
        let t = d.field("doctests");
        assert!(!d.field("passed").as_bool() && t.field("failed").as_i64() == 1);
        assert!(
            t.field("failures").as_arr()[0]
                .field("reason")
                .as_str()
                .starts_with("--zero-burn failed")
        );
        args.retain(|a| *a != "--zero-burn");
        run(dir.path(), &args, Exit::Ok);
    }
    let r = run(
        dir.path(),
        &[
            "doc",
            "burn_doc.rc",
            "--check",
            "--test",
            "--zero-burn",
            "--deny-missing-docs",
            "--json",
        ],
        Exit::Diagnostics,
    );
    let d = parse(&r.out);
    assert!(
        !d.field("passed").as_bool()
            && !d.field("check").is_null()
            && d.field("doctests").field("failed").as_i64() == 1
    );
    let r = run(
        dir.path(),
        &["doc", "clean_doc.rc", "--check", "--test", "--zero-burn"],
        Exit::Ok,
    );
    assert!(r.out.contains("doc check: ok"), "{r:?}");
}

#[test]
fn doc_engine_opt_and_zero_burn_need_test() {
    let dir = suite();
    for (args, msg) in [
        (&["--zero-burn"][..], "`--zero-burn` requires --test"),
        (&["--opt", "--check"], "`--opt` requires --test"),
        (&["--engine", "emu"], "`--engine` requires --test"),
        (&["--engine", "bogus"], "`--engine` requires --test"),
        (
            &["--test", "--engine", "bogus"],
            "unknown engine `bogus`: mir, emu or both",
        ),
    ] {
        let mut all = vec!["doc", "clean_doc.rc"];
        all.extend_from_slice(args);
        let r = run(dir.path(), &all, Exit::Usage);
        assert!(r.out.is_empty() && r.err.contains(msg), "{all:?}: {r:?}");
    }
}
