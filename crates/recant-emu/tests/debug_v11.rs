#![doc = "Debugger v11 tests: the burns, parks and io[/x|u|d|b] inspection commands."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, Session, run_command_string, run_commands};
use recant_emu::machine::Machine;

const PLAIN: &str = "\
        ADDI r2, 1
        ADDI r2, 1
        HALT
";

const BURNS: &str = "\
        ADDI r1, 77
first:  BURN r1
        HALT
        BURN r5
late:
tail:   .word 0x6cc00000
";

const PARKS: &str = "\
        ADDI r1, 1
        PARK r2
up:     WAKE r2
        ADDI r1, 1
pz:
again:  PARKZ r3
        WAKEZ r3
        HALT
        PARK r31
";

const STREAMS: &str = "\
.input 0xffffffff, 10, 0
start:  IN_EXCH r1
        OUT_COMMIT r1
        IN_EXCH r2
        OUT_COMMIT r2
        HALT
";

const ONES: &str = "0b11111111111111111111111111111111";
const ZEROS: &str = "0b00000000000000000000000000000000";
const TEN: &str = "0b00000000000000000000000000001010";

fn inline(source: &str, max_steps: u64) -> Session {
    Session::from_program(assemble(source).unwrap(), max_steps)
}

fn run(session: &mut Session, commands: &str) -> Result<String, String> {
    let mut out = Vec::new();
    run_command_string(session, commands, &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

fn ok(session: &mut Session, commands: &str) -> String {
    run(session, commands).unwrap_or_else(|error| panic!("{commands}: {error}"))
}

fn err(session: &mut Session, commands: &str) -> String {
    let error = run(session, commands).expect_err(commands);
    error.strip_prefix("--commands:1: ").unwrap().to_string()
}

fn snapshot(session: &Session) -> (Machine, i128) {
    (session.machine().clone(), session.position())
}

fn observed(session: &mut Session) -> ((Machine, i128), String, String) {
    (
        snapshot(session),
        ok(session, "status"),
        ok(session, "diff prev"),
    )
}

fn interactive(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "stdin", true).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn burns_reports_a_program_without_any() {
    assert_eq!(ok(&mut inline(PLAIN, 100), "burns"), "no burns\n");
    assert_eq!(ok(&mut inline(PARKS, 100), "burns"), "no burns\n");
    assert_eq!(ok(&mut inline(STREAMS, 100), "burns"), "no burns\n");
}

#[test]
fn burns_lists_a_single_labelled_burn() {
    let mut s = inline("ADDI r1, 3\nhot: BURN r1\nHALT\n", 100);
    assert_eq!(ok(&mut s, "burns"), "pc=1 (hot) | BURN r1\n");
}

#[test]
fn burns_lists_unreachable_and_raw_word_burns_in_pc_order() {
    let mut s = inline(BURNS, 100);
    let expected = "pc=1 (first) | BURN r1\n\
                    pc=3 | BURN r5\n\
                    pc=4 (late, tail) | BURN r6\n";
    assert_eq!(ok(&mut s, "burns"), expected);
    assert_eq!(
        ok(&mut s, "burn"),
        "burn at pc=1 (first) after 2 steps | machine pc=2\n"
    );
    assert_eq!(ok(&mut s, "burns"), expected);
    ok(&mut s, "c");
    assert_eq!(s.machine().pc, 2);
    assert_eq!(ok(&mut s, "burns"), expected);
    let mut illegal = inline("ADDI r1, 1\n.word 0x6cc00001\nHALT\n", 100);
    assert_eq!(ok(&mut illegal, "burns"), "no burns\n");
}

#[test]
fn parks_reports_a_program_without_any() {
    assert_eq!(ok(&mut inline(PLAIN, 100), "parks"), "no parks\n");
    assert_eq!(ok(&mut inline(BURNS, 100), "parks"), "no parks\n");
}

#[test]
fn parks_lists_all_four_opcodes_in_pc_order() {
    let mut s = inline(PARKS, 100);
    let expected = "pc=1 | PARK r2\n\
                    pc=2 (up) | WAKE r2\n\
                    pc=4 (again, pz) | PARKZ r3\n\
                    pc=5 | WAKEZ r3\n\
                    pc=7 | PARK r31\n";
    assert_eq!(ok(&mut s, "parks"), expected);
    ok(&mut s, "park; park");
    assert_eq!(ok(&mut s, "parks"), expected);
    for (source, line) in [
        ("PARK r1\nHALT\n", "pc=0 | PARK r1\n"),
        ("HALT\nw: WAKE r4\n", "pc=1 (w) | WAKE r4\n"),
        ("z: PARKZ r9\nHALT\n", "pc=0 (z) | PARKZ r9\n"),
        ("HALT\nHALT\nWAKEZ r7\n", "pc=2 | WAKEZ r7\n"),
    ] {
        assert_eq!(ok(&mut inline(source, 100), "parks"), line, "{source}");
    }
}

#[test]
fn io_shows_empty_streams_in_every_format() {
    let mut s = inline(PLAIN, 100);
    for command in ["io", "io/x", "io/u", "io/d", "io/b"] {
        assert_eq!(
            ok(&mut s, command),
            "input (0): (empty)\noutput (0): (empty)\n",
            "{command}"
        );
    }
}

#[test]
fn io_formats_negative_and_high_bit_words() {
    let mut s = inline(STREAMS, 100);
    let empty = "output (0): (empty)\n";
    assert_eq!(ok(&mut s, "io"), format!("input (3): -1, 10, 0\n{empty}"));
    assert_eq!(ok(&mut s, "io/d"), ok(&mut s, "io"));
    assert_eq!(
        ok(&mut s, "io/x"),
        format!("input (3): 0xffffffff, 0x0000000a, 0x00000000\n{empty}")
    );
    assert_eq!(
        ok(&mut s, "io/u"),
        format!("input (3): 4294967295, 10, 0\n{empty}")
    );
    assert_eq!(
        ok(&mut s, "io/b"),
        format!("input (3): {ONES}, {TEN}, {ZEROS}\n{empty}")
    );
}

#[test]
fn io_follows_in_exch_and_out_commit() {
    let mut s = inline(STREAMS, 100);
    ok(&mut s, "s");
    assert_eq!(ok(&mut s, "io"), "input (2): 10, 0\noutput (0): (empty)\n");
    ok(&mut s, "s");
    assert_eq!(ok(&mut s, "io"), "input (2): 10, 0\noutput (1): -1\n");
    assert_eq!(
        ok(&mut s, "io/x"),
        "input (2): 0x0000000a, 0x00000000\noutput (1): 0xffffffff\n"
    );
    assert_eq!(
        ok(&mut s, "io/u"),
        "input (2): 10, 0\noutput (1): 4294967295\n"
    );
    ok(&mut s, "s 2");
    assert_eq!(ok(&mut s, "io"), "input (1): 0\noutput (2): -1, 10\n");
    assert_eq!(
        ok(&mut s, "io/b"),
        format!("input (1): {ZEROS}\noutput (2): {ONES}, {TEN}\n")
    );
    let blocked = ok(&mut s, "sb");
    assert!(blocked.contains("THorizon"), "{blocked}");
    assert_eq!(ok(&mut s, "io"), "input (1): 0\noutput (2): -1, 10\n");
}

#[test]
fn io_restores_streams_after_reset_and_goto() {
    let initial = "input (3): -1, 10, 0\noutput (0): (empty)\n";
    let consumed = "input (1): 0\noutput (2): -1, 10\n";
    let mut s = inline(STREAMS, 100);
    ok(&mut s, "s; mark one; s 3");
    assert_eq!(ok(&mut s, "io"), consumed);
    ok(&mut s, "reset");
    assert_eq!(ok(&mut s, "io"), initial);
    ok(&mut s, "goto 4");
    assert_eq!(ok(&mut s, "io"), consumed);
    ok(&mut s, "goto init");
    assert_eq!(ok(&mut s, "io"), initial);
    ok(&mut s, "goto prev");
    assert_eq!(ok(&mut s, "io"), consumed);
    ok(&mut s, "goto @one");
    assert_eq!(ok(&mut s, "io"), "input (2): 10, 0\noutput (0): (empty)\n");
    assert_eq!(
        ok(&mut s, "io/x"),
        "input (2): 0x0000000a, 0x00000000\noutput (0): (empty)\n"
    );
}

#[test]
fn burns_parks_and_io_only_inspect() {
    for source in [BURNS, PARKS, STREAMS] {
        let mut s = inline(source, 100);
        ok(&mut s, "display r1; display/x r2; s 2");
        let before = observed(&mut s);
        for command in ["burns", "parks", "io", "io/x", "io/u", "io/d", "io/b"] {
            let shown = ok(&mut s, command);
            assert!(!shown.contains("displays:\n"), "{command}: {shown}");
            assert_eq!(observed(&mut s), before, "{command}");
        }
    }
}

#[test]
fn burns_parks_and_io_do_not_repeat_on_an_empty_line() {
    let mut s = inline(STREAMS, 100);
    let text = interactive(&mut s, "s\nburns\n\nparks\n\nio\n\nio/x\n");
    assert_eq!(s.position(), 4);
    assert_eq!(text.matches("no burns\n").count(), 1, "{text}");
    assert_eq!(text.matches("no parks\n").count(), 1, "{text}");
    assert_eq!(text.matches("input (").count(), 2, "{text}");
    assert!(text.contains("input (1): 0\noutput (1): -1\n"), "{text}");
    assert!(
        text.contains("input (1): 0x00000000\noutput (2): 0xffffffff, 0x0000000a\n"),
        "{text}"
    );
    let mut alone = inline(STREAMS, 100);
    let text = interactive(&mut alone, "burns\n\nparks\n\nio\n\nio/x\n\n");
    assert_eq!(alone.position(), 0);
    assert_eq!(text.matches("input (3):").count(), 2, "{text}");
}

#[test]
fn burns_parks_and_io_reject_bad_forms_and_keep_the_previous_state() {
    let mut s = inline(STREAMS, 100);
    ok(&mut s, "s 2");
    let before = observed(&mut s);
    let format = |spec: &str| format!("invalid io format '/{spec}': expected /x, /u, /d or /b");
    let usage = |name: &str| format!("invalid command or arguments for '{name}' (see help)");
    for (command, message) in [
        ("burns 1", usage("burns")),
        ("burns a b", usage("burns")),
        ("parks 1", usage("parks")),
        ("parks r1", usage("parks")),
        ("io 1", usage("io")),
        ("io/x 1", usage("io/x")),
        ("io/d input", usage("io/d")),
        ("burns/x", usage("burns/x")),
        ("burns/", usage("burns/")),
        ("parks/x", usage("parks/x")),
        ("parks/b 1", usage("parks/b")),
        ("io/z", format("z")),
        ("io/", format("")),
        ("io/xx", format("xx")),
        ("io/X", format("X")),
        ("io/x/u", format("x/u")),
        ("io/z 1", format("z")),
        ("BURNS", usage("BURNS")),
        ("PARKS", usage("PARKS")),
        ("IO", usage("IO")),
        ("IO/X", usage("IO/X")),
        ("Io/x", usage("Io/x")),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(STREAMS, 100);
    let text = interactive(&mut failing, "s\nio/z\n\nburns 1\n\nparks/x\n\n");
    assert_eq!(failing.position(), 4);
    for message in [format("z"), usage("burns"), usage("parks/x")] {
        assert!(text.contains(&format!("error: {message}\n")), "{text}");
    }
}

#[test]
fn help_documents_v11_commands_in_aligned_columns() {
    let rows: Vec<_> = HELP.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for row in &rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    for (name, text) in [
        ("burns", "list every BURN in the program"),
        (
            "parks",
            "list every PARK, WAKE, PARKZ and WAKEZ in the program",
        ),
        ("io[/x|u|d|b]", "show the remaining input and the output"),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert!(row[column..].starts_with(text), "{row}");
    }
    assert!(HELP.contains("burns, parks and io only inspect"));
    assert_eq!(ok(&mut inline(PLAIN, 100), "help"), HELP);
}

fn emu(args: &[&str], program: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(program.as_bytes()).unwrap();
    drop(pipe);
    child.wait_with_output().unwrap()
}

fn emu_ok(args: &[&str], program: &str) -> String {
    let output = emu(args, program);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && stderr.is_empty(), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cli_commands_run_burns_parks_and_io_on_a_stdin_program() {
    let commands = "burns; parks; io; io/x; s 2; io/u; io/d; io/b; reset; io";
    let out = emu_ok(
        &["--debug", "--commands", commands, "--input", "-1,10,0"],
        STREAMS,
    );
    let expected = format!(
        "no burns\n\
         no parks\n\
         input (3): -1, 10, 0\n\
         output (0): (empty)\n\
         input (3): 0xffffffff, 0x0000000a, 0x00000000\n\
         output (0): (empty)\n\
         F pc=0 IN_EXCH r1 | pc=1 | r1: 0 -> -1 | in: -1\n\
         F pc=1 OUT_COMMIT r1 | pc=2 | out: -1\n\
         stepped 2 at pc=2\n\
         input (2): 10, 0\n\
         output (1): 4294967295\n\
         input (2): 10, 0\n\
         output (1): -1\n\
         input (2): {TEN}, {ZEROS}\n\
         output (1): {ONES}\n\
         reset to pc=0 (start)\n\
         input (3): -1, 10, 0\n\
         output (0): (empty)\n"
    );
    assert_eq!(out, expected);
    let replaced = emu_ok(
        &["--commands", "io/x; io", "--input", "0xffffffff,7"],
        STREAMS,
    );
    assert_eq!(
        replaced,
        "input (2): 0xffffffff, 0x00000007\noutput (0): (empty)\n\
         input (2): -1, 7\noutput (0): (empty)\n"
    );
    let emptied = emu_ok(&["--commands", "io", "--input", ""], STREAMS);
    assert_eq!(emptied, "input (0): (empty)\noutput (0): (empty)\n");
    let listed = emu_ok(&["--debug", "--commands", "burns; parks"], BURNS);
    assert_eq!(
        listed,
        "pc=1 (first) | BURN r1\npc=3 | BURN r5\npc=4 (late, tail) | BURN r6\nno parks\n"
    );
    assert_eq!(
        emu_ok(&["--commands", "parks; burns"], PARKS),
        "pc=1 | PARK r2\npc=2 (up) | WAKE r2\npc=4 (again, pz) | PARKZ r3\n\
         pc=5 | WAKEZ r3\npc=7 | PARK r31\nno burns\n"
    );
    for (commands, message) in [
        (
            "s; io/z",
            "--commands:2: invalid io format '/z': expected /x, /u, /d or /b",
        ),
        (
            "io/",
            "--commands:1: invalid io format '/': expected /x, /u, /d or /b",
        ),
        (
            "burns 1",
            "--commands:1: invalid command or arguments for 'burns' (see help)",
        ),
        (
            "parks; parks/x",
            "--commands:2: invalid command or arguments for 'parks/x' (see help)",
        ),
        (
            "IO/X",
            "--commands:1: invalid command or arguments for 'IO/X' (see help)",
        ),
    ] {
        let failed = emu(&["--commands", commands], STREAMS);
        assert!(!failed.status.success(), "{commands}");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(message), "{commands}: {stderr}");
    }
}
