use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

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

fn python(r: &Ran, assertions: &str) {
    let code = format!("import sys, json\nd = json.loads(sys.argv[1])\n{assertions}");
    let output = Command::new("python3")
        .args(["-I", "-c", &code, &r.out])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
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
            python(
                &r,
                "assert d['passed'] and d['zero_burn'] is True and d['failure'] is None, d",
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
    python(&r, "assert d['passed'] and d['zero_burn'] is False, d");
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
    python(
        &json,
        "f = d['failure']\n\
         assert d['passed'] is False and d['checked'] == 0 and d['zero_burn'] is True and d['opt'] is True, d\n\
         assert f['property'] == 'zero_burn' and f['shrunk_input'] == [] and f['shrunk'] is False, d\n\
         assert 'burn.rc contains 1 burn/unburn instruction(s)' in f['detail'], d\n\
         assert '--opt --zero-burn' in f['run_line'] and f['detail'].endswith(f['run_line']), d",
    );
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
        python(
            &r,
            "t = d['doctests']\n\
             assert d['passed'] is False and t['failed'] == 1, d\n\
             assert t['failures'][0]['reason'].startswith('--zero-burn failed'), d",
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
    python(
        &r,
        "assert d['passed'] is False and d['check'] is not None and d['doctests']['failed'] == 1, d",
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

#[test]
fn zero_burn_parity_flags_in_help_and_completions() {
    let dir = suite();
    let help = run(dir.path(), &["--help"], Exit::Ok);
    for needle in [
        "[--named] [--zero-burn]",
        "[--max-attempts N] [--named] [--json] [--zero-burn]",
        "[--test [--engine mir|emu|both] [--opt] [--zero-burn]]",
    ] {
        assert!(help.out.contains(needle), "{needle}");
    }
    let bash = run(dir.path(), &["completions", "bash"], Exit::Ok);
    for cmd in ["run", "fuzz", "doc"] {
        let (_, rest) = bash.out.split_once(&format!("\n    {cmd})\n")).unwrap();
        let (section, _) = rest.split_once("\n      ;;").unwrap();
        assert!(section.contains(" --zero-burn"), "{cmd}: {section}");
    }
    let section = bash.out.split_once("\n    doc)\n").unwrap().1;
    assert!(section.contains("mir emu both"), "{section}");
}
