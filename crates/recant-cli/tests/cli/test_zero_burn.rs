//! `recant test --zero-burn` (#1556) on the real binary: programs and
//! libraries, `--opt`, `--doc`, `--list`, `--fail-fast` and every report format.

use crate::support::{Ran, Temp, example, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

const CLEAN: &str = "// run: [3, 0] -> [3, 3]\na b\n\nprocedure main\n  b += a\n";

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

const LIB_CLEAN: &str = "a b\n\nprocedure step\n  a += b\n";

const LIB_BURN: &str = "a b

procedure drop
  if a == 0 then
    skip
  else
    b += a;
    burn a
  fi b == 0
";

const DOC: &str = "//! Doc-tests.
//!
//! ```recant
//! a b
//! procedure main
//!   b += a
//! // run: [3, 0] -> [3, 3]
//! ```
//!
//! ```recant
//! a b
//! procedure main
//!   if a == 0 then skip else b += a; burn a fi b == 0
//! // run: [3, 0] -> [0, 3] with horizon
//! ```
//!
//! ```recant,no_run
//! a b
//! procedure main
//!   b += a
//! ```
//!
//! ```recant,no_run
//! a b
//! procedure main
//!   if a == 0 then skip else b += a; burn a fi b == 0
//! ```
//!
//! ```recant,ignore
//! a b
//! procedure main
//!   if a == 0 then skip else b += a; burn a fi b == 0
//! ```
//!
//! ```recant,compile_fail
//! a b
//! procedure main
//!   if a == 0 then skip else b += a; burn a fi b == 0
//! ```
//!
//! ```recant,compile_fail
//! a b
//! procedure main
//!   c += a
//! ```
a b

procedure main
  b += a
";

fn python(r: &Ran, assertions: &str) {
    let code = format!(
        "import sys, json\nimport xml.etree.ElementTree as ET\nout = sys.argv[1]\n{assertions}"
    );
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

fn suite(files: &[(&str, &str)]) -> Temp {
    let dir = Temp::new("zero-burn");
    fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in files {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn run(dir: &Path, args: &[&str], code: Exit) -> Ran {
    let r = recant_in(dir, args);
    assert_eq!(r.code, code, "{args:?}: {r:?}");
    r
}

fn formats(dir: &Path, file: &str, kind: &str, refusal: Option<&str>) {
    let code = if refusal.is_some() {
        Exit::Diagnostics
    } else {
        Exit::Ok
    };
    let human = run(dir, &["test", "--zero-burn", file], code);
    let json = run(dir, &["test", "--zero-burn", "--json", file], code);
    let sarif = run(
        dir,
        &["test", "--zero-burn", "--format", "sarif", file],
        code,
    );
    let junit = run(
        dir,
        &["test", "--zero-burn", "--format", "junit", file],
        code,
    );
    let Some(msg) = refusal else {
        assert!(human.out.starts_with(&format!("PASS {file}")), "{human:?}");
        python(
            &json,
            &format!(
                "s = json.loads(out)\nf, = s['files']\nassert s['passed'] and f['kind'] == '{kind}' and f['errors'] == []"
            ),
        );
        python(
            &sarif,
            "s = json.loads(out)\nassert s['version'] == '2.1.0' and s['runs'][0]['results'] == []",
        );
        let skipped = u8::from(kind == "library");
        python(
            &junit,
            &format!(
                "root = ET.fromstring(out.encode())\nassert root.get('failures') == '0' and root.get('skipped') == '{skipped}'"
            ),
        );
        return;
    };
    let rows: Vec<&str> = human.out.lines().collect();
    assert!(rows[0].starts_with(&format!("FAIL {file}")), "{human:?}");
    assert_eq!(rows[1], format!("  {msg}"), "{human:?}");
    python(
        &json,
        &format!(
            "s = json.loads(out)\nf, = s['files']\nassert s['schema'] == 'recant.test.v1' and not s['passed']
assert f['kind'] == '{kind}' and not f['passed'] and f['check_ok'] and f['errors'] == [{msg:?}]"
        ),
    );
    python(
        &sarif,
        &format!(
            "s = json.loads(out)\nassert s['version'] == '2.1.0'\nr, = s['runs'][0]['results']
assert r['level'] == 'error' and r['message']['text'] == {msg:?}
loc, = r['locations']\nassert loc['physicalLocation']['artifactLocation']['uri'] == {file:?}"
        ),
    );
    python(
        &junit,
        &format!(
            "root = ET.fromstring(out.encode())\nassert root.get('failures') == '1' and root.get('skipped') == '0'
case = root.find('testsuite/testcase')\nassert case.find('skipped') is None and case.find('failure').get('message') == {msg:?}"
        ),
    );
}

#[test]
fn zero_burn_passes_clean_and_fails_burning_programs_and_libraries() {
    let burn = example("memory/burn.rc");
    let dir = suite(&[
        ("clean.rc", CLEAN),
        ("lib_clean.rc", LIB_CLEAN),
        ("main_burn.rc", &burn),
        ("helper.rc", HELPER),
        ("lib_burn.rc", LIB_BURN),
    ]);
    let d = dir.path();
    formats(d, "clean.rc", "program", None);
    formats(d, "lib_clean.rc", "library", None);
    let main = "--zero-burn failed: 1 burn/unburn instruction(s) in `main`";
    let drop = "--zero-burn failed: 1 burn/unburn instruction(s) in `drop`";
    formats(d, "main_burn.rc", "program", Some(main));
    formats(d, "helper.rc", "program", Some(drop));
    formats(d, "lib_burn.rc", "library", Some(drop));
    let r = run(
        d,
        &["test", "--zero-burn", "--format", "sarif", "helper.rc"],
        Exit::Diagnostics,
    );
    python(
        &r,
        "r, = json.loads(out)['runs'][0]['results']\nassert r['locations'][0]['physicalLocation']['region']['startLine'] == 9",
    );
    run(
        d,
        &["test", "main_burn.rc", "helper.rc", "lib_burn.rc"],
        Exit::Ok,
    );
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn zero_burn_fail_fast_and_list() {
    let burn = example("memory/burn.rc");
    let dir = suite(&[
        ("a_ok.rc", CLEAN),
        ("b_burn.rc", &burn),
        ("c_burn.rc", HELPER),
        ("d_ok.rc", CLEAN),
    ]);
    let d = dir.path();
    let r = run(d, &["test", "--zero-burn", "--json"], Exit::Diagnostics);
    python(
        &r,
        "s = json.loads(out)\nassert s['files_total'] == 4 and s['files_failed'] == 2",
    );
    for flag in ["--fail-fast", "-x"] {
        let r = run(d, &["test", "--zero-burn", flag], Exit::Diagnostics);
        let rows: Vec<&str> = r.out.lines().filter(|l| !l.starts_with("  ")).collect();
        assert_eq!(rows.len(), 3, "{r:?}");
        assert!(rows[0].starts_with("PASS ./a_ok.rc") && rows[1].starts_with("FAIL ./b_burn.rc"));
        let r = run(
            d,
            &["test", "--zero-burn", flag, "--format", "junit"],
            Exit::Diagnostics,
        );
        python(
            &r,
            "root = ET.fromstring(out.encode())\nassert [c.get('name') for c in root.iter('testcase')] == ['./a_ok.rc', './b_burn.rc']",
        );
    }
    let r = run(d, &["test", "--list", "--zero-burn"], Exit::Ok);
    assert!(
        r.out.contains("./b_burn.rc") && r.out.ends_with("4 files, 5 vectors\n"),
        "{r:?}"
    );
    assert!(!r.out.contains("FAIL") && !r.out.contains("PASS"), "{r:?}");
    let r = run(d, &["test", "--list", "--zero-burn", "--json"], Exit::Ok);
    python(
        &r,
        "s = json.loads(out)\nassert s['passed'] and len(s['files']) == 4",
    );
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn zero_burn_checks_the_optimized_module() {
    let layer = examples_dir().join("linear_layer.rc");
    let r = recant(&["test", "--opt", "--zero-burn", layer.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let file = Temp::with("zero-burn-opt.rc", &example("memory/burn.rc"));
    let path = file.path().to_str().unwrap();
    let r = recant(&["test", "--opt", "--zero-burn", "--json", path]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    python(
        &r,
        "f, = json.loads(out)['files']\nassert f['vectors_passed'] == 2 and f['errors'] == ['--zero-burn failed: 1 burn/unburn instruction(s) in `main`']",
    );
    let r = recant(&["test", "--opt", "--zero-burn", "--format", "sarif", path]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    python(
        &r,
        "r, = json.loads(out)['runs'][0]['results']\nassert '--zero-burn failed' in r['message']['text']",
    );
}

#[test]
fn zero_burn_doc_tests() {
    let dir = suite(&[("doc.rc", DOC)]);
    let d = dir.path();
    let r = run(d, &["test", "--doc", "--json"], Exit::Diagnostics);
    python(
        &r,
        "s = json.loads(out)\nassert [t['status'] for t in s['doctests']] == ['passed', 'passed', 'passed', 'passed', 'ignored', 'failed', 'passed']",
    );
    let r = run(d, &["test", "--doc", "--zero-burn"], Exit::Diagnostics);
    let rows: Vec<&str> = r.out.lines().collect();
    let burn = "  --zero-burn failed: 1 burn/unburn instruction(s) in `main`";
    let want = [
        "PASS ./doc.rc:3  module".to_owned(),
        "FAIL ./doc.rc:10  module".into(),
        burn.into(),
        "PASS ./doc.rc:17  module  [no_run]".into(),
        "FAIL ./doc.rc:23  module  [no_run]".into(),
        burn.into(),
        "IGNORED ./doc.rc:29  module  [ignore]".into(),
        "FAIL ./doc.rc:35  module  [compile_fail]".into(),
        "  a compile_fail block checked without error".into(),
        "PASS ./doc.rc:41  module  [compile_fail]".into(),
        "FAIL  1 files, 3/7 doc-tests passed (3 failed, 1 ignored)".into(),
    ];
    assert_eq!(rows, want, "{r:?}");
    let r = run(
        d,
        &["test", "--doc", "--zero-burn", "--json"],
        Exit::Diagnostics,
    );
    python(
        &r,
        "s = json.loads(out)\nassert not s['passed'] and s['doctests_failed'] == 3 and s['doctests_ignored'] == 1
st = [(t['modifiers'], t['status'], t['reason']) for t in s['doctests']]
burn = '--zero-burn failed: 1 burn/unburn instruction(s) in `main`'
assert st == [([], 'passed', None), ([], 'failed', burn), (['no_run'], 'passed', None), (['no_run'], 'failed', burn),
  (['ignore'], 'ignored', None), (['compile_fail'], 'failed', 'a compile_fail block checked without error'),
  (['compile_fail'], 'passed', None)], st",
    );
    let r = run(
        d,
        &["test", "--doc", "--zero-burn", "-x"],
        Exit::Diagnostics,
    );
    assert!(r.out.contains("1/2 doc-tests passed"), "{r:?}");
    let r = run(d, &["test", "--doc", "--list", "--zero-burn"], Exit::Ok);
    assert!(r.out.ends_with("1 files, 7 doc-tests\n"), "{r:?}");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn zero_burn_help_completions_and_man() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(help.out.contains("[--doc] [--zero-burn]"), "{}", help.out);
    assert!(
        help.out.contains("--zero-burn fails each file"),
        "{}",
        help.out
    );
    for shell in ["bash", "zsh", "fish"] {
        let r = recant(&["completions", shell]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        if shell == "bash" {
            assert!(
                r.out.contains("--json --format --doc --zero-burn\""),
                "{shell}"
            );
        } else {
            assert!(
                r.out
                    .contains("doc-test whose R-MIR burns or unburns (test)"),
                "{shell}"
            );
        }
    }
    let fish = recant(&["completions", "fish"]).out;
    assert!(
        fish.contains("__fish_seen_subcommand_from test' -l zero-burn"),
        "{fish}"
    );
    let man = recant(&["man", "recant"]);
    assert_eq!(man.code, Exit::Ok, "{man:?}");
    assert!(man.out.contains(".B \\-\\-zero\\-burn\n"), "{}", man.out);
    assert!(
        man.out
            .contains("doc\\-test whose R\\-MIR burns or unburns (test)"),
        "{}",
        man.out
    );
}

#[test]
fn zero_burn_catches_uncalled_parameterized_generic_and_impl_burns() {
    let lib_param = "procedure drop(x, y)
  if x == 0 then
    skip
  else
    y += x;
    burn x
  fi y == 0
";
    let unused_param = "a b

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
    let called_param = "// run: [3, 0] -> [0, 3] with horizon
a b

procedure drop(x, y)
  if x == 0 then
    skip
  else
    y += x;
    burn x
  fi y == 0

procedure main
  call drop(a, b)
";
    let ed2027_uncalled = r#"edition "2027"
struct Box<const N: u32> {
    x: u32,
}
b: Box<2>
impl Box<2> {
    fn step(&mut self) {
        self.x += 1
    }
}
impl Box<4> {
    fn step(&mut self) {
        burn self.x
    }
}
fn wipe<const N: u32>(x: &mut u32) {
    burn x
}
fn main() {
    cant b.step()
}
"#;
    let dir = suite(&[
        ("01_lib_param.rc", lib_param),
        ("02_unused_param.rc", unused_param),
        ("03_called_param.rc", called_param),
        ("04_ed2027_uncalled.rc", ed2027_uncalled),
    ]);
    let d = dir.path();

    let r = run(d, &["test", "--zero-burn", "--json"], Exit::Diagnostics);
    python(
        &r,
        "s = json.loads(out)
assert not s['passed'] and s['files_failed'] == 4
by = {f['path']: f for f in s['files']}
assert by['./01_lib_param.rc']['kind'] == 'library'
assert by['./01_lib_param.rc']['errors'] == ['--zero-burn failed: 1 burn/unburn instruction(s) in `drop`']
assert by['./02_unused_param.rc']['errors'] == ['--zero-burn failed: 1 burn/unburn instruction(s) in `drop`']
assert by['./03_called_param.rc']['errors'] == ['--zero-burn failed: 1 burn/unburn instruction(s) in `drop`']
assert by['./04_ed2027_uncalled.rc']['errors'] == ['--zero-burn failed: 2 burn/unburn instruction(s) in `Box::step`, `wipe`']",
    );

    let r = run(
        d,
        &[
            "test",
            "--zero-burn",
            "--format",
            "sarif",
            "01_lib_param.rc",
        ],
        Exit::Diagnostics,
    );
    python(
        &r,
        "res, = json.loads(out)['runs'][0]['results']
assert res['locations'][0]['physicalLocation']['region']['startLine'] == 6, res
assert '`drop`' in res['message']['text'], res",
    );

    let r = run(
        d,
        &[
            "test",
            "--zero-burn",
            "--format",
            "junit",
            "01_lib_param.rc",
        ],
        Exit::Diagnostics,
    );
    python(
        &r,
        "root = ET.fromstring(out.encode())
assert root.get('failures') == '1' and root.get('skipped') == '0'
tc, = list(root.iter('testcase'))
assert tc.find('failure') is not None and tc.find('skipped') is None",
    );
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn zero_burn_reports_concrete_siblings_and_source_names() {
    let siblings = r#"edition "2027"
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
    let called = r#"edition "2027"
struct S<const N: u32> {
    x: u32,
}
struct T<const N: u32> {
    x: u32,
}
b: S<4>
t: T<1>
y: u32
impl S<4> {
    fn step(&mut self) {
        burn self.x
    }
}
impl<const M: u32> T<M> {
    fn drop<const K: u32>(&mut self) {
        burn self.x
    }
}
fn wipe<const N: u32>(x: &mut u32) {
    burn x
}
fn main() {
    cant b.step();
    cant t.drop::<3>();
    cant wipe::<2>(y)
}
"#;
    let dir = suite(&[("01_siblings.rc", siblings), ("02_called.rc", called)]);
    let d = dir.path();
    let r = run(d, &["test", "--zero-burn", "--json"], Exit::Diagnostics);
    python(
        &r,
        "s = json.loads(out)
by = {f['path']: f for f in s['files']}
assert by['./01_siblings.rc']['errors'] == ['--zero-burn failed: 3 burn/unburn instruction(s) in `S::step`']
assert by['./02_called.rc']['errors'] == ['--zero-burn failed: 3 burn/unburn instruction(s) in `S::step`, `T::drop`, `wipe`']",
    );
    fs::remove_dir_all(d).unwrap();
}
