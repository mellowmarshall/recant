#![doc = "The formatter binary's `--json` report (`recant.fmt.v1`) and its strict stdin rules."]

use recant_fmt::{JsonEntry, format_json, format_str, unified_diff};
use recant_syntax::render::string;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const DIRTY: &str = "edition \"2027\"\nx:u32\nfn main(){\n  x+=1\n}\n";
const BROKEN: &str = "edition \"2027\"\nfn main() { if }\n";
const USAGE: &str =
    "Usage: recant-fmt [--check | --diff | --stdout] [--json] [--stdin-filepath PATH] [PATH...]\n";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("recant-fmt-json-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn piped(temp: &Temp, args: &[&str], source: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-fmt"))
        .args(args)
        .current_dir(&temp.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(error) = child.stdin.take().unwrap().write_all(source.as_bytes()) {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

#[track_caller]
fn status(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn entry(path: &str, diff: Option<&str>, changed: bool) -> String {
    let diff = diff.map_or_else(String::new, |d| format!(",\"diff\":{}", string(d)));
    format!("{{\"path\":{},\"changed\":{changed}{diff}}}", string(path))
}

fn report(mode: &str, entries: &[(String, bool)]) -> String {
    let changed = entries.iter().filter(|e| e.1).count();
    let files: Vec<&str> = entries.iter().map(|e| e.0.as_str()).collect();
    format!(
        "{{\"schema\":\"recant.fmt.v1\",\"mode\":\"{mode}\",\"clean\":{},\"checked\":{},\"changed\":{changed},\"files\":[{}]}}\n",
        changed == 0,
        entries.len(),
        files.join(",")
    )
}

#[test]
fn json_rewrite_reports_then_settles_clean() {
    let temp = Temp::new("write");
    let clean = format_str(DIRTY).unwrap();
    temp.put("a.rc", DIRTY);
    temp.put("b.rc", &clean);
    let output = piped(&temp, &["--json", "b.rc", "a.rc"], "");
    status(&output, 0);
    assert!(output.stderr.is_empty(), "{output:?}");
    let expected = report(
        "write",
        &[
            (entry("a.rc", None, true), true),
            (entry("b.rc", None, false), false),
        ],
    );
    assert_eq!(text(&output.stdout), expected);
    assert_eq!(temp.read("a.rc"), clean);
    assert_eq!(temp.read("b.rc"), clean);
    let again = piped(&temp, &["--json", "a.rc", "b.rc"], "");
    status(&again, 0);
    assert!(again.stderr.is_empty(), "{again:?}");
    let expected = report(
        "write",
        &[
            (entry("a.rc", None, false), false),
            (entry("b.rc", None, false), false),
        ],
    );
    assert_eq!(text(&again.stdout), expected);
}

#[test]
fn check_json_reports_without_stderr_or_writes() {
    let temp = Temp::new("check");
    let clean = format_str(DIRTY).unwrap();
    temp.put("clean.rc", &clean);
    temp.put("dirty.rc", DIRTY);
    let output = piped(&temp, &["--check", "--json", "clean.rc"], "");
    status(&output, 0);
    assert!(output.stderr.is_empty(), "{output:?}");
    let expected = report("check", &[(entry("clean.rc", None, false), false)]);
    assert_eq!(text(&output.stdout), expected);
    let output = piped(
        &temp,
        &[
            "--json",
            "--check",
            "--stdin-filepath",
            "in/demo.rc",
            "-",
            "dirty.rc",
            "clean.rc",
        ],
        DIRTY,
    );
    status(&output, 1);
    assert!(output.stderr.is_empty(), "{output:?}");
    let expected = report(
        "check",
        &[
            (entry("clean.rc", None, false), false),
            (entry("dirty.rc", None, true), true),
            (entry("in/demo.rc", None, true), true),
        ],
    );
    assert_eq!(text(&output.stdout), expected);
    assert_eq!(temp.read("dirty.rc"), DIRTY);
    let output = piped(&temp, &["--check", "--json", "-"], &clean);
    status(&output, 0);
    let expected = report("check", &[(entry("-", None, false), false)]);
    assert_eq!(text(&output.stdout), expected);
}

#[test]
fn diff_json_embeds_exact_unified_diffs() {
    let temp = Temp::new("diff");
    let clean = format_str(DIRTY).unwrap();
    temp.put("clean.rc", &clean);
    temp.put("dirty.rc", DIRTY);
    let output = piped(&temp, &["--diff", "--json", "clean.rc"], "");
    status(&output, 0);
    assert!(output.stderr.is_empty(), "{output:?}");
    let expected = report("diff", &[(entry("clean.rc", None, false), false)]);
    assert_eq!(text(&output.stdout), expected);
    assert!(!text(&output.stdout).contains("\"diff\":\""));
    let output = piped(
        &temp,
        &[
            "--diff",
            "--json",
            "--stdin-filepath=in/demo.rc",
            "-",
            "dirty.rc",
            "clean.rc",
        ],
        DIRTY,
    );
    status(&output, 1);
    assert!(output.stderr.is_empty(), "{output:?}");
    let file_diff = unified_diff("dirty.rc", DIRTY, &clean);
    let stdin_diff = unified_diff("in/demo.rc", DIRTY, &clean);
    let expected = report(
        "diff",
        &[
            (entry("clean.rc", None, false), false),
            (entry("dirty.rc", Some(&file_diff), true), true),
            (entry("in/demo.rc", Some(&stdin_diff), true), true),
        ],
    );
    let stdout = text(&output.stdout);
    assert_eq!(stdout, expected);
    assert!(!stdout.contains("\n--- a/"), "{stdout}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    assert_eq!(temp.read("dirty.rc"), DIRTY);
}

#[test]
fn json_errors_write_nothing() {
    let temp = Temp::new("errors");
    temp.put("a.rc", DIRTY);
    temp.put("b.rc", BROKEN);
    for args in [
        &["--json", "a.rc", "b.rc"][..],
        &["--check", "--json", "a.rc", "b.rc"][..],
        &["--diff", "--json", "a.rc", "b.rc"][..],
        &["--json", "a.rc", "missing.rc"][..],
        &["--diff", "--json", "a.rc", "missing.rc"][..],
    ] {
        let output = piped(&temp, args, "");
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{args:?} {output:?}");
        let error = text(&output.stderr);
        assert!(
            error.contains("b.rc") || error.contains("missing.rc"),
            "{args:?} {error}"
        );
        assert_eq!(temp.read("a.rc"), DIRTY, "{args:?}");
        assert_eq!(temp.read("b.rc"), BROKEN, "{args:?}");
    }
    let output = piped(&temp, &["--check", "--json", "a.rc", "-"], BROKEN);
    status(&output, 2);
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(temp.read("a.rc"), DIRTY);
}

#[test]
fn json_and_stdin_misuse_is_rejected() {
    let temp = Temp::new("usage");
    temp.put("a.rc", DIRTY);
    for (args, message) in [
        (&["--json", "--json", "a.rc"][..], "use --json once"),
        (
            &["--check", "--json", "--json", "a.rc"][..],
            "use --json once",
        ),
        (
            &["--stdout", "--json", "a.rc"][..],
            "--json cannot be combined with --stdout",
        ),
        (
            &["--json", "--stdout", "-"][..],
            "--json cannot be combined with --stdout",
        ),
        (
            &["--json", "-"][..],
            "--json with - requires --check or --diff",
        ),
        (
            &["--json", "a.rc", "-"][..],
            "--json with - requires --check or --diff",
        ),
        (&["-", "-"][..], "stdin is accepted once"),
        (&["--check", "-", "-"][..], "stdin is accepted once"),
        (
            &["--diff", "--json", "-", "a.rc", "-"][..],
            "stdin is accepted once",
        ),
    ] {
        let output = piped(&temp, args, DIRTY);
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{args:?} {output:?}");
        let error = text(&output.stderr);
        assert!(error.contains(message), "{args:?} {error}");
        assert!(error.ends_with(USAGE), "{args:?} {error}");
        assert_eq!(temp.read("a.rc"), DIRTY, "{args:?}");
    }
}

#[test]
fn format_json_renders_each_mode_byte_for_byte() {
    let entry = |path, changed, diff| JsonEntry {
        path,
        changed,
        diff,
    };
    assert_eq!(
        format_json("check", &[]),
        "{\"schema\":\"recant.fmt.v1\",\"mode\":\"check\",\"clean\":true,\"checked\":0,\"changed\":0,\"files\":[]}\n"
    );
    assert_eq!(
        format_json("check", &[entry("a.rc", false, None)]),
        "{\"schema\":\"recant.fmt.v1\",\"mode\":\"check\",\"clean\":true,\"checked\":1,\"changed\":0,\"files\":[{\"path\":\"a.rc\",\"changed\":false}]}\n"
    );
    assert_eq!(
        format_json(
            "write",
            &[entry("a.rc", false, None), entry("q\"t\\\t.rc", true, None)]
        ),
        "{\"schema\":\"recant.fmt.v1\",\"mode\":\"write\",\"clean\":false,\"checked\":2,\"changed\":1,\"files\":[{\"path\":\"a.rc\",\"changed\":false},{\"path\":\"q\\\"t\\\\\\t.rc\",\"changed\":true}]}\n"
    );
    let diff = "--- a/b.rc\n+++ b/b.rc\n-\"x\"\\\u{1}\r\n";
    assert_eq!(
        format_json(
            "diff",
            &[
                entry("a.rc", false, Some("")),
                entry("b.rc", true, Some(diff))
            ]
        ),
        "{\"schema\":\"recant.fmt.v1\",\"mode\":\"diff\",\"clean\":false,\"checked\":2,\"changed\":1,\"files\":[{\"path\":\"a.rc\",\"changed\":false},{\"path\":\"b.rc\",\"changed\":true,\"diff\":\"--- a/b.rc\\n+++ b/b.rc\\n-\\\"x\\\"\\\\\\u0001\\r\\n\"}]}\n"
    );
    let clean = format_json("diff", &[entry("a.rc", false, Some("stale"))]);
    assert!(!clean.contains("diff\":\"stale"), "{clean}");
    assert!(
        clean.contains("\"clean\":true,\"checked\":1,\"changed\":0"),
        "{clean}"
    );
}

#[test]
fn format_json_matches_the_binary_report() {
    let temp = Temp::new("shared");
    let clean = format_str(DIRTY).unwrap();
    temp.put("clean.rc", &clean);
    temp.put("dirty.rc", DIRTY);
    let diff = unified_diff("dirty.rc", DIRTY, &clean);
    for (flag, mode, diff) in [("--check", "check", None), ("--diff", "diff", Some(&*diff))] {
        let output = piped(&temp, &[flag, "--json", "clean.rc", "dirty.rc"], "");
        status(&output, 1);
        let entries = [
            JsonEntry {
                path: "clean.rc",
                changed: false,
                diff: None,
            },
            JsonEntry {
                path: "dirty.rc",
                changed: true,
                diff,
            },
        ];
        assert_eq!(text(&output.stdout), format_json(mode, &entries), "{flag}");
    }
}
