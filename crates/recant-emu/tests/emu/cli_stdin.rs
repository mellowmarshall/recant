use crate::cli_harness::{ScratchDir, emu_in, emu_pipe, fail_output, ok_text, programs_dir};

const LOOP: &str =
    "ADDI r1, 5\ntop: CBNZ r2, back\nADD r2, r1\nADDI r1, -1\nback: BNZ r1, top\nHALT\n";

const LOOP_JSON: &str = r#"{"mode":"run","status":"stopped","trap":"THalt","steps":21,"pc":5,"br":0,"dir":"fwd","regs":{"r2":15}"#;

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

fn rejected(args: &[&str], message: &str) {
    let (stdout, stderr) = fail_output(&emu_pipe(args, LOOP));
    assert!(stdout.is_empty(), "{args:?}: {stdout}");
    assert!(stderr.contains(message), "{args:?}: {stderr}");
    assert!(stderr.contains("usage: recant-emu"), "{args:?}: {stderr}");
}

fn with<'a>(mode: &[&'a str], tail: &[&'a str]) -> Vec<&'a str> {
    [mode, tail].concat()
}

fn passes(args: &[&str], stdin: &str) -> String {
    ok_text(&emu_pipe(args, stdin))
}

fn refused(args: &[&str], stdin: &str, message: &str) {
    let out = emu_pipe(args, stdin);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (stdout, stderr) = fail_output(&out);
    assert_eq!(stdout, "", "{args:?}");
    assert_eq!(stderr, format!("recant-emu: {message}\n"), "{args:?}");
}

#[test]
fn stdin_program_matches_the_file_run() {
    let file = programs_dir().join("ex_loop.s");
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
        let from_file = ok_text(&emu_pipe(&[args, &[file]].concat(), ""));
        let from_stdin = ok_text(&emu_pipe(&[args, &["-"]].concat(), LOOP));
        assert_eq!(from_stdin, from_file, "{args:?}");
    }
    assert!(ok_text(&emu_pipe(&["-"], LOOP)).contains("stopped: THalt at step 22 (21 steps ran)"));
    assert!(ok_text(&emu_pipe(&["--json", "-"], LOOP)).starts_with(LOOP_JSON));
    assert!(ok_text(&emu_pipe(&["-", "--json"], LOOP)).starts_with(LOOP_JSON));
    let both = ok_text(&emu_pipe(&["--stats", "-", "--json"], LOOP));
    assert!(both.contains(r#""stats":"#), "{both}");
    let custom = ok_text(&emu_pipe(
        &["--reg", "r1=2", "--mem", "0=3", "--json", "-"],
        LOOP,
    ));
    assert!(custom.contains(r#""regs":{"r2":28}"#), "{custom}");
    assert!(custom.contains(r#""mem":{"0":3}"#), "{custom}");
}

#[test]
fn stdin_check_reports_errors_as_stdin() {
    let pass = format!(".expect run THalt 21\n.expect reg r2 15\n{LOOP}");
    let fail = format!(".expect reg r2 99\n{LOOP}");
    assert!(ok_text(&emu_pipe(&["--check", "-"], &pass)).starts_with("ok: run stops with THalt"));
    let json = ok_text(&emu_pipe(&["--check", "--json", "-"], &pass));
    assert!(json.contains(r#""ok":true"#), "{json}");
    let (_, stderr) = fail_output(&emu_pipe(&["--check", "-"], &fail));
    assert!(stderr.contains("recant-emu: stdin: "), "{stderr}");
    let (stdout, _) = fail_output(&emu_pipe(&["--check", "--json", "-"], &fail));
    assert!(stdout.contains(r#""ok":false"#), "{stdout}");
    assert!(stdout.contains(r#""error":"stdin: "#), "{stdout}");
}

#[test]
fn stdin_assembly_and_encoding_errors_name_stdin() {
    let (stdout, stderr) = fail_output(&emu_pipe(&["-"], "BOGUS r1\n"));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.starts_with("recant-emu: stdin:"), "{stderr}");
    let (stdout, stderr) = fail_output(&emu_in(None, &["-"], &[0xff, 0xfe, b'\n']));
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.starts_with("recant-emu: stdin:"), "{stderr}");
}

#[test]
fn stdin_program_runs_with_commands_or_a_script_file() {
    let expected = "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n";
    assert_eq!(
        ok_text(&emu_pipe(&["--commands", "s", "-"], LOOP)),
        expected
    );
    assert_eq!(
        ok_text(&emu_pipe(&["--debug", "--commands", "s", "-"], LOOP)),
        expected
    );
    let dir = ScratchDir::new("stdin-script", &[("-", "s\n")]);
    let script = dir.file("-");
    let script = script.to_str().unwrap();
    assert_eq!(
        ok_text(&emu_pipe(&["--script", script, "-"], LOOP)),
        expected
    );
    assert_eq!(
        ok_text(&emu_pipe(&["--debug", "--script", script, "-"], LOOP)),
        expected
    );
}

#[test]
fn script_dash_reads_debugger_commands_from_stdin() {
    let file = programs_dir().join("ex_loop.s");
    let file = file.to_str().unwrap();
    let out = ok_text(&emu_pipe(&["--script", "-", file], "s\nregs\n"));
    assert!(
        out.starts_with(
            "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\nr0=0\nr1=5\n"
        ),
        "{out}"
    );
    assert!(!out.contains("recant-emu>"), "{out}");
    let (stdout, stderr) = fail_output(&emu_pipe(&["--script", "-", file], "s\nbogus\ns\n"));
    assert_eq!(stdout.matches("stepped").count(), 1, "{stdout}");
    assert!(
        stderr.contains("stdin:2: invalid command or arguments for 'bogus'"),
        "{stderr}"
    );
}

#[test]
fn double_dash_dash_is_a_file_named_dash() {
    let dir = ScratchDir::new("stdin-dash", &[("-", LOOP)]);
    let out = ok_text(&emu_in(Some(dir.path()), &["--json", "--", "-"], b""));
    assert!(out.starts_with(LOOP_JSON), "{out}");
    let out = ok_text(&emu_in(
        Some(dir.path()),
        &["--debug", "--", "-"],
        b"s\nc\n",
    ));
    assert!(out.contains("stepped 1 at pc=1 (top)"), "{out}");
    let out = ok_text(&emu_in(
        Some(dir.path()),
        &["--script", "-", "--", "-"],
        b"s\n",
    ));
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
    let help = ok_text(&emu_pipe(&["--help"], ""));
    assert!(help.contains("FILE.s | -"), "{help}");
    assert!(help.contains("read the assembly from stdin"), "{help}");
    assert!(help.contains("or stdin for -"), "{help}");
    assert!(help.contains("[--script FILE | --commands STR]"), "{help}");
    assert!(help.contains("--commands STR"), "{help}");
}

#[test]
fn clean_program_passes_every_mode() {
    let file = programs_dir().join("ex_loop.s");
    let file = file.to_str().unwrap();
    for mode in MODES {
        let mode: Vec<&str> = mode
            .iter()
            .map(|&a| if a == "where" { "where; q" } else { a })
            .collect();
        let plain = passes(&with(&mode, &[file]), "");
        let gated = passes(&with(&mode, &["--zero-burn", file]), "");
        assert_eq!(plain, gated, "{mode:?}");
        let piped = passes(&with(&mode, &["--zero-burn", "-"]), LOOP);
        assert!(!piped.is_empty(), "{mode:?}");
    }
    let json = passes(&["--json", "--zero-burn", "-"], LOOP);
    assert!(json.contains(r#""regs":{"r2":15}"#), "{json}");
}

#[test]
fn one_unreachable_burn_is_refused_in_every_mode() {
    let dir = ScratchDir::new("zero-burn-one", &[("one.s", ONE_BURN)]);
    let file = dir.file("one.s");
    let file = file.to_str().unwrap();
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
    let dir = ScratchDir::new("zero-burn-two", &[("two.s", TWO_BURNS)]);
    let file = dir.file("two.s");
    let file = file.to_str().unwrap();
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
    let run = passes(&["--json", "-"], TWO_BURNS);
    assert!(run.contains(r#""mode":"run""#), "{run}");
    let listing = passes(&["--disasm", "-"], TWO_BURNS);
    assert_eq!(listing.matches("BURN").count(), 2, "{listing}");
}

#[test]
fn help_documents_the_gate() {
    let help = passes(&["--help"], "");
    assert!(help.contains("[--zero-burn]"), "{help}");
    assert!(help.contains("  --zero-burn      refuse"), "{help}");
    assert!(help.contains("[--script FILE | --commands STR]"), "{help}");
    assert!(help.contains("FILE.s | -"), "{help}");
}
