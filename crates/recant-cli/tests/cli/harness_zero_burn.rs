//! `recant harness --zero-burn` (#1738) on the real binary: a clean
//! candidate is accepted, with the gate's row and its `zero_burn` object;
//! without the flag the verdict holds neither; a candidate that burns in
//! `main`, or in a helper or an `impl` method that nothing calls, is
//! refused by `zero_burn` though its budgets pass, alongside each other
//! refusing gate; a candidate with diagnostics is `"zero_burn":null`; and
//! the flag is in the help, the manual and the completions.

use crate::support::{Ran, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::PathBuf;

const CLEAN: &str = "a b\n\nprocedure main\n  b += a\n";

const CLEAN_VECTORS: &str = "// run: [3, 0] -> [3, 3]\n";

const WRONG_VECTORS: &str = "// run: [3, 0] -> [3, 4]\n";

const BURN: &str = "a b\n\nprocedure main\n  b += a;\n  burn a\n";

const BURN_VECTORS: &str = "// run: [3, 0] -> [0, 3] with horizon\n";

const HELPER: &str = r#"edition "2027"
y: u32
fn unused() {
    burn y
}
fn main() {
    y += 1
}
"#;

const METHOD: &str = r#"edition "2027"
struct S {
    x: u32,
}
y: u32
impl S {
    fn step(&mut self) {
        burn self.x
    }
}
fn main() {
    y += 1
}
"#;

const COUNTER_VECTORS: &str = "// run: [0] -> [1]\n";

const BROKEN: &str = "a b\n\nprocedure main\n  b += \n";

/// A directory of this test's own (the process id and a `tag` no other test
/// uses name it), removed with all it holds when dropped, also when the test
/// fails.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let name = format!("recant-cli-{}-harness-zero-burn-{tag}", std::process::id());
        let dir = TempDir(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name));
        fs::create_dir_all(&dir.0).unwrap();
        dir
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A task: the candidate `src`, the task's `vectors`, and a budget file
/// that names the candidate's `main` and lets it erase.
fn task(tag: &str, src: &str, vectors: &str) -> TempDir {
    let dir = TempDir::new(tag);
    let candidate = dir.file("candidate.rc");
    fs::write(&candidate, src).unwrap();
    fs::write(dir.file("VECTORS.txt"), vectors).unwrap();
    let (id, _) = recant_cli::energy_budget::locate(&candidate);
    let budgets = format!("{id} main erased_bits<=999\n");
    fs::write(dir.file("BUDGETS.txt"), budgets).unwrap();
    dir
}

fn harness(dir: &TempDir, extra: &[&str], code: Exit) -> Ran {
    let (candidate, vectors, budgets) = (
        dir.file("candidate.rc"),
        dir.file("VECTORS.txt"),
        dir.file("BUDGETS.txt"),
    );
    let mut args = vec![
        "harness",
        candidate.as_str(),
        "--vectors",
        vectors.as_str(),
        "--budgets",
        budgets.as_str(),
    ];
    args.extend_from_slice(extra);
    let r = recant(&args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

fn gates(json: &str) -> Vec<&str> {
    let list = &json[json.find("\"rejections\":[").expect("rejections")..];
    (list.split("{\"gate\":\"").skip(1))
        .map(|g| &g[..g.find('"').expect("gate")])
        .collect()
}

/// The text of `all` from the line `open` up to the line `close`.
fn section<'a>(all: &'a str, open: &str, close: &str) -> &'a str {
    let at = all.find(open).expect(open);
    let len = all[at..].find(close).expect(close);
    &all[at..at + len]
}

/// `--zero-burn` refuses the candidate `src` for `burns` instructions in
/// `procedure`, and for nothing else: its vectors and budgets pass.
fn refused_only_by_zero_burn(tag: &str, src: &str, vectors: &str, burns: usize, procedure: &str) {
    let dir = task(tag, src, vectors);
    let plain = harness(&dir, &["--json"], Exit::Ok);
    assert!(plain.out.starts_with("{\"ok\":true,"), "{}", plain.out);

    let r = harness(&dir, &["--zero-burn", "--json"], Exit::Diagnostics);
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let object = format!(
        ",\"zero_burn\":{{\"ok\":false,\"burns\":{burns},\"procedures\":[\"{procedure}\"]}},\"rejections\":["
    );
    assert!(r.out.contains(&object), "{}", r.out);
    assert_eq!(gates(&r.out), ["zero_burn"], "{}", r.out);
    let why = format!("{burns} burn/unburn instruction(s) in `{procedure}`");
    let reason = format!("{{\"gate\":\"zero_burn\",\"reason\":\"{why}\"}}");
    assert!(r.out.contains(&reason), "{}", r.out);

    let h = harness(&dir, &["--zero-burn"], Exit::Diagnostics);
    let row = format!("  zero_burn  FAIL  {why}\n");
    assert!(h.out.contains(&row), "{}", h.out);
    let line = format!("  rejected by zero_burn: {why}\n");
    assert!(h.out.contains(&line), "{}", h.out);
    assert!(h.out.contains(": REJECTED (laws checked: "), "{}", h.out);
}

#[test]
fn harness_zero_burn_accepts_a_clean_candidate() {
    let dir = task("clean", CLEAN, CLEAN_VECTORS);
    let r = harness(&dir, &["--zero-burn", "--json"], Exit::Ok);
    assert!(r.out.starts_with("{\"ok\":true,"), "{}", r.out);
    let tail = ",\"zero_burn\":{\"ok\":true,\"burns\":0,\"procedures\":[]},\"rejections\":[]}\n";
    assert!(r.out.ends_with(tail), "{}", r.out);

    let h = harness(&dir, &["--zero-burn"], Exit::Ok);
    let row = "  zero_burn  pass  0 burn/unburn instructions\n";
    assert!(h.out.contains(row), "{}", h.out);
    assert!(h.out.contains(": ACCEPTED (laws checked: "), "{}", h.out);
}

#[test]
fn harness_without_zero_burn_prints_no_zero_burn() {
    for (tag, src, vectors) in [
        ("plain-clean", CLEAN, CLEAN_VECTORS),
        ("plain-burn", BURN, BURN_VECTORS),
    ] {
        let dir = task(tag, src, vectors);
        let r = harness(&dir, &["--json"], Exit::Ok);
        assert!(!r.out.contains("zero_burn"), "{tag}: {}", r.out);
        assert!(r.out.ends_with(",\"rejections\":[]}\n"), "{tag}: {}", r.out);
        let h = harness(&dir, &[], Exit::Ok);
        assert!(!h.out.contains("zero_burn"), "{tag}: {}", h.out);
        assert!(h.out.contains("  budgets    pass  "), "{tag}: {}", h.out);
    }
}

#[test]
fn harness_zero_burn_adds_only_its_field_to_a_clean_verdict() {
    let dir = task("same", CLEAN, CLEAN_VECTORS);
    let plain = harness(&dir, &["--json"], Exit::Ok);
    let with = harness(&dir, &["--zero-burn", "--json"], Exit::Ok);
    let field = ",\"zero_burn\":{\"ok\":true,\"burns\":0,\"procedures\":[]}";
    assert_eq!(with.out.replace(field, ""), plain.out);

    let plain = harness(&dir, &[], Exit::Ok);
    let with = harness(&dir, &["--zero-burn"], Exit::Ok);
    let row = "  zero_burn  pass  0 burn/unburn instructions\n";
    assert_eq!(with.out.replace(row, ""), plain.out);
}

#[test]
fn harness_zero_burn_refuses_a_burn_in_main_that_its_budget_allows() {
    refused_only_by_zero_burn("main", BURN, BURN_VECTORS, 1, "main");
}

#[test]
fn harness_zero_burn_refuses_a_burn_in_an_uncalled_helper() {
    refused_only_by_zero_burn("helper", HELPER, COUNTER_VECTORS, 1, "unused");
}

#[test]
fn harness_zero_burn_refuses_a_burn_in_an_uncalled_impl_method() {
    refused_only_by_zero_burn("method", METHOD, COUNTER_VECTORS, 1, "S::step");
}

#[test]
fn harness_zero_burn_names_every_refusing_gate() {
    let dir = task("both", BURN, WRONG_VECTORS);
    let r = harness(&dir, &["--zero-burn", "--json"], Exit::Diagnostics);
    assert_eq!(gates(&r.out), ["vectors", "zero_burn"], "{}", r.out);
    let object = ",\"zero_burn\":{\"ok\":false,\"burns\":1,\"procedures\":[\"main\"]},";
    assert!(r.out.contains(object), "{}", r.out);

    let h = harness(&dir, &["--zero-burn"], Exit::Diagnostics);
    assert!(h.out.contains("  vectors    FAIL  "), "{}", h.out);
    assert!(h.out.contains("  zero_burn  FAIL  "), "{}", h.out);
    assert!(h.out.contains("  rejected by vectors: "), "{}", h.out);
    assert!(h.out.contains("  rejected by zero_burn: "), "{}", h.out);
}

#[test]
fn harness_zero_burn_does_not_run_on_a_candidate_with_diagnostics() {
    let dir = task("broken", BROKEN, CLEAN_VECTORS);
    let r = harness(&dir, &["--zero-burn", "--json"], Exit::Diagnostics);
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    for want in [
        "\"vectors\":null,",
        "\"budgets\":null,\"zero_burn\":null,\"rejections\":[{\"gate\":\"static\",",
    ] {
        assert!(r.out.contains(want), "{want}: {}", r.out);
    }
    assert_eq!(gates(&r.out), ["static"], "{}", r.out);

    let h = harness(&dir, &["--zero-burn"], Exit::Diagnostics);
    assert!(h.out.contains("  zero_burn  skip  not run\n"), "{}", h.out);
}

#[test]
fn harness_zero_burn_twice_is_a_usage_error() {
    let dir = task("twice", CLEAN, CLEAN_VECTORS);
    let r = harness(&dir, &["--zero-burn", "--zero-burn"], Exit::Usage);
    assert!(r.out.is_empty(), "{r:?}");
    assert!(r.err.contains("--zero-burn"), "{r:?}");
}

#[test]
fn harness_zero_burn_is_in_help_man_and_completions() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    let usage = section(&help.out, "  recant harness CANDIDATE.rc", "  recant laws");
    assert!(
        usage.contains("[--prove] [--json] [--zero-burn]"),
        "{usage}"
    );
    let note = section(
        &help.out,
        "\n  harness    accept",
        "\n  --vectors V harness",
    );
    assert!(note.contains("--zero-burn also refuses"), "{note}");

    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    let text = man.out.replace("\\-", "-");
    assert!(text.contains(".B --zero-burn"), "{man:?}");
    assert!(text.contains("holds one (harness)"), "{man:?}");

    let bash = recant(&["completions", "bash"]);
    assert_eq!(bash.code, Exit::Ok, "{bash:?}");
    let part = section(&bash.out, "\n    harness)\n", "\n      ;;\n");
    assert!(part.contains("--prove --json --zero-burn"), "{part}");

    let zsh = recant(&["completions", "zsh"]);
    assert_eq!(zsh.code, Exit::Ok, "{zsh:?}");
    let part = section(&zsh.out, "\n        harness)\n", "\n          ;;\n");
    assert!(part.contains("'--zero-burn["), "{part}");
    assert!(part.contains("holds one (harness)"), "{part}");

    let fish = recant(&["completions", "fish"]);
    assert_eq!(fish.code, Exit::Ok, "{fish:?}");
    let line = "-n '__fish_seen_subcommand_from harness' -l zero-burn -d ";
    assert!(fish.out.contains(line), "{fish:?}");
}
