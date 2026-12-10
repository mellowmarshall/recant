#![doc = "Command-line tests of `--zero-burn`, which refuses any assembled program that contains a BURN instruction, run against the built binary."]

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const CLEAN: &str =
    "ADDI r1, 5\ntop: CBNZ r2, back\nADD r2, r1\nADDI r1, -1\nback: BNZ r1, top\nHALT\n";

const ONE_BURN: &str = "ADDI r1, 3\nHALT\nBURN r1\n";

const TWO_BURNS: &str = "ADDI r1, 3\nBURN r1\nADDI r2, 4\nBURN r2\nHALT\n";

const MODES: &[&[&str]] = &[
    &[],
    &["--json"],
    &["--check"],
    &["--disasm"],
    &["--round-trip"],
    &["--debug", "--commands", "where"],
];

fn clean_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("programs/ex_loop.s")
}

fn emu(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run recant-emu");
    let mut pipe = child.stdin.take().unwrap();
    if let Err(error) = pipe.write_all(stdin.as_bytes()) {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    drop(pipe);
    child.wait_with_output().expect("wait for recant-emu")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn with(mode: &[&str], tail: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = mode.iter().map(|a| a.to_string()).collect();
    args.extend(tail.iter().map(|a| a.to_string()));
    args
}

fn run(args: &[String], stdin: &str) -> Output {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    emu(&args, stdin)
}

fn passes(args: &[String], stdin: &str) -> String {
    let out = run(args, stdin);
    assert!(
        out.status.success(),
        "{args:?}\nstdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    text(&out.stdout)
}

fn refused(args: &[String], stdin: &str, message: &str) {
    let out = run(args, stdin);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{args:?}: {}",
        text(&out.stderr)
    );
    assert_eq!(text(&out.stdout), "", "{args:?}");
    assert_eq!(
        text(&out.stderr),
        format!("recant-emu: {message}\n"),
        "{args:?}"
    );
}

struct Scratch {
    dir: PathBuf,
    file: PathBuf,
}

impl Scratch {
    fn new(name: &str, src: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "recant-emu-zero-burn-{}-{name}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join(name);
        fs::write(&file, src).unwrap();
        Self { dir, file }
    }

    fn path(&self) -> &str {
        self.file.to_str().unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn clean_program_passes_every_mode() {
    let file = clean_file();
    let file = file.to_str().unwrap();
    for mode in MODES {
        let mode: Vec<&str> = mode
            .iter()
            .map(|&a| if a == "where" { "where; q" } else { a })
            .collect();
        let plain = passes(&with(&mode, &[file]), "");
        let gated = passes(&with(&mode, &["--zero-burn", file]), "");
        assert_eq!(plain, gated, "{mode:?}");
        let piped = passes(&with(&mode, &["--zero-burn", "-"]), CLEAN);
        assert!(!piped.is_empty(), "{mode:?}");
    }
    let json = passes(&with(&["--json", "--zero-burn"], &["-"]), CLEAN);
    assert!(json.contains(r#""regs":{"r2":15}"#), "{json}");
}

#[test]
fn one_unreachable_burn_is_refused_in_every_mode() {
    let scratch = Scratch::new("one.s", ONE_BURN);
    let file = scratch.path();
    let tail = "contains 1 BURN instruction(s) (first at pc=2)";
    for mode in MODES {
        let message = format!("{file}: --zero-burn failed: program {tail}");
        refused(&with(mode, &["--zero-burn", file]), "", &message);
        let message = format!("stdin: --zero-burn failed: program {tail}");
        refused(&with(mode, &["--zero-burn", "-"]), ONE_BURN, &message);
    }
}

#[test]
fn many_burns_name_the_count_and_the_first_pc() {
    let scratch = Scratch::new("two.s", TWO_BURNS);
    let file = scratch.path();
    let tail = "contains 2 BURN instruction(s) (first at pc=1)";
    for mode in MODES {
        let message = format!("{file}: --zero-burn failed: program {tail}");
        refused(&with(mode, &["--zero-burn", file]), "", &message);
        let message = format!("stdin: --zero-burn failed: program {tail}");
        refused(&with(mode, &["--zero-burn", "-"]), TWO_BURNS, &message);
    }
}

#[test]
fn burning_program_runs_without_the_gate() {
    let run = passes(&with(&["--json"], &["-"]), TWO_BURNS);
    assert!(run.contains(r#""mode":"run""#), "{run}");
    let listing = passes(&with(&["--disasm"], &["-"]), TWO_BURNS);
    assert_eq!(listing.matches("BURN").count(), 2, "{listing}");
}

#[test]
fn help_documents_the_gate() {
    let help = passes(&with(&["--help"], &[]), "");
    assert!(help.contains("[--zero-burn]"), "{help}");
    assert!(help.contains("  --zero-burn      refuse"), "{help}");
    assert!(help.contains("[--script FILE | --commands STR]"), "{help}");
    assert!(help.contains("FILE.s | -"), "{help}");
}
