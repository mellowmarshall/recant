use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::cli_harness::{ScratchDir, emu_in, fail_output};

const LOOP: &str =
    "ADDI r1, 5\ntop: CBNZ r2, back\nADD r2, r1\nADDI r1, -1\nback: BNZ r1, top\nHALT\n";

const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

fn emu_unread_stdin(dir: &Path, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant-emu with open stdin");
    let held_stdin = child.stdin.take().expect("piped stdin");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll recant-emu").is_some() {
            let out = child.wait_with_output().expect("collect output");
            drop(held_stdin);
            return out;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            drop(held_stdin);
            panic!("recant-emu blocked on stdin for args={args:?}");
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn usage_errors_and_bad_script_precede_reading_stdin() {
    let dir = ScratchDir::new(
        "fp-usage",
        &[("a.s", LOOP), ("-", LOOP), ("sub/keep.txt", "ok\n")],
    );
    let sub = dir.file("sub");
    let sub = sub.to_str().unwrap();

    let usage_cases: &[(&[&str], &str)] = &[
        (
            &["-", "--stdin-filepath"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", ""],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "--json"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "--stdin-filepath"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "--"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "--help"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "-h"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "--version"],
            "--stdin-filepath needs a non-empty PATH",
        ),
        (
            &["-", "--stdin-filepath", "a.s", "--stdin-filepath", "b.s"],
            "--stdin-filepath can only be given once",
        ),
        (
            &["-", "--stdin-filepath", "a.s", "--stdin-filepath"],
            "--stdin-filepath can only be given once",
        ),
        (
            &["--stdin-filepath", "v.s", "a.s"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "v.s", "--", "-"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "v.s"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            &["--stdin-filepath", "-"],
            "--stdin-filepath requires stdin `-`",
        ),
        (
            &["--debug", "--stdin-filepath", "v.s", "-"],
            "stdin cannot supply both the program and debugger commands",
        ),
        (
            &["--script", "-", "--stdin-filepath", "v.s", "-"],
            "stdin cannot supply both the program and debugger commands",
        ),
        (
            &["--", "-", "--stdin-filepath", "v.s"],
            "unexpected argument `--stdin-filepath`",
        ),
    ];

    for (args, want) in usage_cases {
        let (stdout, stderr) = fail_output(&emu_unread_stdin(dir.path(), args));
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(stderr.contains(want), "{args:?}: {stderr}");
        assert!(stderr.contains("usage: recant-emu"), "{args:?}: {stderr}");

        let (_, stderr_bin) = fail_output(&emu_in(Some(dir.path()), args, INVALID_UTF8));
        assert!(
            stderr_bin.contains(want),
            "invalid utf8 {args:?}: {stderr_bin}"
        );
    }

    for (args, want) in [
        (
            &["--script", "missing.dbg", "--stdin-filepath", "v.s", "-"][..],
            "missing.dbg:",
        ),
        (&["--script", sub, "--stdin-filepath", "v.s", "-"], "sub:"),
    ] {
        let (stdout, stderr) = fail_output(&emu_unread_stdin(dir.path(), args));
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(stderr.contains(want), "{args:?}: {stderr}");
        assert!(!stderr.contains("v.s:"), "should not read stdin: {stderr}");

        let (_, stderr_bin) = fail_output(&emu_in(Some(dir.path()), args, INVALID_UTF8));
        assert!(
            stderr_bin.contains(want),
            "invalid utf8 {args:?}: {stderr_bin}"
        );
        assert!(
            !stderr_bin.contains("v.s:"),
            "should not read invalid utf8: {stderr_bin}"
        );
    }
}
