#![doc = "Command-line tests for `recant-emu --stdin-filepath PATH` (#1857), run against the built binary."]

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const LOOP: &str =
    "ADDI r1, 5\ntop: CBNZ r2, back\nADD r2, r1\nADDI r1, -1\nback: BNZ r1, top\nHALT\n";

const ONE_BURN: &str = "ADDI r1, 3\nHALT\nBURN r1\n";

const INVALID_UTF8: &[u8] = &[0xff, 0xfe, b'\n'];

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let mut dir = None;
        for attempt in 0..1024u32 {
            let candidate = base.join(format!("recant-emu-stdin-fp-{pid}-{tag}-{attempt}"));
            match fs::create_dir(&candidate) {
                Ok(()) => {
                    dir = Some(candidate);
                    break;
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("create scratch dir {}: {err}", candidate.display()),
            }
        }
        let dir = dir.expect("allocate unique scratch directory");
        let guard = Self(dir);
        for (rel, body) in files {
            let full = guard.0.join(rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::write(&full, body).expect("write fixture");
        }
        guard
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn emu_bytes(dir: Option<&Path>, args: &[&str], stdin: &[u8]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_recant-emu"));
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let mut child = command.spawn().expect("run recant-emu");
    let mut pipe = child.stdin.take().unwrap();
    let _ = pipe.write_all(stdin);
    drop(pipe);
    child.wait_with_output().expect("wait for recant-emu")
}

fn emu(dir: Option<&Path>, args: &[&str], stdin: &str) -> Output {
    emu_bytes(dir, args, stdin.as_bytes())
}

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
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 stdout")
}

fn failure(out: Output) -> (String, String) {
    assert!(
        !out.status.success(),
        "expected failure; stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8(out.stdout).expect("utf-8 stdout"),
        String::from_utf8(out.stderr).expect("utf-8 stderr"),
    )
}

#[test]
fn stdin_filepath_matches_file_runs_across_modes_and_debug() {
    let dir = Scratch::new("parity", &[("loop.s", LOOP), ("cmd.dbg", "s\nregs\n")]);
    let file = dir.path().join("loop.s");
    let file = file.to_str().unwrap();
    let script = dir.path().join("cmd.dbg");
    let script = script.to_str().unwrap();

    for flags in [
        &[][..],
        &["--json"],
        &["--stats"],
        &["--trace"],
        &["--trace", "--trace-limit", "2"],
        &["--backward", "--steps", "3", "--json"],
        &["--reg", "r1=2", "--mem", "0=3", "--input", "1,2", "--json"],
        &["--disasm"],
        &["--disasm", "--json"],
        &["--round-trip"],
        &["--round-trip", "--json"],
        &["--zero-burn", "--json"],
        &["--commands", "s; regs"],
        &["--debug", "--commands", "s; regs"],
        &["--script", script],
        &["--debug", "--script", script],
    ] {
        let from_file = ok(emu(Some(dir.path()), &[flags, &[file]].concat(), ""));
        let from_stdin_before = ok(emu(
            Some(dir.path()),
            &[&["--stdin-filepath", "virtual/loop.s"], flags, &["-"]].concat(),
            LOOP,
        ));
        let from_stdin_after = ok(emu(
            Some(dir.path()),
            &[flags, &["-", "--stdin-filepath", "virtual/loop.s"]].concat(),
            LOOP,
        ));
        assert_eq!(from_stdin_before, from_file, "before flags={flags:?}");
        assert_eq!(from_stdin_after, from_file, "after flags={flags:?}");
    }
    assert!(
        !dir.path().join("virtual/loop.s").exists(),
        "virtual path must not be created"
    );

    let pass = format!(".expect run THalt 21\n.expect reg r2 15\n{LOOP}");
    assert!(
        ok(emu(
            Some(dir.path()),
            &["--check", "--stdin-filepath", "virtual/loop.s", "-"],
            &pass
        ))
        .starts_with("ok: run stops with THalt")
    );
    assert!(
        ok(emu(
            Some(dir.path()),
            &[
                "--check",
                "--json",
                "--stdin-filepath",
                "virtual/loop.s",
                "-"
            ],
            &pass
        ))
        .contains(r#""ok":true"#)
    );
}

#[test]
fn stdin_filepath_names_diagnostics_check_zero_burn_and_utf8_errors() {
    let dir = Scratch::new("names", &[("cmd.dbg", "where\n")]);
    let script = dir.path().join("cmd.dbg");
    let script = script.to_str().unwrap();

    let (stdout, stderr) = failure(emu(
        Some(dir.path()),
        &["--stdin-filepath", "dir/virtual.s", "-"],
        "BOGUS r1\n",
    ));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.starts_with("recant-emu: dir/virtual.s:"),
        "assembly error: {stderr}"
    );

    let (stdout, stderr) = failure(emu_bytes(
        Some(dir.path()),
        &["--stdin-filepath", "dir/virtual.s", "-"],
        INVALID_UTF8,
    ));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.starts_with("recant-emu: dir/virtual.s:"),
        "utf-8 error: {stderr}"
    );

    let fail_check = format!(".expect reg r2 99\n{LOOP}");
    let (stdout, stderr) = failure(emu(
        Some(dir.path()),
        &["--check", "--stdin-filepath", "dir/virtual.s", "-"],
        &fail_check,
    ));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.starts_with("recant-emu: dir/virtual.s: "),
        "check text error: {stderr}"
    );

    let (stdout, stderr) = failure(emu(
        Some(dir.path()),
        &[
            "--check",
            "--json",
            "--stdin-filepath",
            "dir/virtual.s",
            "-",
        ],
        &fail_check,
    ));
    assert!(stderr.is_empty(), "{stderr}");
    assert!(stdout.contains(r#""ok":false"#), "{stdout}");
    assert!(stdout.contains(r#""error":"dir/virtual.s: "#), "{stdout}");

    let (stdout, _) = failure(emu(
        Some(dir.path()),
        &[
            "--check",
            "--json",
            "--stdin-filepath",
            "dir/\"q\"\\x\ny.s",
            "-",
        ],
        &fail_check,
    ));
    assert!(
        stdout.contains(r#""error":"dir/\"q\"\\x\ny.s: "#),
        "escaped json error: {stdout}"
    );

    let (stdout, stderr) = failure(emu(
        Some(dir.path()),
        &["--stdin-filepath", "./--json", "--check", "-"],
        &fail_check,
    ));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.starts_with("recant-emu: ./--json: "),
        "dotted flag-like name: {stderr}"
    );

    let (stdout, stderr) = failure(emu(
        Some(dir.path()),
        &["--stdin-filepath", "-", "--check", "-"],
        &fail_check,
    ));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.starts_with("recant-emu: -: "),
        "dash literal virtual name: {stderr}"
    );

    for mode in [
        &["--zero-burn"][..],
        &["--zero-burn", "--json"],
        &["--zero-burn", "--check"],
        &["--zero-burn", "--disasm"],
        &["--zero-burn", "--round-trip"],
        &["--zero-burn", "--commands", "where"],
        &["--zero-burn", "--script", script],
    ] {
        let (stdout, stderr) = failure(emu(
            Some(dir.path()),
            &[mode, &["--stdin-filepath", "dir/virtual.s", "-"]].concat(),
            ONE_BURN,
        ));
        assert!(stdout.is_empty(), "mode={mode:?} stdout={stdout}");
        assert!(
            stderr.contains(
                "recant-emu: dir/virtual.s: --zero-burn failed: program contains 1 BURN instruction(s) (first at pc=2)"
            ),
            "mode={mode:?} stderr={stderr}"
        );
    }
}

#[test]
fn usage_errors_and_bad_script_precede_reading_stdin() {
    let dir = Scratch::new(
        "usage",
        &[("a.s", LOOP), ("-", LOOP), ("sub/keep.txt", "ok\n")],
    );
    let sub = dir.path().join("sub");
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
        let (stdout, stderr) = failure(emu_unread_stdin(dir.path(), args));
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(stderr.contains(want), "{args:?}: {stderr}");
        assert!(stderr.contains("usage: recant-emu"), "{args:?}: {stderr}");

        let (_, stderr_bin) = failure(emu_bytes(Some(dir.path()), args, INVALID_UTF8));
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
        let (stdout, stderr) = failure(emu_unread_stdin(dir.path(), args));
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(stderr.contains(want), "{args:?}: {stderr}");
        assert!(!stderr.contains("v.s:"), "should not read stdin: {stderr}");

        let (_, stderr_bin) = failure(emu_bytes(Some(dir.path()), args, INVALID_UTF8));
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

#[test]
fn help_documents_stdin_filepath() {
    let help = ok(emu(None, &["--help"], ""));
    assert!(
        help.contains("[--stdin-filepath PATH] [--] FILE.s | -"),
        "{help}"
    );
    assert!(
        help.contains("  --stdin-filepath PATH  name stdin (-) in diagnostics, check errors, and --zero-burn refusals"),
        "{help}"
    );
}

#[cfg(unix)]
fn make_fifo(path: &Path) {
    let status = Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo failed for {}", path.display());
}

#[cfg(unix)]
fn emu_timed(dir: &Path, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant-emu");
    let mut pipe = child.stdin.take().expect("piped stdin");
    let _ = pipe.write_all(stdin);
    drop(pipe);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child.try_wait().expect("poll recant-emu").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("recant-emu blocked (unexpected open?) for args={args:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn virtual_path_is_never_opened_and_file_input_preserves_script_open_order() {
    let dir = Scratch::new("fifo", &[("on_disk.s", "BOGUS_ON_DISK\n")]);
    let virt_fifo = dir.path().join("virtual.s");
    make_fifo(&virt_fifo);
    let virt = virt_fifo.to_str().unwrap();

    let run = ok(emu_timed(
        dir.path(),
        &["--stdin-filepath", virt, "--json", "-"],
        LOOP.as_bytes(),
    ));
    assert!(run.contains(r#""regs":{"r2":15}"#), "{run}");

    let pass = format!(".expect run THalt 21\n.expect reg r2 15\n{LOOP}");
    let checked = ok(emu_timed(
        dir.path(),
        &["--stdin-filepath", virt, "--check", "-"],
        pass.as_bytes(),
    ));
    assert!(checked.starts_with("ok: run stops with THalt"), "{checked}");

    let dbg = ok(emu_timed(
        dir.path(),
        &["--stdin-filepath", virt, "--commands", "where", "-"],
        b"HALT\n",
    ));
    assert!(dbg.contains("step 0 | F pc=0 | HALT"), "{dbg}");

    let (_, burn_err) = failure(emu_timed(
        dir.path(),
        &["--stdin-filepath", virt, "--zero-burn", "-"],
        ONE_BURN.as_bytes(),
    ));
    assert!(
        burn_err.contains(&format!("{virt}: --zero-burn failed:")),
        "{burn_err}"
    );

    let ignored_disk = ok(emu_timed(
        dir.path(),
        &["--stdin-filepath", "on_disk.s", "--json", "-"],
        LOOP.as_bytes(),
    ));
    assert!(
        ignored_disk.contains(r#""regs":{"r2":15}"#),
        "{ignored_disk}"
    );

    let prog_pipe = dir.path().join("program.pipe");
    let cmd_pipe = dir.path().join("commands.pipe");
    make_fifo(&prog_pipe);
    make_fifo(&cmd_pipe);

    let mut producer = Reap(Some(
        Command::new("sh")
            .args([
                "-c",
                "printf 'HALT\\n' > \"$1\" && printf 'where\\n' > \"$2\"",
                "_",
                prog_pipe.to_str().unwrap(),
                cmd_pipe.to_str().unwrap(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start fifo producer"),
    ));

    let mut emu_child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .current_dir(dir.path())
        .args([
            "--script",
            cmd_pipe.to_str().unwrap(),
            prog_pipe.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start recant-emu on two fifos");

    let deadline = Instant::now() + Duration::from_secs(5);
    let out = loop {
        if emu_child.try_wait().expect("poll recant-emu").is_some() {
            break emu_child.wait_with_output().expect("collect output");
        }
        if Instant::now() >= deadline {
            let _ = emu_child.kill();
            let _ = emu_child.wait();
            drop(producer);
            panic!("recant-emu deadlocked opening --script before file input");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let text = if out.status.success() {
        let prod_status = producer
            .wait_until(deadline)
            .expect("fifo producer timed out before exiting");
        assert!(prod_status.success(), "fifo producer failed: {prod_status}");
        ok(out)
    } else {
        drop(producer);
        ok(out)
    };
    assert!(text.contains("step 0 | F pc=0 | HALT"), "{text}");
}

#[cfg(unix)]
struct Reap(Option<std::process::Child>);

#[cfg(unix)]
impl Reap {
    fn wait_until(&mut self, deadline: Instant) -> Option<std::process::ExitStatus> {
        let child = self.0.as_mut()?;
        loop {
            if let Some(status) = child.try_wait().expect("poll child") {
                self.0 = None;
                return Some(status);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                self.0 = None;
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(unix)]
impl Drop for Reap {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
