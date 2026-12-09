//! `recant check --zero-burn` (#1560) on the real binary: one R-NRG-003 at
//! each burn or unburn of a program, library, imported helper or unlowered
//! procedure, in every report format, for one file and for a directory.

use crate::support::{Ran, Temp, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

const CLEAN: &str = "// run: [3, 0] -> [3, 3]\na b\n\nprocedure main\n  b += a\n";

const LIB_CLEAN: &str = "a b\n\nprocedure step\n  a += b\n";

const MAIN_BURN: &str = "// run: [3, 0] -> [0, 3] with horizon
a b

procedure main
  if a == 0 then skip else b += a; burn a fi b == 0
";

const HELPER: &str = "// run: [3, 0] -> [0, 3] with horizon
a b

procedure drop
  if a == 0 then
    skip
  else
    b += a;
    burn a
  fi b == 0

procedure main
  call drop
";

const PARAM: &str = "procedure drop(x, y)
  if x == 0 then
    skip
  else
    y += x;
    burn x
  fi y == 0
";

const IMPORTER: &str = "// run: [3, 0] -> [0, 3] with horizon
import \"param.rc\" as h
a b

procedure main
  call h::drop(a, b)
";

const LIB_BURN: &str = "a b

procedure drop
  if a == 0 then
    skip
  else
    b += a;
    burn a
  fi b == 0
";

const UNUSED_PARAM: &str = "a b

procedure drop(x, y)
  if x == 0 then
    skip
  else
    y += x;
    burn x
  fi y == 0

procedure main
  b += a
";

const GENERIC: &str = r#"edition "2027"
y: u32
fn wipe<const N: u32>(x: &mut u32) {
    burn x
}
fn main() {
    y += 1
}
"#;

const IMPL: &str = r#"edition "2027"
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

const SIBLINGS: &str = r#"edition "2027"
struct S<const N: u32> {
    x: u32,
}
b: S<2>
impl S<2> {
    fn step(&mut self) {
        burn self.x
    }
}
impl S<4> {
    fn step(&mut self) {
        burn self.x;
        burn self.x
    }
}
fn main() {
    cant b.step()
}
"#;

fn python(r: &Ran, assertions: &str) {
    let code = format!("import sys, json\nout = sys.argv[1]\n{assertions}");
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

fn run(dir: &Path, args: &[&str], code: Exit) -> Ran {
    let r = recant_in(dir, args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

/// `file` (with `extra` flags) under `--zero-burn` in the human, JSON and
/// SARIF forms: one R-NRG-003 per `(line, procedure)` of `want`.
fn formats(dir: &Path, file: &str, extra: &[&str], want: &[(u32, &str)]) {
    let code = [Exit::Ok, Exit::Diagnostics][usize::from(!want.is_empty())];
    let args = |more: &[&'static str]| {
        let mut a = vec!["check", "--zero-burn", file];
        a.extend_from_slice(extra);
        a.extend_from_slice(more);
        a
    };
    let human = run(dir, &args(&[]), code);
    let text = format!("{}{}", human.out, human.err);
    assert_eq!(text.matches("R-NRG-003").count(), want.len(), "{text}");
    for (line, proc) in want {
        let row = format!("{file}:{line}:");
        let msg = format!(
            "R-NRG-003 over-budget: `{proc}` contains a burn/unburn instruction (--zero-burn)"
        );
        assert!(
            text.lines()
                .any(|l| l.starts_with(&row) && l.contains(&msg)),
            "{row} {msg}: {text}"
        );
    }
    let pairs: Vec<String> = want.iter().map(|(l, p)| format!("({l}, {p:?})")).collect();
    let pairs = pairs.join(", ");
    let json = run(dir, &args(&["--json"]), code);
    python(
        &json,
        &format!(
            "ds = json.loads(out)
got = sorted((d['line'], d['message'].split('`')[1]) for d in ds)
assert got == sorted([{pairs}]), got
assert all(d['code'] == 'R-NRG-003' and d['severity'] == 'error' for d in ds)"
        ),
    );
    let sarif = run(dir, &args(&["--format", "sarif"]), code);
    python(
        &sarif,
        &format!(
            "s = json.loads(out)
assert s['version'] == '2.1.0'
rs = s['runs'][0]['results']
got = sorted((r['locations'][0]['physicalLocation']['region']['startLine'], r['message']['text'].split('`')[1]) for r in rs)
assert got == sorted([{pairs}]), got
assert all(r['ruleId'] == 'R-NRG-003' and r['level'] == 'error' for r in rs)
assert all(r['locations'][0]['physicalLocation']['artifactLocation']['uri'] == {file:?} for r in rs)"
        ),
    );
}

fn suite(files: &[(&str, &str)]) -> Temp {
    let dir = Temp::new("check-zero-burn");
    fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in files {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

#[test]
fn check_zero_burn_single_files() {
    let dir = suite(&[
        ("clean.rc", CLEAN),
        ("lib_clean.rc", LIB_CLEAN),
        ("main_burn.rc", MAIN_BURN),
        ("helper.rc", HELPER),
        ("param.rc", PARAM),
        ("importer.rc", IMPORTER),
        ("lib_burn.rc", LIB_BURN),
        ("unused_param.rc", UNUSED_PARAM),
        ("generic.rc", GENERIC),
        ("impl.rc", IMPL),
        ("siblings.rc", SIBLINGS),
    ]);
    let d = dir.path();
    run(d, &["check", "clean.rc", "main_burn.rc"], Exit::Ok);
    formats(d, "clean.rc", &[], &[]);
    formats(d, "lib_clean.rc", &["--library"], &[]);
    formats(d, "main_burn.rc", &[], &[(5, "main")]);
    formats(d, "helper.rc", &[], &[(9, "drop")]);
    formats(d, "importer.rc", &[], &[(2, "h::drop")]);
    formats(d, "unused_param.rc", &[], &[(8, "drop")]);
    formats(d, "generic.rc", &[], &[(4, "wipe")]);
    formats(d, "impl.rc", &[], &[(8, "S::step")]);
    formats(
        d,
        "siblings.rc",
        &[],
        &[(8, "S::step"), (13, "S::step"), (14, "S::step")],
    );
    formats(d, "lib_burn.rc", &["--library"], &[(8, "drop")]);
    formats(d, "param.rc", &["--library"], &[(6, "drop")]);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn check_zero_burn_directory() {
    let dir = suite(&[
        ("a_clean.rc", CLEAN),
        ("b_helper.rc", HELPER),
        ("c_siblings.rc", SIBLINGS),
    ]);
    let d = dir.path();
    let human = run(d, &["check", ".", "--zero-burn"], Exit::Diagnostics);
    assert!(
        human.out.contains("Checked 3 files: 1 ok, 2 failed"),
        "{human:?}"
    );
    assert_eq!(human.err.matches("R-NRG-003").count(), 4, "{human:?}");
    run(d, &["check", "."], Exit::Ok);
    let fast = run(
        d,
        &["check", ".", "--zero-burn", "--fail-fast"],
        Exit::Diagnostics,
    );
    assert!(
        fast.out
            .contains("Checked 2 files: 1 ok, 1 failed (1 skipped)"),
        "{fast:?}"
    );
    let json = run(
        d,
        &["check", ".", "--zero-burn", "--json"],
        Exit::Diagnostics,
    );
    python(
        &json,
        "s = json.loads(out)
assert not s['ok'] and s['files_checked'] == 3 and s['files_failed'] == 2
by = {f['file'].split('/')[-1]: f for f in s['files']}
assert by['a_clean.rc']['ok'] and by['a_clean.rc']['diagnostics'] == []
assert [d['line'] for d in by['b_helper.rc']['diagnostics']] == [9]
assert sorted(d['line'] for d in by['c_siblings.rc']['diagnostics']) == [8, 13, 14]",
    );
    let sarif = run(
        d,
        &["check", ".", "--zero-burn", "--format", "sarif"],
        Exit::Diagnostics,
    );
    python(
        &sarif,
        "rs = json.loads(out)['runs'][0]['results']
assert len(rs) == 4 and all(r['ruleId'] == 'R-NRG-003' for r in rs)",
    );
    let proved = run(
        d,
        &["check", "b_helper.rc", "--zero-burn", "--prove", "--json"],
        Exit::Diagnostics,
    );
    python(
        &proved,
        "s = json.loads(out)
assert not s['ok'] and [d['code'] for d in s['diagnostics']] == ['R-NRG-003']",
    );
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn check_zero_burn_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(
        help.out.contains("[--fail-fast] [--zero-burn]"),
        "{}",
        help.out
    );
    assert!(
        help.out
            .contains("--zero-burn refuses each burn or unburn (R-NRG-003).")
    );
    let bash = recant(&["completions", "bash"]).out;
    assert!(
        bash.contains("--library --fail-fast --zero-burn\""),
        "{bash}"
    );
    for shell in ["zsh", "fish"] {
        let r = recant(&["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(
            r.out.contains("burn or unburn as R-NRG-003 (check)"),
            "{shell}"
        );
    }
    let fish = recant(&["completions", "fish"]).out;
    assert!(
        fish.contains("__fish_seen_subcommand_from check' -l zero-burn"),
        "{fish}"
    );
    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(
        man.out.contains("burn or unburn as R\\-NRG\\-003 (check)"),
        "{}",
        man.out
    );
}
