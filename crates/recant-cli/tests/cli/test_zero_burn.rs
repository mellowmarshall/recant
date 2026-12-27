//! `recant test --zero-burn` (#1556) on the real binary: programs and
//! libraries, `--opt`, `--doc`, `--list`, `--fail-fast` and every report format.

use crate::cli_json::{Json, parse};
use crate::junit_xml::parse_junit;
use crate::support::{Ran, Temp, example, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const CLEAN: &str = "// run: [3, 0] -> [3, 3]\na b\n\nprocedure main\n  b += a\n";
const HELPER: &str = "// run: [3, 0] -> [0, 3] with horizon\na b\n\nprocedure drop\n  if a == 0 then\n    skip\n  else\n    b += a;\n    burn a\n  fi b == 0\n\nprocedure main\n  call drop\n";
const LIB_CLEAN: &str = "a b\n\nprocedure step\n  a += b\n";
const LIB_BURN: &str = "a b\n\nprocedure drop\n  if a == 0 then\n    skip\n  else\n    b += a;\n    burn a\n  fi b == 0\n";

const DOC: &str = "//! Doc-tests.\n//!\n//! ```recant\n//! a b\n//! procedure main\n//!   b += a\n//! // run: [3, 0] -> [3, 3]\n//! ```\n//!\n//! ```recant\n//! a b\n//! procedure main\n//!   if a == 0 then skip else b += a; burn a fi b == 0\n//! // run: [3, 0] -> [0, 3] with horizon\n//! ```\n//!\n//! ```recant,no_run\n//! a b\n//! procedure main\n//!   b += a\n//! ```\n//!\n//! ```recant,no_run\n//! a b\n//! procedure main\n//!   if a == 0 then skip else b += a; burn a fi b == 0\n//! ```\n//!\n//! ```recant,ignore\n//! a b\n//! procedure main\n//!   if a == 0 then skip else b += a; burn a fi b == 0\n//! ```\n//!\n//! ```recant,compile_fail\n//! a b\n//! procedure main\n//!   if a == 0 then skip else b += a; burn a fi b == 0\n//! ```\n//!\n//! ```recant,compile_fail\n//! a b\n//! procedure main\n//!   c += a\n//! ```\na b\n\nprocedure main\n  b += a\n";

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

fn errs(f: &Json) -> Vec<&str> {
    f.field("errors")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect()
}

fn sarif_results(r: &Ran) -> Vec<Json> {
    let sr = parse(&r.out);
    assert_eq!(sr.field("version").as_str(), "2.1.0");
    sr.field("runs").as_arr()[0]
        .field("results")
        .as_arr()
        .to_vec()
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
        let s = parse(&json.out);
        let files = s.field("files").as_arr();
        assert_eq!(files.len(), 1);
        assert!(
            s.field("passed").as_bool()
                && files[0].field("kind").as_str() == kind
                && errs(&files[0]).is_empty()
        );
        assert!(sarif_results(&sarif).is_empty());
        let j = parse_junit(&junit.out);
        assert_eq!((j.failures, j.skipped), (0, usize::from(kind == "library")));
        return;
    };
    let rows: Vec<&str> = human.out.lines().collect();
    assert!(rows[0].starts_with(&format!("FAIL {file}")), "{human:?}");
    assert_eq!(rows[1], format!("  {msg}"), "{human:?}");
    let s = parse(&json.out);
    let f = &s.field("files").as_arr()[0];
    assert_eq!(s.field("schema").as_str(), "recant.test.v1");
    assert!(
        !s.field("passed").as_bool()
            && f.field("kind").as_str() == kind
            && !f.field("passed").as_bool()
            && f.field("check_ok").as_bool()
            && errs(f) == [msg]
    );
    let results = sarif_results(&sarif);
    assert_eq!(results.len(), 1);
    let r = &results[0];
    assert_eq!(r.field("level").as_str(), "error");
    assert_eq!(r.field("message").field("text").as_str(), msg);
    let locs = r.field("locations").as_arr();
    assert_eq!(locs.len(), 1);
    assert_eq!(
        locs[0]
            .field("physicalLocation")
            .field("artifactLocation")
            .field("uri")
            .as_str(),
        file
    );
    let j = parse_junit(&junit.out);
    assert_eq!((j.failures, j.skipped), (1, 0));
    assert!(j.cases[0].skipped.is_none());
    assert_eq!(j.cases[0].failure.as_ref().unwrap().0, msg);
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
    let results = sarif_results(&r);
    assert_eq!(results.len(), 1);
    assert_eq!(
        results[0].field("locations").as_arr()[0]
            .field("physicalLocation")
            .field("region")
            .field("startLine")
            .as_i64(),
        9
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
    let s = parse(&r.out);
    assert_eq!(
        (
            s.field("files_total").as_i64(),
            s.field("files_failed").as_i64()
        ),
        (4, 2)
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
        let j = parse_junit(&r.out);
        let names: Vec<&str> = j.cases.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["./a_ok.rc", "./b_burn.rc"]);
    }
    let r = run(d, &["test", "--list", "--zero-burn"], Exit::Ok);
    assert!(
        r.out.contains("./b_burn.rc") && r.out.ends_with("4 files, 5 vectors\n"),
        "{r:?}"
    );
    assert!(!r.out.contains("FAIL") && !r.out.contains("PASS"), "{r:?}");
    let r = run(d, &["test", "--list", "--zero-burn", "--json"], Exit::Ok);
    let s = parse(&r.out);
    assert!(s.field("passed").as_bool() && s.field("files").as_arr().len() == 4);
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
    let s = parse(&r.out);
    let f = &s.field("files").as_arr()[0];
    assert_eq!(f.field("vectors_passed").as_i64(), 2);
    assert_eq!(
        errs(f),
        ["--zero-burn failed: 1 burn/unburn instruction(s) in `main`"]
    );
    let r = recant(&["test", "--opt", "--zero-burn", "--format", "sarif", path]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let results = sarif_results(&r);
    assert_eq!(results.len(), 1);
    assert!(
        results[0]
            .field("message")
            .field("text")
            .as_str()
            .contains("--zero-burn failed")
    );
}

#[test]
fn zero_burn_doc_tests() {
    let dir = suite(&[("doc.rc", DOC)]);
    let d = dir.path();
    let r = run(d, &["test", "--doc", "--json"], Exit::Diagnostics);
    let doc_json = parse(&r.out);
    let got_statuses: Vec<&str> = doc_json
        .field("doctests")
        .as_arr()
        .iter()
        .map(|t| t.field("status").as_str())
        .collect();
    assert_eq!(
        got_statuses,
        [
            "passed", "passed", "passed", "passed", "ignored", "failed", "passed",
        ]
    );
    let r = run(d, &["test", "--doc", "--zero-burn"], Exit::Diagnostics);
    let rows: Vec<&str> = r.out.lines().collect();
    let burn = "  --zero-burn failed: 1 burn/unburn instruction(s) in `main`";
    assert_eq!(
        rows,
        [
            "PASS ./doc.rc:3  module",
            "FAIL ./doc.rc:10  module",
            burn,
            "PASS ./doc.rc:17  module  [no_run]",
            "FAIL ./doc.rc:23  module  [no_run]",
            burn,
            "IGNORED ./doc.rc:29  module  [ignore]",
            "FAIL ./doc.rc:35  module  [compile_fail]",
            "  a compile_fail block checked without error",
            "PASS ./doc.rc:41  module  [compile_fail]",
            "FAIL  1 files, 3/7 doc-tests passed (3 failed, 1 ignored)",
        ],
        "{r:?}"
    );
    let r = run(
        d,
        &["test", "--doc", "--zero-burn", "--json"],
        Exit::Diagnostics,
    );
    let s = parse(&r.out);
    assert!(
        !s.field("passed").as_bool()
            && s.field("doctests_failed").as_i64() == 3
            && s.field("doctests_ignored").as_i64() == 1
    );
    let st: Vec<(Vec<&str>, &str, Option<&str>)> = s
        .field("doctests")
        .as_arr()
        .iter()
        .map(|t| {
            (
                t.field("modifiers")
                    .as_arr()
                    .iter()
                    .map(Json::as_str)
                    .collect(),
                t.field("status").as_str(),
                t.field("reason").as_opt_str(),
            )
        })
        .collect();
    let burn_msg = "--zero-burn failed: 1 burn/unburn instruction(s) in `main`";
    assert_eq!(
        st,
        vec![
            (vec![], "passed", None),
            (vec![], "failed", Some(burn_msg)),
            (vec!["no_run"], "passed", None),
            (vec!["no_run"], "failed", Some(burn_msg)),
            (vec!["ignore"], "ignored", None),
            (
                vec!["compile_fail"],
                "failed",
                Some("a compile_fail block checked without error"),
            ),
            (vec!["compile_fail"], "passed", None),
        ]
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
fn zero_burn_catches_uncalled_parameterized_generic_and_impl_burns() {
    let lib_param = "procedure drop(x, y)\n  if x == 0 then\n    skip\n  else\n    y += x;\n    burn x\n  fi y == 0\n";
    let unused_param = "a b\n\nprocedure drop(x, y)\n  if x == 0 then\n    skip\n  else\n    y += x;\n    burn x\n  fi y == 0\n\nprocedure main\n  b += a\n";
    let called_param = "// run: [3, 0] -> [0, 3] with horizon\na b\n\nprocedure drop(x, y)\n  if x == 0 then\n    skip\n  else\n    y += x;\n    burn x\n  fi y == 0\n\nprocedure main\n  call drop(a, b)\n";
    let ed2027_uncalled = "edition \"2027\"\nstruct Box<const N: u32> { x: u32 }\nb: Box<2>\nimpl Box<2> { fn step(&mut self) { self.x += 1 } }\nimpl Box<4> { fn step(&mut self) { burn self.x } }\nfn wipe<const N: u32>(x: &mut u32) { burn x }\nfn main() { cant b.step() }\n";
    let dir = suite(&[
        ("01_lib_param.rc", lib_param),
        ("02_unused_param.rc", unused_param),
        ("03_called_param.rc", called_param),
        ("04_ed2027_uncalled.rc", ed2027_uncalled),
    ]);
    let d = dir.path();

    let r = run(d, &["test", "--zero-burn", "--json"], Exit::Diagnostics);
    let s = parse(&r.out);
    assert!(!s.field("passed").as_bool() && s.field("files_failed").as_i64() == 4);
    let by: BTreeMap<&str, &Json> = s
        .field("files")
        .as_arr()
        .iter()
        .map(|f| (f.field("path").as_str(), f))
        .collect();
    assert_eq!(by["./01_lib_param.rc"].field("kind").as_str(), "library");
    let drop = "--zero-burn failed: 1 burn/unburn instruction(s) in `drop`";
    assert_eq!(errs(by["./01_lib_param.rc"]), [drop]);
    assert_eq!(errs(by["./02_unused_param.rc"]), [drop]);
    assert_eq!(errs(by["./03_called_param.rc"]), [drop]);
    assert_eq!(
        errs(by["./04_ed2027_uncalled.rc"]),
        ["--zero-burn failed: 2 burn/unburn instruction(s) in `Box::step`, `wipe`"]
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
    let results = sarif_results(&r);
    assert_eq!(
        results[0].field("locations").as_arr()[0]
            .field("physicalLocation")
            .field("region")
            .field("startLine")
            .as_i64(),
        6
    );
    assert!(
        results[0]
            .field("message")
            .field("text")
            .as_str()
            .contains("`drop`")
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
    let j = parse_junit(&r.out);
    assert_eq!((j.failures, j.skipped, j.cases.len()), (1, 0, 1));
    assert!(j.cases[0].failure.is_some() && j.cases[0].skipped.is_none());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn zero_burn_reports_concrete_siblings_and_source_names() {
    let siblings = "edition \"2027\"\nstruct S<const N: u32> { x: u32 }\nb: S<2>\nimpl S<2> { fn step(&mut self) { burn self.x } }\nimpl S<4> { fn step(&mut self) { burn self.x; burn self.x } }\nfn main() { cant b.step() }\n";
    let called = "edition \"2027\"\nstruct S<const N: u32> { x: u32 }\nstruct T<const N: u32> { x: u32 }\nb: S<4>\nt: T<1>\ny: u32\nimpl S<4> { fn step(&mut self) { burn self.x } }\nimpl<const M: u32> T<M> { fn drop<const K: u32>(&mut self) { burn self.x } }\nfn wipe<const N: u32>(x: &mut u32) { burn x }\nfn main() { cant b.step(); cant t.drop::<3>(); cant wipe::<2>(y) }\n";
    let dir = suite(&[("01_siblings.rc", siblings), ("02_called.rc", called)]);
    let d = dir.path();
    let r = run(d, &["test", "--zero-burn", "--json"], Exit::Diagnostics);
    let s = parse(&r.out);
    let by: BTreeMap<&str, &Json> = s
        .field("files")
        .as_arr()
        .iter()
        .map(|f| (f.field("path").as_str(), f))
        .collect();
    assert_eq!(
        errs(by["./01_siblings.rc"]),
        ["--zero-burn failed: 3 burn/unburn instruction(s) in `S::step`"]
    );
    assert_eq!(
        errs(by["./02_called.rc"]),
        ["--zero-burn failed: 3 burn/unburn instruction(s) in `S::step`, `T::drop`, `wipe`"]
    );
    fs::remove_dir_all(d).unwrap();
}
