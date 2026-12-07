//! `recant test` v2 on the real binary: `--opt` differential runs, `--list`
//! discovery, `--format junit` and `--fail-fast` / `-x`.

use crate::support::{Ran, Temp, example, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

fn python(r: &Ran, prelude: &str, assertions: &str) {
    let code =
        format!("import sys, json\nimport xml.etree.ElementTree as ET\n{prelude}\n{assertions}");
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

fn json(r: &Ran, assertions: &str) {
    python(r, "s = json.loads(sys.argv[1])", assertions);
}

fn junit(r: &Ran, assertions: &str) {
    python(
        r,
        "assert sys.argv[1].startswith('<?xml version=\"1.0\" encoding=\"UTF-8\"?>\\n<testsuites ')
root = ET.fromstring(sys.argv[1].encode())
assert root.tag == 'testsuites'
suite, = root
cases = suite.findall('testcase')
for el in (root, suite):
    assert int(el.get('tests')) == len(cases)
    assert int(el.get('failures')) == sum(1 for c in cases if c.find('failure') is not None)
    assert int(el.get('skipped')) == sum(1 for c in cases if c.find('skipped') is not None)",
        assertions,
    );
}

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
    let vectors: usize = files
        .iter()
        .map(|f| {
            fs::read_to_string(f)
                .unwrap()
                .lines()
                .filter(|l| l.starts_with("// run:"))
                .count()
        })
        .sum();
    for engine in ["mir", "emu", "both"] {
        let mut args = vec!["test", "--opt", "--engine", engine, "--json"];
        args.extend(files.iter().map(|f| path(f)));
        let r = recant(&args);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        json(
            &r,
            &format!(
                "assert s['passed'] and s['schema'] == 'recant.test.v1' and s['engine'] == '{engine}'
assert s['files_total'] == 4 and s['vectors_total'] == s['vectors_passed'] == {vectors}"
            ),
        );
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
    json(
        &r,
        "assert s['vectors_total'] == 2 and s['vectors_failed'] == 1
errors = s['files'][0]['errors']
for engine in ('mir', 'emu', 'mir-opt', 'emu-opt'):
    assert f'line 7 vector 1: {engine} forward: want [0, 4], got [0, 3]' in errors, errors",
    );
    let r = recant(&["test", path(bad.path()), "--json"]);
    json(
        &r,
        "assert not any('-opt' in e for e in s['files'][0]['errors'])",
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
        json(
            &r,
            "assert s['files_total'] == 3 and s['vectors_total'] == 5 and s['errors'] == []
assert [(f['path'], f['kind'], f['vectors']) for f in s['files']] == [('./a_prog.rc', 'program', 2), ('./b_lib.rc', 'library', 0), ('./c_io.rc', 'program', 3)]",
        );
    }
    let r = recant_in(dir.path(), &["test", "--list", "--json", "--filter", "lib"]);
    json(
        &r,
        "assert s['files_total'] == 1 and s['files'][0]['kind'] == 'library'",
    );
    for args in [
        &["test", "--list", "--json", "--filter", "absent"][..],
        &["test", "--list", "--json", "absent.rc"],
    ] {
        let r = recant_in(dir.path(), args);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        json(
            &r,
            "assert not s['passed'] and s['files_total'] == 0 and len(s['errors']) == 1",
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
    junit(
        &r,
        "assert [c.get('name') for c in cases] == ['./a_ok.rc', './b_lib.rc', './c<&>\"\\'\\ufffd.rc']
assert [c.get('classname') for c in cases] == ['recant.test.mir'] * 3
assert int(suite.get('failures')) == 1 and int(suite.get('skipped')) == 1
assert cases[1].find('skipped').get('message') == 'library (no main)'
fail = cases[2].find('failure')
assert fail.get('message') == 'line 7 vector 1: mir forward: want [0, 4], got [0, 3]'
assert fail.text.startswith('FAIL ./c<&>') and 'mir forward' in fail.text",
    );
    let r = recant_in(dir.path(), &["test", "--format", "junit", "--filter", "_"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    junit(
        &r,
        "assert len(cases) == 2 and suite.get('failures') == '0' and suite.get('skipped') == '1'",
    );
    let r = recant_in(dir.path(), &["test", "--format", "junit", "absent.rc"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    junit(
        &r,
        "assert cases[0].get('name') == 'discovery' and cases[0].find('failure') is not None",
    );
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
    json(
        &r,
        "assert s['files_total'] == 4 and s['files_failed'] == 2",
    );
    for flag in ["--fail-fast", "-x"] {
        let r = recant_in(dir.path(), &["test", flag]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let rows: Vec<&str> = r.out.lines().filter(|l| !l.starts_with("  ")).collect();
        assert_eq!(rows.len(), 3, "{r:?}");
        assert!(rows[0].starts_with("PASS ./a_ok.rc") && rows[1].starts_with("FAIL ./b_bad.rc"));
        assert!(rows[2].starts_with("FAIL  2 files (1 failed)"), "{r:?}");
        let r = recant_in(dir.path(), &["test", flag, "--json"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        json(
            &r,
            "assert not s['passed'] and s['files_total'] == 2 and s['files_failed'] == 1
assert [f['path'] for f in s['files']] == ['./a_ok.rc', './b_bad.rc']",
        );
        let r = recant_in(dir.path(), &["test", flag, "--format", "sarif"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        json(
            &r,
            "results = s['runs'][0]['results']
uris = {l['physicalLocation']['artifactLocation']['uri'] for x in results for l in x.get('locations', [])}
assert results and all('b_bad.rc' in u for u in uris) and uris",
        );
        let r = recant_in(dir.path(), &["test", flag, "--format", "junit"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        junit(
            &r,
            "assert [c.get('name') for c in cases] == ['./a_ok.rc', './b_bad.rc'] and suite.get('failures') == '1'",
        );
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
        let r = recant(bad);
        assert_eq!(r.code, Exit::Usage, "{bad:?} {r:?}");
    }
}
