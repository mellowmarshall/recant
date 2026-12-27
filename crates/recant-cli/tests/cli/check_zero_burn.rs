//! `recant check --zero-burn` (#1560) on the real binary: one R-NRG-003 at
//! each burn or unburn of a program, library, imported helper or unlowered
//! procedure, in every report format, for one file and for a directory.

use crate::cli_json::{Json, parse};
use crate::support::{Ran, Temp, recant_in};
use recant_cli::exit::Exit;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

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

fn run(dir: &Path, args: &[&str], code: Exit) -> Ran {
    let r = recant_in(dir, args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

/// `file` (with `extra` flags) under `--zero-burn` in the human, JSON and
/// SARIF forms: one R-NRG-003 per `(line, procedure)` of `want`.
fn formats(dir: &Path, file: &str, extra: &[&str], want: &[(i64, &str)]) {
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
    let mut want_sorted = want.to_vec();
    want_sorted.sort();
    let json = run(dir, &args(&["--json"]), code);
    let ds = parse(&json.out);
    let mut got: Vec<(i64, &str)> = ds
        .as_arr()
        .iter()
        .map(|d| {
            assert_eq!(d.field("code").as_str(), "R-NRG-003");
            assert_eq!(d.field("severity").as_str(), "error");
            (
                d.field("line").as_i64(),
                d.field("message").as_str().split('`').nth(1).unwrap(),
            )
        })
        .collect();
    got.sort();
    assert_eq!(got, want_sorted, "{json:?}");

    let sarif = run(dir, &args(&["--format", "sarif"]), code);
    let s = parse(&sarif.out);
    assert_eq!(s.field("version").as_str(), "2.1.0");
    let rs = s.field("runs").as_arr()[0].field("results").as_arr();
    let mut sgot: Vec<(i64, &str)> = rs
        .iter()
        .map(|r| {
            assert_eq!(r.field("ruleId").as_str(), "R-NRG-003");
            assert_eq!(r.field("level").as_str(), "error");
            let phys = r.field("locations").as_arr()[0].field("physicalLocation");
            assert_eq!(phys.field("artifactLocation").field("uri").as_str(), file);
            (
                phys.field("region").field("startLine").as_i64(),
                r.field("message")
                    .field("text")
                    .as_str()
                    .split('`')
                    .nth(1)
                    .unwrap(),
            )
        })
        .collect();
    sgot.sort();
    assert_eq!(sgot, want_sorted, "{sarif:?}");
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
    let s = parse(&json.out);
    assert!(
        !s.field("ok").as_bool()
            && s.field("files_checked").as_i64() == 3
            && s.field("files_failed").as_i64() == 2
    );
    let by: BTreeMap<&str, &Json> = s
        .field("files")
        .as_arr()
        .iter()
        .map(|f| (f.field("file").as_str().rsplit('/').next().unwrap(), f))
        .collect();
    assert!(
        by["a_clean.rc"].field("ok").as_bool()
            && by["a_clean.rc"].field("diagnostics").as_arr().is_empty()
    );
    let b_lines: Vec<i64> = by["b_helper.rc"]
        .field("diagnostics")
        .as_arr()
        .iter()
        .map(|d| d.field("line").as_i64())
        .collect();
    assert_eq!(b_lines, [9]);
    let mut c_lines: Vec<i64> = by["c_siblings.rc"]
        .field("diagnostics")
        .as_arr()
        .iter()
        .map(|d| d.field("line").as_i64())
        .collect();
    c_lines.sort();
    assert_eq!(c_lines, [8, 13, 14]);

    let sarif = run(
        d,
        &["check", ".", "--zero-burn", "--format", "sarif"],
        Exit::Diagnostics,
    );
    let s = parse(&sarif.out);
    let rs = s.field("runs").as_arr()[0].field("results").as_arr();
    assert_eq!(rs.len(), 4);
    assert!(rs.iter().all(|r| r.field("ruleId").as_str() == "R-NRG-003"));

    let proved = run(
        d,
        &["check", "b_helper.rc", "--zero-burn", "--prove", "--json"],
        Exit::Diagnostics,
    );
    let s = parse(&proved.out);
    assert!(!s.field("ok").as_bool());
    let codes: Vec<&str> = s
        .field("diagnostics")
        .as_arr()
        .iter()
        .map(|d| d.field("code").as_str())
        .collect();
    assert_eq!(codes, ["R-NRG-003"]);
    fs::remove_dir_all(d).unwrap();
}
