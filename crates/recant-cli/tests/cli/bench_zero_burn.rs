//! `recant bench --zero-burn` (#1717) on the real binary: a clean program is
//! timed in every engine, variant, mode and format, and a program whose R-MIR
//! holds a burn or unburn is refused before any run, report or snapshot.

use crate::support::{Ran, Temp, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const CLEAN: &str = "a b\n\nprocedure main\n  b += a\n";

const BURN: &str = "a b\n\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n";

const HELPER: &str = r#"edition "2027"
y: u32
fn unused() {
    burn y
}
fn main() {
    y += 1
}
"#;

const QUICK: &[&str] = &["--iterations", "1", "--warmup", "0"];

fn suite() -> Temp {
    let dir = Temp::new("bench-zero-burn");
    fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in [
        ("clean.rc", CLEAN),
        ("burn.rc", BURN),
        ("helper.rc", HELPER),
    ] {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn clear(dir: &Temp) {
    fs::remove_dir_all(dir.path()).unwrap();
}

fn bench(dir: &Path, file: &str, extra: &[&str], code: Exit) -> Ran {
    let mut args = vec!["bench", file];
    args.extend_from_slice(QUICK);
    if file != "helper.rc" {
        args.extend_from_slice(&["--store", "3,0"]);
    }
    args.extend_from_slice(extra);
    let r = recant_in(dir, &args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

const MODES: &[&[&str]] = &[
    &[],
    &["--engine", "mir"],
    &["--engine", "emu"],
    &["--engine", "both"],
    &["--opt"],
    &["--compare-opt"],
    &["--round-trip"],
    &["--json"],
    &["--markdown"],
    &[
        "--engine",
        "both",
        "--compare-opt",
        "--round-trip",
        "--json",
    ],
];

#[test]
fn bench_zero_burn_times_a_clean_program_in_every_mode() {
    let dir = suite();
    for mode in MODES {
        let mut args = vec!["--zero-burn"];
        args.extend_from_slice(mode);
        let r = bench(dir.path(), "clean.rc", &args, Exit::Ok);
        assert!(r.err.is_empty(), "{mode:?}: {r:?}");
        let head = match mode {
            m if m.contains(&"--json") => "{\"schema\":\"recant.bench.v1\"",
            m if m.contains(&"--markdown") => "#",
            _ => "recant bench clean.rc",
        };
        assert!(r.out.starts_with(head), "{mode:?}: {r:?}");
        assert!(r.out.to_lowercase().contains("burns"), "{mode:?}: {r:?}");
    }
    clear(&dir);
}

#[test]
fn bench_zero_burn_saves_and_compares_a_clean_baseline() {
    let dir = suite();
    let snap = dir.path().join("snap.json");
    for mode in [&[][..], &["--engine", "both", "--compare-opt"]] {
        let mut args = vec!["--zero-burn", "--save-baseline", "snap.json"];
        args.extend_from_slice(mode);
        bench(dir.path(), "clean.rc", &args, Exit::Ok);
        let saved = fs::read_to_string(&snap).unwrap();
        assert!(
            saved.starts_with("{\"schema\":\"recant.bench.v1\""),
            "{saved}"
        );
        args[1] = "--baseline";
        args.push("--fail-on-regression");
        let r = bench(dir.path(), "clean.rc", &args, Exit::Ok);
        assert!(
            r.out.contains("regression check: passed"),
            "{mode:?}: {r:?}"
        );
        fs::remove_file(&snap).unwrap();
    }
    clear(&dir);
}

#[test]
fn bench_zero_burn_refuses_a_burn_before_any_run_or_snapshot() {
    let dir = suite();
    let snap = dir.path().join("snap.json");
    for file in ["burn.rc", "helper.rc"] {
        for (mode, place) in [
            (&[][..], file.to_string()),
            (&["--opt"], file.to_string()),
            (&["--compare-opt"], format!("{file} (baseline)")),
            (&["--engine", "both", "--round-trip", "--json"], file.into()),
            (&["--engine", "emu", "--markdown"], file.to_string()),
        ] {
            let mut args = vec!["--zero-burn", "--save-baseline", "snap.json"];
            args.extend_from_slice(mode);
            let r = bench(dir.path(), file, &args, Exit::Diagnostics);
            assert!(r.out.is_empty(), "{file} {mode:?}: {r:?}");
            let want =
                format!("error: --zero-burn failed: {place} contains 1 burn/unburn instruction(s)");
            assert!(r.err.contains(&want), "{file} {mode:?}: {r:?}");
            assert!(!snap.exists(), "{file} {mode:?}: a snapshot was written");
        }
    }
    clear(&dir);
}

#[test]
fn bench_zero_burn_refusal_keeps_an_existing_snapshot() {
    let dir = suite();
    let snap = dir.path().join("snap.json");
    bench(
        dir.path(),
        "clean.rc",
        &["--save-baseline", "snap.json"],
        Exit::Ok,
    );
    let before = fs::read_to_string(&snap).unwrap();
    bench(
        dir.path(),
        "burn.rc",
        &["--zero-burn", "--save-baseline", "snap.json"],
        Exit::Diagnostics,
    );
    assert_eq!(fs::read_to_string(&snap).unwrap(), before);
    clear(&dir);
}

#[test]
fn bench_without_zero_burn_times_a_burning_program() {
    let dir = suite();
    for file in ["burn.rc", "helper.rc"] {
        for mode in [&[][..], &["--opt"], &["--compare-opt"], &["--json"]] {
            let r = bench(dir.path(), file, mode, Exit::Ok);
            assert!(r.out.contains("burns"), "{file} {mode:?}: {r:?}");
            assert!(!r.err.contains("--zero-burn"), "{file} {mode:?}: {r:?}");
        }
    }
    let r = bench(dir.path(), "burn.rc", &["--json"], Exit::Ok);
    assert!(r.out.contains("\"burns\":1"), "{r:?}");
    clear(&dir);
}

#[test]
fn bench_zero_burn_usage_errors() {
    let dir = suite();
    let twice = bench(
        dir.path(),
        "clean.rc",
        &["--zero-burn", "--zero-burn"],
        Exit::Usage,
    );
    assert!(twice.out.is_empty(), "{twice:?}");
    assert!(
        twice.err.contains("`--zero-burn` is given twice"),
        "{twice:?}"
    );
    let valued = bench(dir.path(), "clean.rc", &["--zero-burn=yes"], Exit::Usage);
    assert!(valued.out.is_empty(), "{valued:?}");
    clear(&dir);
}

/// The text of `all` from the line `open` up to the line `close`.
fn section<'a>(all: &'a str, open: &str, close: &str) -> &'a str {
    let at = all.find(open).expect(open);
    let len = all[at..].find(close).expect(close);
    &all[at..at + len]
}

#[test]
fn bench_zero_burn_is_in_help_man_and_completions() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    let usage = section(&help.out, "  recant bench FILE.rc", "  recant repl");
    assert!(usage.contains("[--zero-burn]"), "{usage}");

    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(man.out.contains(".B \\-\\-zero\\-burn"), "{man:?}");
    assert!(man.out.contains("(run, fuzz, bench)"), "{man:?}");

    let bash = recant(&["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let part = section(&bash.out, "\n    bench)\n", "\n    repl)\n");
    assert!(part.contains("--zero-burn"), "{part}");

    let zsh = recant(&["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let part = section(&zsh.out, "\n        bench)\n", "\n        repl)\n");
    assert!(part.contains("'--zero-burn["), "{part}");
    assert!(part.contains("(run, fuzz, bench)"), "{part}");

    let fish = recant(&["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    assert!(
        fish.out
            .contains("-n '__fish_seen_subcommand_from bench' -l zero-burn -d "),
        "{fish:?}"
    );
}
