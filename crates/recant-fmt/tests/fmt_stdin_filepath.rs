#![doc = "The formatter binary's `--stdin-filepath` label and its strict mode flags."]

use recant_fmt::{format_str, unified_diff};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const DIRTY: &str = "edition \"2027\"\nx:u32\nfn main(){\n  x+=1\n}\n";

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "recant-fmt-stdin-filepath-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn empty(&self) -> bool {
        fs::read_dir(&self.0).unwrap().next().is_none()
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
    let _ = child.stdin.take().unwrap().write_all(source.as_bytes());
    child.wait_with_output().unwrap()
}

#[track_caller]
fn status(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn diff_headers_carry_the_stdin_filepath() {
    let temp = Temp::new("diff");
    let formatted = format_str(DIRTY).unwrap();
    assert_ne!(formatted, DIRTY);
    for args in [
        &["--diff", "--stdin-filepath", "dir/demo.rc", "-"][..],
        &["--diff", "--stdin-filepath=dir/demo.rc", "-"][..],
        &["--stdin-filepath=dir/demo.rc", "-", "--diff"][..],
    ] {
        let output = piped(&temp, args, DIRTY);
        status(&output, 1);
        assert!(output.stderr.is_empty(), "{output:?}");
        let diff = text(&output.stdout);
        assert!(
            diff.starts_with("--- a/dir/demo.rc\n+++ b/dir/demo.rc\n@@ -1,"),
            "{diff}"
        );
        assert!(diff.contains("\n-x:u32\n") && diff.contains("\n+x: u32\n"));
    }
    let output = piped(
        &temp,
        &["--diff", "--stdin-filepath", "sp ace/demo.rc", "-"],
        DIRTY,
    );
    status(&output, 1);
    assert!(
        text(&output.stdout).starts_with("--- \"a/sp ace/demo.rc\"\n+++ \"b/sp ace/demo.rc\"\n@@ "),
        "{output:?}"
    );
    let output = piped(
        &temp,
        &["--diff", "--stdin-filepath", "demo.rc", "-"],
        &formatted,
    );
    status(&output, 0);
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert!(temp.empty());
}

#[test]
fn diff_output_equals_the_library_diff() {
    let temp = Temp::new("parity");
    let formatted = format_str(DIRTY).unwrap();
    let output = piped(&temp, &["--diff", "--stdin-filepath", "x.rc", "-"], DIRTY);
    status(&output, 1);
    assert_eq!(
        text(&output.stdout),
        unified_diff("x.rc", DIRTY, &formatted)
    );
    let quoted = "my \"file\"\\ é.rc";
    let output = piped(&temp, &["--diff", "--stdin-filepath", quoted, "-"], DIRTY);
    status(&output, 1);
    assert_eq!(
        text(&output.stdout),
        unified_diff(quoted, DIRTY, &formatted)
    );
}

#[test]
fn check_and_errors_name_the_stdin_filepath() {
    let temp = Temp::new("check");
    let formatted = format_str(DIRTY).unwrap();
    let args = ["--check", "--stdin-filepath", "virtual/check.rc", "-"];
    let output = piped(&temp, &args, DIRTY);
    status(&output, 1);
    assert!(output.stdout.is_empty());
    assert_eq!(text(&output.stderr), "virtual/check.rc\n");
    let output = piped(&temp, &args, &formatted);
    status(&output, 0);
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    let output = piped(
        &temp,
        &["--stdin-filepath", "bad/broken.rc", "-"],
        "edition \"2027\"\nfn main( {",
    );
    status(&output, 2);
    assert!(output.stdout.is_empty());
    let error = text(&output.stderr);
    assert!(
        error.starts_with("bad/broken.rc:\n") && error.contains("R-SYN-001"),
        "{error}"
    );
    assert!(temp.empty());
}

#[test]
fn stdout_and_default_modes_write_stdin_to_stdout_only() {
    let temp = Temp::new("out");
    let formatted = format_str(DIRTY).unwrap();
    for args in [
        &["--stdout", "--stdin-filepath", "virtual/out.rc", "-"][..],
        &["--stdin-filepath", "virtual/out.rc", "-"][..],
        &["--stdin-filepath=virtual/out.rc", "--", "-"][..],
    ] {
        let output = piped(&temp, args, DIRTY);
        status(&output, 0);
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(text(&output.stdout), formatted);
        assert!(!temp.0.join("virtual").exists());
    }
    assert!(temp.empty());
}

#[test]
fn stdin_filepath_labels_only_stdin_beside_files() {
    let temp = Temp::new("mixed");
    fs::write(temp.0.join("real.rc"), DIRTY).unwrap();
    let output = piped(
        &temp,
        &["--check", "--stdin-filepath", "virtual.rc", "real.rc", "-"],
        DIRTY,
    );
    status(&output, 1);
    assert_eq!(text(&output.stderr), "real.rc\nvirtual.rc\n");
    assert_eq!(fs::read_to_string(temp.0.join("real.rc")).unwrap(), DIRTY);
    assert!(!temp.0.join("virtual.rc").exists());
}

#[test]
fn stdin_filepath_after_the_separator_is_a_file_name() {
    let temp = Temp::new("literal");
    let output = piped(&temp, &["--check", "--", "--stdin-filepath"], DIRTY);
    status(&output, 2);
    let error = text(&output.stderr);
    assert!(error.starts_with("--stdin-filepath: "), "{error}");
    assert!(!error.contains("Usage:"), "{error}");
    fs::create_dir(temp.0.join("--stdin-filepath")).unwrap();
    fs::write(temp.0.join("--stdin-filepath/a.rc"), DIRTY).unwrap();
    let output = piped(&temp, &["--check", "--", "--stdin-filepath"], "");
    status(&output, 1);
    assert_eq!(text(&output.stderr), "--stdin-filepath/a.rc\n");
}

#[test]
fn usage_errors_exit_two_without_output() {
    let temp = Temp::new("usage");
    fs::write(temp.0.join("foo.rc"), DIRTY).unwrap();
    for (args, message) in [
        (
            &["--stdin-filepath"][..],
            "--stdin-filepath requires a PATH",
        ),
        (&["--diff", "-", "--stdin-filepath"][..], "requires a PATH"),
        (&["--stdin-filepath=", "-"][..], "requires a non-empty PATH"),
        (
            &["--stdin-filepath", "", "-"][..],
            "requires a non-empty PATH",
        ),
        (
            &["--stdin-filepath", "a.rc", "--stdin-filepath", "b.rc", "-"][..],
            "use --stdin-filepath once",
        ),
        (
            &["--stdin-filepath=a.rc", "--stdin-filepath=a.rc", "-"][..],
            "use --stdin-filepath once",
        ),
        (
            &["--stdin-filepath", "a.rc"][..],
            "--stdin-filepath requires -",
        ),
        (
            &["--stdin-filepath", "a.rc", "foo.rc"][..],
            "--stdin-filepath requires -",
        ),
        (&["--stdin-filepathx", "-"][..], "unknown option"),
        (&["--diff", "--diff", "-"][..], "once"),
        (&["--check", "--check", "-"][..], "once"),
        (&["--stdout", "--stdout", "-"][..], "once"),
        (&["--check", "--diff", "-"][..], "use one of"),
        (&["--diff", "--stdout", "-"][..], "use one of"),
        (&["--check", "--stdout", "-"][..], "use one of"),
    ] {
        let output = piped(&temp, args, DIRTY);
        status(&output, 2);
        assert!(output.stdout.is_empty(), "{args:?} {output:?}");
        let error = text(&output.stderr);
        assert!(error.contains(message), "{args:?} {error}");
        assert!(
            error.ends_with(
                "Usage: recant-fmt [--check | --diff | --stdout] [--stdin-filepath PATH] [PATH...]\n"
            ),
            "{args:?} {error}"
        );
    }
    assert_eq!(fs::read_to_string(temp.0.join("foo.rc")).unwrap(), DIRTY);
}
