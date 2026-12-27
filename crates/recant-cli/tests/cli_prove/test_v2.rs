//! `recant test` v2 on the real binary: `--opt` differential runs, `--list`
//! discovery, `--format junit` and `--fail-fast` / `-x`.

use crate::cli_json::{Json, parse};
use crate::junit_xml::parse_junit;
use crate::support::{Ran, Temp, example, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}

fn suite(files: &[(&str, String)]) -> Temp {
    let dir = Temp::new("suite");
    fs::create_dir_all(dir.path()).unwrap();
    for (name, src) in files {
        fs::write(dir.path().join(name), src).unwrap();
    }
    dir
}

fn library() -> String {
    example("chacha_quarter_round.rc")
        .lines()
        .filter(|l| !l.starts_with("// run:"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("procedure main", "procedure quarter_round")
}

fn failing() -> String {
    example("memory/burn.rc").replace("-> [0, 3]", "-> [0, 4]")
}

fn errs(file: &Json) -> Vec<&str> {
    file.field("errors")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect()
}

#[test]
fn opt_verifies_forward_backward_io_and_fuel_on_every_engine() {
    let dir = examples_dir();
    let stream = dir.join("../io/stream.rc");
    let files = [
        dir.join("memory/burn.rc"),
        dir.join("sum_loop.rc"),
        dir.join("chacha_quarter_round.rc"),
        stream,
    ];
    let vectors: i64 = files
        .iter()
        .map(|f| {
            fs::read_to_string(f)
                .unwrap()
                .lines()
                .filter(|l| l.starts_with("// run:"))
                .count() as i64
        })
        .sum();
    for engine in ["mir", "emu", "both"] {
        let mut args = vec!["test", "--opt", "--engine", engine, "--json"];
        args.extend(files.iter().map(|f| path(f)));
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let s = parse(&r.out);
        assert!(s.field("passed").as_bool());
        assert_eq!(s.field("schema").as_str(), "recant.test.v1");
        assert_eq!(s.field("engine").as_str(), engine);
        assert_eq!(s.field("files_total").as_i64(), 4);
        assert_eq!(s.field("vectors_total").as_i64(), vectors);
        assert_eq!(s.field("vectors_passed").as_i64(), vectors);
    }
}

#[test]
fn opt_reports_baseline_and_optimized_mismatches_once_per_vector() {
    let bad = Temp::with("opt-bad.rc", &failing());
    let r = recant(&[
        "test",
        path(bad.path()),
        "--opt",
        "--engine",
        "both",
        "--json",
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let s = parse(&r.out);
    assert_eq!(s.field("vectors_total").as_i64(), 2);
    assert_eq!(s.field("vectors_failed").as_i64(), 1);
    let errors = errs(&s.field("files").as_arr()[0]);
    for engine in ["mir", "emu", "mir-opt", "emu-opt"] {
        let want = format!("line 7 vector 1: {engine} forward: want [0, 4], got [0, 3]");
        assert!(errors.contains(&want.as_str()), "{errors:?}");
    }
    let r = recant(&["test", path(bad.path()), "--json"]);
    let s = parse(&r.out);
    assert!(
        !errs(&s.field("files").as_arr()[0])
            .iter()
            .any(|e| e.contains("-opt"))
    );
}

#[test]
fn list_discovers_files_and_counts_vectors_without_running_them() {
    let dir = suite(&[
        ("a_prog.rc", failing()),
        ("b_lib.rc", library()),
        ("c_io.rc", example("../io/stream.rc")),
    ]);
    let r = recant_in(dir.path(), &["test", "--list"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(
        r.out,
        "./a_prog.rc  2 vectors\n./b_lib.rc  0 vectors  (library)\n./c_io.rc  3 vectors\n3 files, 5 vectors\n",
        "{r:?}"
    );
    for args in [
        &["test", "--list", "--json", "--filter", "_"][..],
        &["test", "--list", "--format", "json", "--filter", "_"],
    ] {
        let r = recant_in(dir.path(), args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let s = parse(&r.out);
        assert_eq!(s.field("files_total").as_i64(), 3);
        assert_eq!(s.field("vectors_total").as_i64(), 5);
        assert!(s.field("errors").as_arr().is_empty());
        let rows: Vec<(&str, &str, i64)> = s
            .field("files")
            .as_arr()
            .iter()
            .map(|f| {
                (
                    f.field("path").as_str(),
                    f.field("kind").as_str(),
                    f.field("vectors").as_i64(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("./a_prog.rc", "program", 2),
                ("./b_lib.rc", "library", 0),
                ("./c_io.rc", "program", 3),
            ]
        );
    }
    let r = recant_in(dir.path(), &["test", "--list", "--json", "--filter", "lib"]);
    let s = parse(&r.out);
    assert_eq!(s.field("files_total").as_i64(), 1);
    assert_eq!(
        s.field("files").as_arr()[0].field("kind").as_str(),
        "library"
    );
    for args in [
        &["test", "--list", "--json", "--filter", "absent"][..],
        &["test", "--list", "--json", "absent.rc"],
    ] {
        let r = recant_in(dir.path(), args);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let s = parse(&r.out);
        assert!(
            !s.field("passed").as_bool()
                && s.field("files_total").as_i64() == 0
                && s.field("errors").as_arr().len() == 1
        );
    }
    for format in ["sarif", "junit"] {
        let r = recant_in(dir.path(), &["test", "--list", "--format", format]);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
    }
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn junit_reports_passes_failures_skipped_libraries_and_escapes_text() {
    let dir = suite(&[
        ("a_ok.rc", example("memory/burn.rc")),
        ("b_lib.rc", library()),
        ("c<&>\"'\u{1}.rc", failing()),
    ]);
    let r = recant_in(dir.path(), &["test", "--format", "junit"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let j = parse_junit(&r.out);
    let names: Vec<&str> = j.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["./a_ok.rc", "./b_lib.rc", "./c<&>\"'\u{fffd}.rc"]);
    assert!(j.cases.iter().all(|c| c.classname == "recant.test.mir"));
    assert_eq!((j.failures, j.skipped), (1, 1));
    assert_eq!(j.cases[1].skipped.as_deref(), Some("library (no main)"));
    let (msg, body) = j.cases[2].failure.as_ref().expect("failure");
    assert_eq!(msg, "line 7 vector 1: mir forward: want [0, 4], got [0, 3]");
    assert!(body.starts_with("FAIL ./c<&>") && body.contains("mir forward"));

    let r = recant_in(dir.path(), &["test", "--format", "junit", "--filter", "_"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let j = parse_junit(&r.out);
    assert_eq!((j.cases.len(), j.failures, j.skipped), (2, 0, 1));

    let r = recant_in(dir.path(), &["test", "--format", "junit", "absent.rc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let j = parse_junit(&r.out);
    assert_eq!(j.cases[0].name, "discovery");
    assert!(j.cases[0].failure.is_some());

    let feistel = examples_dir().join("scoped/with_feistel.rc");
    let r = recant(&["check", path(&feistel), "--format", "junit"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn fail_fast_stops_after_the_first_failing_file_in_every_format() {
    let dir = suite(&[
        ("a_ok.rc", example("memory/burn.rc")),
        ("b_bad.rc", failing()),
        ("c_bad.rc", failing()),
        ("d_ok.rc", example("memory/burn.rc")),
    ]);
    let r = recant_in(dir.path(), &["test", "--json"]);
    let s = parse(&r.out);
    assert_eq!(s.field("files_total").as_i64(), 4);
    assert_eq!(s.field("files_failed").as_i64(), 2);
    for flag in ["--fail-fast", "-x"] {
        let r = recant_in(dir.path(), &["test", flag]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let rows: Vec<&str> = r.out.lines().filter(|l| !l.starts_with("  ")).collect();
        assert_eq!(rows.len(), 3, "{r:?}");
        assert!(rows[0].starts_with("PASS ./a_ok.rc") && rows[1].starts_with("FAIL ./b_bad.rc"));
        assert!(rows[2].starts_with("FAIL  2 files (1 failed)"), "{r:?}");

        let r = recant_in(dir.path(), &["test", flag, "--json"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let s = parse(&r.out);
        assert!(
            !s.field("passed").as_bool()
                && s.field("files_total").as_i64() == 2
                && s.field("files_failed").as_i64() == 1
        );
        let paths: Vec<&str> = s
            .field("files")
            .as_arr()
            .iter()
            .map(|f| f.field("path").as_str())
            .collect();
        assert_eq!(paths, ["./a_ok.rc", "./b_bad.rc"]);

        let r = recant_in(dir.path(), &["test", flag, "--format", "sarif"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let s = parse(&r.out);
        let results = s.field("runs").as_arr()[0].field("results").as_arr();
        assert!(!results.is_empty());
        let uris: Vec<&str> = results
            .iter()
            .filter_map(|x| x.get("locations"))
            .flat_map(|locs| locs.as_arr())
            .map(|l| {
                l.field("physicalLocation")
                    .field("artifactLocation")
                    .field("uri")
                    .as_str()
            })
            .collect();
        assert!(!uris.is_empty() && uris.iter().all(|u| u.contains("b_bad.rc")));

        let r = recant_in(dir.path(), &["test", flag, "--format", "junit"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let j = parse_junit(&r.out);
        let names: Vec<&str> = j.cases.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["./a_ok.rc", "./b_bad.rc"]);
        assert_eq!(j.failures, 1);
    }
    let r = recant_in(dir.path(), &["test", "-x", "--filter", "ok"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn conflicting_and_unknown_flags_are_usage_errors() {
    let f = examples_dir().join("memory/burn.rc");
    let f = path(&f);
    for bad in [
        &["test", f, "--json", "--format", "junit"][..],
        &["test", f, "--json", "--format", "json"],
        &["test", f, "--format", "xml"],
        &["test", f, "--list", "--format", "junit"],
        &["test", f, "-x", "-x"],
        &["check", f, "-x"],
        &["check", f, "--format", "junit"],
        &["run", f, "--fail-fast"],
    ] {
        let r: Ran = recant(bad);
        assert_eq!(r.code, Exit::Usage, "{bad:?} {r:?}");
    }
}
