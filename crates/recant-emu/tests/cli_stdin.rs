#![doc = "Command-line tests of `-` (program on stdin), `--script -` (debugger commands on stdin) and `-- -` (a file named `-`), run against the built binary."]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const LOOP: &str =
    "ADDI r1, 5\ntop: CBNZ r2, back\nADD r2, r1\nADDI r1, -1\nback: BNZ r1, top\nHALT\n";

const LOOP_JSON: &str = r#"{"mode":"run","status":"stopped","trap":"THalt","steps":21,"pc":5,"br":0,"dir":"fwd","regs":{"r2":15}"#;

fn loop_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("programs/ex_loop.s")
}

fn emu_in(dir: Option<&Path>, args: &[&str], stdin: &[u8]) -> Output {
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

fn emu(args: &[&str], stdin: &str) -> Output {
    emu_in(None, args, stdin.as_bytes())
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn failure(out: Output) -> (String, String) {
    assert!(
        !out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn rejected(args: &[&str], message: &str) {
    let (stdout, stderr) = failure(emu(args, LOOP));
    assert!(stdout.is_empty(), "{args:?}: {stdout}");
    assert!(stderr.contains(message), "{args:?}: {stderr}");
    assert!(stderr.contains("usage: recant-emu"), "{args:?}: {stderr}");
}

/// A temp directory holding a file named `-`, removed on drop.
struct DashDir(PathBuf);

impl DashDir {
    fn new(tag: &str, text: &str) -> DashDir {
        let dir =
            std::env::temp_dir().join(format!("recant-emu-cli-stdin-{}-{tag}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("-"), text).unwrap();
        DashDir(dir)
    }
}

impl Drop for DashDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stdin_program_matches_the_file_run() {
    let file = loop_file();
    let file = file.to_str().unwrap();
    for args in [
        &["--json"][..],
        &["--stats"],
        &["--trace"],
        &["--trace", "--trace-limit", "2"],
        &["--backward", "--steps", "3", "--json"],
        &["--reg", "r1=2", "--mem", "0=3", "--input", "1,2", "--json"],
        &["--disasm"],
        &["--disasm", "--json"],
        &["--round-trip"],
        &["--round-trip", "--json"],
    ] {
        let from_file = ok(emu(&[args, &[file]].concat(), ""));
        let from_stdin = ok(emu(&[args, &["-"]].concat(), LOOP));
        assert_eq!(from_stdin, from_file, "{args:?}");
    }
    assert!(ok(emu(&["-"], LOOP)).contains("stopped: THalt at step 22 (21 steps ran)"));
    assert!(ok(emu(&["--json", "-"], LOOP)).starts_with(LOOP_JSON));
    assert!(ok(emu(&["-", "--json"], LOOP)).starts_with(LOOP_JSON));
    let both = ok(emu(&["--stats", "-", "--json"], LOOP));
    assert!(both.contains(r#""stats":"#), "{both}");
    let custom = ok(emu(&["--reg", "r1=2", "--mem", "0=3", "--json", "-"], LOOP));
    assert!(custom.contains(r#""regs":{"r2":28}"#), "{custom}");
    assert!(custom.contains(r#""mem":{"0":3}"#), "{custom}");
}

#[test]
fn stdin_check_reports_errors_as_stdin() {
    let pass = format!(".expect run THalt 21\n.expect reg r2 15\n{LOOP}");
    let fail = format!(".expect reg r2 99\n{LOOP}");
    assert!(ok(emu(&["--check", "-"], &pass)).starts_with("ok: run stops with THalt"));
    let json = ok(emu(&["--check", "--json", "-"], &pass));
    assert!(json.contains(r#""ok":true"#), "{json}");
    let (_, stderr) = failure(emu(&["--check", "-"], &fail));
    assert!(stderr.contains("recant-emu: stdin: "), "{stderr}");
    let (stdout, _) = failure(emu(&["--check", "--json", "-"], &fail));
    assert!(stdout.contains(r#""ok":false"#), "{stdout}");
    assert!(stdout.contains(r#""error":"stdin: "#), "{stdout}");
}

#[test]
fn stdin_assembly_and_encoding_errors_name_stdin() {
    let (stdout, stderr) = failure(emu(&["-"], "BOGUS r1\n"));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.starts_with("recant-emu: stdin:"), "{stderr}");
    let (stdout, stderr) = failure(emu_in(None, &["-"], &[0xff, 0xfe, b'\n']));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.starts_with("recant-emu: stdin:"), "{stderr}");
}

#[test]
fn stdin_program_runs_with_commands_or_a_script_file() {
    let expected = "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n";
    assert_eq!(ok(emu(&["--commands", "s", "-"], LOOP)), expected);
    assert_eq!(
        ok(emu(&["--debug", "--commands", "s", "-"], LOOP)),
        expected
    );
    let dir = DashDir::new("script", "s\n");
    let script = dir.0.join("-");
    let script = script.to_str().unwrap();
    assert_eq!(ok(emu(&["--script", script, "-"], LOOP)), expected);
    assert_eq!(
        ok(emu(&["--debug", "--script", script, "-"], LOOP)),
        expected
    );
}

#[test]
fn script_dash_reads_debugger_commands_from_stdin() {
    let file = loop_file();
    let file = file.to_str().unwrap();
    let out = ok(emu(&["--script", "-", file], "s\nregs\n"));
    assert!(
        out.starts_with(
            "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\nr0=0\nr1=5\n"
        ),
        "{out}"
    );
    assert!(!out.contains("recant-emu>"), "{out}");
    let (stdout, stderr) = failure(emu(&["--script", "-", file], "s\nbogus\ns\n"));
    assert_eq!(stdout.matches("stepped").count(), 1, "{stdout}");
    assert!(
        stderr.contains("stdin:2: invalid command or arguments for 'bogus'"),
        "{stderr}"
    );
}

#[test]
fn double_dash_dash_is_a_file_named_dash() {
    let dir = DashDir::new("program", LOOP);
    let out = ok(emu_in(Some(&dir.0), &["--json", "--", "-"], b""));
    assert!(out.starts_with(LOOP_JSON), "{out}");
    let out = ok(emu_in(Some(&dir.0), &["--debug", "--", "-"], b"s\nc\n"));
    assert!(out.contains("stepped 1 at pc=1 (top)"), "{out}");
    let out = ok(emu_in(Some(&dir.0), &["--script", "-", "--", "-"], b"s\n"));
    assert!(out.contains("stepped 1 at pc=1 (top)"), "{out}");
}

#[test]
fn conflicting_stdin_uses_are_rejected() {
    let conflict = "stdin cannot supply both the program and debugger commands";
    rejected(&["--debug", "-"], conflict);
    rejected(&["--script", "-", "-"], conflict);
    rejected(&["--debug", "--script", "-", "-"], conflict);
    for args in [&["-", "foo.s"][..], &["foo.s", "-"], &["-", "-"]] {
        rejected(args, "unexpected argument");
    }
    rejected(&["--script", "", "foo.s"], "--script needs a file");
    rejected(&["--script", "--json", "foo.s"], "--script needs a file");
    rejected(
        &["--script", "-", "--commands", "s", "foo.s"],
        "--script and --commands cannot be combined",
    );
}

#[test]
fn help_documents_stdin_input() {
    let help = ok(emu(&["--help"], ""));
    assert!(help.contains("FILE.s | -"), "{help}");
    assert!(help.contains("read the assembly from stdin"), "{help}");
    assert!(help.contains("or stdin for -"), "{help}");
    assert!(help.contains("[--script FILE | --commands STR]"), "{help}");
    assert!(help.contains("--commands STR"), "{help}");
}
