//! `recant profile --zero-burn` and `recant analyze --zero-burn` (#1732) on
//! the real binary: a program whose R-MIR (after `--opt`, or lifted with
//! `--lift`) holds a burn or unburn is refused before either run, with no
//! output in any format; a clean program prints what it prints without the
//! gate, byte for byte.

use crate::support::{Ran, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};

const CLEAN: &str = "a b\n\nprocedure main\n  b += a\n";

const BURN: &str = "a b\n\nprocedure main\n  b += a;\n  burn a;\n  burn b\n";

const HELPER: &str = "a b\n\nprocedure h\n  burn a\n\nprocedure main\n  b += a;\n  call h\n";

const UNUSED: &str = r#"edition "2027"
y: u32
fn unused() {
    burn y
}
fn main() {
    y += 1
}
"#;

/// Each burning program with its count of burn and unburn instructions.
const BURNING: &[(&str, usize)] = &[("burn.rc", 2), ("helper.rc", 1), ("unused.rc", 1)];

const PROFILE_FORMATS: &[&[&str]] = &[
    &[],
    &["--json"],
    &["--energy"],
    &["--energy", "--json"],
    &["--opt"],
];

const ANALYZE_FORMATS: &[&[&str]] = &[&[], &["--json"], &["--deny-thermodynamic-loss"]];

const POP: &str = "suite::bits::pop";

/// A directory of this test's own (the process id and a `tag` no other test
/// uses name it), removed with all it holds when dropped, also when the test
/// fails.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let name = format!("recant-cli-{}-{tag}", std::process::id());
        let dir = TempDir(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name));
        fs::create_dir_all(&dir.0).unwrap();
        dir
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn suite(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    for (name, src) in [
        ("clean.rc", CLEAN),
        ("burn.rc", BURN),
        ("helper.rc", HELPER),
        ("unused.rc", UNUSED),
    ] {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn ran(dir: &Path, cmd: &str, file: &str, extra: &[&str], code: Exit) -> Ran {
    let mut args = vec![cmd, file];
    args.extend_from_slice(extra);
    let r = recant_in(dir, &args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

fn gated<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    [&["--zero-burn"], extra].concat()
}

fn refused(dir: &Path, cmd: &str, place: &str, extra: &[&str], count: usize) {
    let file = place.split(": ").next().unwrap();
    let r = ran(dir, cmd, file, &gated(extra), Exit::Diagnostics);
    assert!(r.out.is_empty(), "{cmd} {place} {extra:?}: {r:?}");
    let want = format!(
        "recant: error: --zero-burn failed: {place} contains {count} burn/unburn instruction(s)\n"
    );
    assert_eq!(r.err, want, "{cmd} {place} {extra:?}");
}

fn same(dir: &Path, cmd: &str, file: &str, extra: &[&str], code: Exit) {
    let plain = ran(dir, cmd, file, extra, code);
    assert!(!plain.out.is_empty(), "{cmd} {file} {extra:?}: {plain:?}");
    let with = ran(dir, cmd, file, &gated(extra), code);
    assert_eq!(with, plain, "{cmd} {file} {extra:?}");
}

#[test]
fn profile_zero_burn_prints_a_clean_program_unchanged() {
    let dir = suite("profile-zero-burn-clean");
    for extra in PROFILE_FORMATS {
        same(dir.path(), "profile", "clean.rc", extra, Exit::Ok);
    }
}

#[test]
fn analyze_zero_burn_prints_a_clean_program_unchanged() {
    let dir = suite("analyze-zero-burn-clean");
    for extra in ANALYZE_FORMATS {
        same(dir.path(), "analyze", "clean.rc", extra, Exit::Ok);
    }
}

#[test]
fn profile_zero_burn_refuses_a_burn_before_any_run() {
    let dir = suite("profile-zero-burn-refused");
    for (file, count) in BURNING {
        for extra in PROFILE_FORMATS {
            refused(dir.path(), "profile", file, extra, *count);
        }
    }
}

#[test]
fn analyze_zero_burn_refuses_a_burn_before_any_run() {
    let dir = suite("analyze-zero-burn-refused");
    for (file, count) in BURNING {
        for extra in ANALYZE_FORMATS {
            refused(dir.path(), "analyze", file, extra, *count);
        }
    }
}

#[test]
fn profile_and_analyze_without_zero_burn_count_a_burning_program() {
    let dir = suite("profile-analyze-no-gate");
    for cmd in ["profile", "analyze"] {
        for (file, _) in BURNING {
            let r = ran(dir.path(), cmd, file, &[], Exit::Ok);
            assert!(!r.out.is_empty(), "{cmd} {file}: {r:?}");
            assert!(!r.err.contains("--zero-burn"), "{cmd} {file}: {r:?}");
        }
    }
}

/// The lifter emits no burn, so a lifted function always passes the gate:
/// the gate reads the lifted module (also after `--opt`) and changes nothing.
#[test]
fn zero_burn_passes_a_lifted_function_unchanged() {
    let dir = TempDir::new("profile-analyze-zero-burn-lift");
    fs::write(dir.path().join("suite.ll"), crate::profile::suite_ir()).unwrap();
    let lift = ["--lift", POP, "--store", "7"];
    let ops = ["--cmos-ops", "100"];
    let cases: [(&str, &[&str]); 7] = [
        ("profile", &[]),
        ("profile", &["--json"]),
        ("profile", &["--opt"]),
        ("profile", &["--energy", "--cmos-ops", "100"]),
        ("analyze", &ops),
        ("analyze", &["--cmos-ops", "100", "--json"]),
        ("analyze", &["--cmos-ops", "100", "--opt"]),
    ];
    for (cmd, extra) in cases {
        let args = [&lift[..], extra].concat();
        same(dir.path(), cmd, "suite.ll", &args, Exit::Ok);
    }
}

#[test]
fn zero_burn_usage_errors() {
    let dir = suite("profile-analyze-zero-burn-usage");
    for cmd in ["profile", "analyze"] {
        let twice = ran(
            dir.path(),
            cmd,
            "clean.rc",
            &["--zero-burn", "--zero-burn"],
            Exit::Usage,
        );
        assert!(twice.out.is_empty(), "{cmd}: {twice:?}");
        assert!(
            twice.err.contains("`--zero-burn` is given twice"),
            "{cmd}: {twice:?}"
        );
        let valued = ran(
            dir.path(),
            cmd,
            "clean.rc",
            &["--zero-burn=yes"],
            Exit::Usage,
        );
        assert!(valued.out.is_empty(), "{cmd}: {valued:?}");
    }
}

/// The text of `all` from the line `open` up to the line `close`.
fn section<'a>(all: &'a str, open: &str, close: &str) -> &'a str {
    let at = all.find(open).expect(open);
    let len = all[at..].find(close).expect(close);
    &all[at..at + len]
}

#[test]
fn zero_burn_is_in_help_man_and_completions() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    let profile = section(&help.out, "  recant profile FILE", "  recant analyze FILE");
    assert!(profile.contains("[--zero-burn]"), "{profile}");
    let analyze = section(&help.out, "  recant analyze FILE", "  recant diff BASE");
    assert!(analyze.contains("[--zero-burn]"), "{analyze}");
    let notes = section(
        &help.out,
        "\n  profile    run main",
        "\n  diff       compare",
    );
    assert_eq!(notes.matches("--zero-burn").count(), 2, "{notes}");

    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(man.out.contains(".B \\-\\-zero\\-burn"), "{man:?}");
    assert!(man.out.contains("(profile, analyze)"), "{man:?}");

    let bash = recant(&["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let zsh = recant(&["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let fish = recant(&["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    for cmd in ["profile", "analyze"] {
        let part = section(&bash.out, &format!("\n    {cmd})\n"), "\n      ;;\n");
        assert!(part.contains("--zero-burn"), "{cmd}: {part}");
        let part = section(&zsh.out, &format!("\n        {cmd})\n"), "\n          ;;\n");
        assert!(part.contains("'--zero-burn["), "{cmd}: {part}");
        assert!(part.contains("(profile, analyze)"), "{cmd}: {part}");
        let line = format!("-n '__fish_seen_subcommand_from {cmd}' -l zero-burn -d ");
        assert!(fish.out.contains(&line), "{cmd}: {fish:?}");
    }
}
