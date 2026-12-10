#![doc = "Debugger v10 tests: goto init and goto now, labels, status, and the /x, /u, /d and /b formats of regs and mem."]

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::{env, fs, process};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, Session, run_command_string, run_commands};
use recant_emu::machine::Machine;

const HORIZON: &str = "\
        ADDI r2, 1
        ADDI r2, 1
        ADDI r2, 1
        ADDI r1, 77
        BURN r1
        ADDI r2, 1
        ADDI r2, 1
        HALT
";

const LABELLED: &str = "\
.mem 20
.reg r3, 2
start:
main:   ADDI r1, -1
        EXCH r1, [r3]
loop:   ADDI r1, -2
        ADDI r2, 5
        HALT
end:
";

const ONES: &str = "0b11111111111111111111111111111111";
const ZEROS: &str = "0b00000000000000000000000000000000";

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

fn status_line(session: &mut Session, field: &str) -> String {
    let status = ok(session, "status");
    let line = status.lines().find(|line| line.starts_with(field));
    line.unwrap_or_else(|| panic!("{field}: {status}"))
        .to_string()
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

#[test]
fn goto_init_travels_to_step_zero_like_goto_zero() {
    let mut fresh = inline(HORIZON, 100);
    assert_eq!(ok(&mut fresh, "goto init"), "at step 0 | pc=0\n");
    assert_eq!(
        status_line(&mut fresh, "previous"),
        "previous: step 0 | pc=0"
    );
    let mut s = inline(HORIZON, 100);
    ok(&mut s, "s 3");
    assert_eq!(ok(&mut s, "goto init"), "at step 0 | pc=0\n");
    assert_eq!(snapshot(&s), snapshot(&inline(HORIZON, 100)));
    assert_eq!(ok(&mut s, "diff prev"), "pc: 3 -> 0\nr2: 3 -> 0\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 3 | pc=3\n");
    let mut below = inline(".dir bwd\n.pc 2\n.reg r1, 1\nHALT\nADDI r1, 1\nHALT\n", 100);
    ok(&mut below, "sb");
    assert_eq!(below.position(), -1);
    assert_eq!(ok(&mut below, "goto init"), "at step 0 | pc=2\n");
    assert_eq!(
        status_line(&mut below, "previous"),
        "previous: step -1 | pc=1"
    );
    let mut labelled = inline(LABELLED, 100);
    assert_eq!(
        ok(&mut labelled, "s 2; goto init").lines().last().unwrap(),
        "at step 0 | pc=0 (main, start)"
    );
}

#[test]
fn goto_init_replays_across_a_burn_and_shows_displays() {
    let mut s = inline(HORIZON, 100);
    let shown = ok(&mut s, "display r2; s 7; goto init");
    assert!(
        shown.ends_with("at step 0 | pc=0\ndisplays:\n  1: r2 = 0 (0x00000000)\n"),
        "{shown}"
    );
    assert_eq!(snapshot(&s), snapshot(&inline(HORIZON, 100)));
    assert_eq!(ok(&mut s, "diff prev"), "pc: 7 -> 0\nr2: 5 -> 0\n");
    assert_eq!(status_line(&mut s, "previous"), "previous: step 7 | pc=7");
    assert_eq!(
        ok(&mut s, "goto prev"),
        "at step 7 | pc=7\ndisplays:\n  1: r2 = 5 (0x00000005)\n"
    );
}

#[test]
fn goto_init_follows_the_step_limit_rules_of_goto_zero() {
    let (mut init, mut zero) = (inline(HORIZON, 100), inline(HORIZON, 100));
    for s in [&mut init, &mut zero] {
        ok(s, "s 7; steps 1");
    }
    let stopped = ok(&mut init, "goto init");
    assert_eq!(stopped, "step limit reached after 1 steps at pc=6\n");
    assert_eq!(ok(&mut zero, "goto 0"), stopped);
    assert_eq!(snapshot(&init), snapshot(&zero));
    assert_eq!(ok(&mut init, "status"), ok(&mut zero, "status"));
    assert_eq!(
        status_line(&mut init, "previous"),
        "previous: step 7 | pc=7"
    );

    let mut s = inline(HORIZON, 100);
    ok(&mut s, "s 7; steps 3");
    let previous = ok(&mut s, "diff prev");
    let before = snapshot(&s);
    assert_eq!(
        ok(&mut s, "goto 4"),
        "step limit reached after 0 steps at pc=7\n"
    );
    assert_eq!(snapshot(&s), before);
    assert_eq!(ok(&mut s, "diff prev"), previous);
    assert_eq!(status_line(&mut s, "previous"), "previous: step 0 | pc=0");
    assert_eq!(ok(&mut s, "goto init"), "at step 0 | pc=0\n");
    assert_eq!(status_line(&mut s, "previous"), "previous: step 7 | pc=7");
    assert_eq!(ok(&mut s, "diff prev"), "pc: 7 -> 0\nr2: 5 -> 0\n");
}

#[test]
fn goto_now_is_a_zero_step_stop_that_records_the_previous_state() {
    let mut s = inline(HORIZON, 100);
    let shown = ok(
        &mut s,
        "display r2; display/x pc; disable d 2; s 3; goto now",
    );
    assert!(
        shown.ends_with("at step 3 | pc=3\ndisplays:\n  1: r2 = 3 (0x00000003)\n"),
        "{shown}"
    );
    assert_eq!(s.position(), 3);
    assert_eq!(ok(&mut s, "diff prev"), "no changes from previous state\n");
    assert_eq!(status_line(&mut s, "previous"), "previous: step 3 | pc=3");
    let totals = status_line(&mut s, "executed");
    assert_eq!(totals, "executed: 3 (3 forward, 0 backward)");
    let mut twin = inline(HORIZON, 100);
    ok(&mut twin, "s 3");
    assert_eq!(ok(&mut twin, "goto 3"), "at step 3 | pc=3\n");
    assert_eq!(
        ok(&mut s, "goto now"),
        "at step 3 | pc=3\ndisplays:\n  1: r2 = 3 (0x00000003)\n"
    );
    assert_eq!(snapshot(&s), snapshot(&twin));

    let mut fresh = inline(HORIZON, 100);
    assert_eq!(status_line(&mut fresh, "previous"), "previous: none");
    assert_eq!(ok(&mut fresh, "goto now"), "at step 0 | pc=0\n");
    assert_eq!(
        status_line(&mut fresh, "previous"),
        "previous: step 0 | pc=0"
    );

    let mut below = inline(".dir bwd\n.pc 2\n.reg r1, 1\nHALT\nADDI r1, 1\nHALT\n", 100);
    ok(&mut below, "sb");
    assert_eq!(ok(&mut below, "goto now"), "at step -1 | pc=1\n");
    assert_eq!(below.position(), -1);
    assert_eq!(
        status_line(&mut below, "previous"),
        "previous: step -1 | pc=1"
    );
}

#[test]
fn goto_rejects_bad_targets_without_changing_the_previous_state() {
    let mut s = inline(HORIZON, 100);
    ok(&mut s, "s 4");
    let before = (snapshot(&s), ok(&mut s, "status"));
    for (command, message) in [
        ("goto -1", "invalid step number '-1'"),
        ("goto INIT", "invalid step number 'INIT'"),
        ("goto Now", "invalid step number 'Now'"),
        ("goto initial", "invalid step number 'initial'"),
        ("goto @init", "no mark named 'init'"),
        ("goto @now", "no mark named 'now'"),
        (
            "goto init now",
            "invalid command or arguments for 'goto' (see help)",
        ),
        (
            "goto now 1",
            "invalid command or arguments for 'goto' (see help)",
        ),
        ("goto", "invalid command or arguments for 'goto' (see help)"),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!((snapshot(&s), ok(&mut s, "status")), before, "{command}");
    }
}

#[test]
fn labels_lists_by_pc_then_name_with_the_instruction() {
    let mut s = inline(LABELLED, 100);
    let expected = "main: pc=0 | ADDI r1, -1\n\
                    start: pc=0 | ADDI r1, -1\n\
                    loop: pc=2 | ADDI r1, -2\n\
                    end: pc=5 | <outside program>\n";
    assert_eq!(ok(&mut s, "labels"), expected);
    ok(&mut s, "s 3");
    let before = (snapshot(&s), ok(&mut s, "status"));
    assert_eq!(ok(&mut s, "labels"), expected);
    assert_eq!((snapshot(&s), ok(&mut s, "status")), before);
    assert_eq!(ok(&mut inline(HORIZON, 100), "labels"), "no labels\n");
    let mut reversed = inline("z: ADDI r1, 1\na: ADDI r1, 2\nm: HALT\n", 100);
    assert_eq!(
        ok(&mut reversed, "labels"),
        "z: pc=0 | ADDI r1, 1\na: pc=1 | ADDI r1, 2\nm: pc=2 | HALT\n"
    );
}

#[test]
fn status_summarizes_a_fresh_session() {
    let mut s = inline(LABELLED, 100);
    assert_eq!(
        ok(&mut s, "status"),
        "position: step 0 | F pc=0 (main, start) | ADDI r1, -1\n\
         step limit: 100 (initial 100)\n\
         previous: none\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 0\n\
         marks: 0\n\
         executed: 0 (0 forward, 0 backward)\n"
    );
    let where_line = ok(&mut s, "where");
    assert_eq!(
        status_line(&mut s, "position"),
        format!("position: {}", where_line.trim_end())
    );
}

#[test]
fn status_counts_points_displays_marks_limit_and_steps() {
    let mut s = inline(LABELLED, 100);
    ok(
        &mut s,
        "b 2; b 3 if r1 == 0; w r1; w mem[2]; w r2; display r1; display/x r2; mark a",
    );
    assert_eq!(
        lines(&ok(&mut s, "status"))[3..7],
        [
            "breakpoints: 2",
            "watchpoints: 3",
            "displays: 2",
            "marks: 1"
        ]
    );
    ok(
        &mut s,
        "disable b 3; disable w 0; disable w 2; disable d 2; steps 50; s 2; sb; mark b",
    );
    assert_eq!(
        ok(&mut s, "status"),
        "position: step 1 | F pc=1 | EXCH r1, [r3]\n\
         step limit: 50 (initial 100)\n\
         previous: step 2 | pc=2 (loop)\n\
         breakpoints: 2 (1 disabled)\n\
         watchpoints: 3 (2 disabled)\n\
         displays: 2 (1 disabled)\n\
         marks: 2\n\
         executed: 3 (2 forward, 1 backward)\n"
    );
    ok(
        &mut s,
        "disable b 2; disable w 1; disable d 1; unmark a; steps reset",
    );
    assert_eq!(
        lines(&ok(&mut s, "status"))[1..7],
        [
            "step limit: 100 (initial 100)",
            "previous: step 2 | pc=2 (loop)",
            "breakpoints: 2 (2 disabled)",
            "watchpoints: 3 (3 disabled)",
            "displays: 2 (2 disabled)",
            "marks: 1"
        ]
    );
    ok(
        &mut s,
        "enable b 2; enable b 3; enable w 0; enable w 1; enable w 2; enable d 1; enable d 2; \
         db 2; dw 0; undisplay 1",
    );
    assert_eq!(
        lines(&ok(&mut s, "status"))[3..6],
        ["breakpoints: 1", "watchpoints: 2", "displays: 1"]
    );
    ok(&mut s, "reset");
    assert_eq!(
        ok(&mut s, "status"),
        "position: step 0 | F pc=0 (main, start) | ADDI r1, -1\n\
         step limit: 100 (initial 100)\n\
         previous: step 1 | pc=1\n\
         breakpoints: 1\n\
         watchpoints: 2\n\
         displays: 1\n\
         marks: 1\n\
         executed: 0 (0 forward, 0 backward)\n"
    );
}

#[test]
fn status_shows_a_position_outside_the_program_and_a_backward_direction() {
    let mut outside = inline(".pc 9\nHALT\n", 100);
    assert_eq!(
        status_line(&mut outside, "position"),
        "position: step 0 | F pc=9 | <outside program>"
    );
    let mut backward = inline(".dir bwd\n.pc 2\n.reg r1, 1\nHALT\nADDI r1, 1\nHALT\n", 100);
    ok(&mut backward, "sb");
    assert_eq!(
        status_line(&mut backward, "position"),
        "position: step -1 | B pc=1 | ADDI r1, 1"
    );
    assert_eq!(
        status_line(&mut backward, "executed"),
        "executed: 1 (0 forward, 1 backward)"
    );
}

#[test]
fn regs_formats_every_register_with_negative_values() {
    let mut s = inline(LABELLED, 100);
    ok(&mut s, "s 4");
    let before = (snapshot(&s), ok(&mut s, "status"));
    let plain = ok(&mut s, "regs");
    assert_eq!(lines(&plain).len(), 32);
    assert_eq!(lines(&plain)[..4], ["r0=0", "r1=-2", "r2=5", "r3=2"]);
    assert_eq!(lines(&plain)[31], "r31=0");
    assert_eq!(ok(&mut s, "regs/d"), plain);
    let hex = ok(&mut s, "regs/x");
    assert_eq!(
        lines(&hex)[..4],
        [
            "r0=0x00000000",
            "r1=0xfffffffe",
            "r2=0x00000005",
            "r3=0x00000002"
        ]
    );
    let unsigned = ok(&mut s, "regs/u");
    assert_eq!(
        lines(&unsigned)[..4],
        ["r0=0", "r1=4294967294", "r2=5", "r3=2"]
    );
    let binary = ok(&mut s, "regs/b");
    assert_eq!(lines(&binary)[0], format!("r0={ZEROS}"));
    assert_eq!(lines(&binary)[1], "r1=0b11111111111111111111111111111110");
    assert_eq!(lines(&binary)[2], "r2=0b00000000000000000000000000000101");
    for text in [&hex, &unsigned, &binary] {
        assert_eq!(lines(text).len(), 32);
    }
    assert_eq!((snapshot(&s), ok(&mut s, "status")), before);
}

#[test]
fn regs_always_shows_r0_as_zero() {
    let mut program = assemble(LABELLED).unwrap();
    program.machine.regs[0] = 0xdead_beef;
    let mut s = Session::from_program(program, 100);
    for (command, expected) in [
        ("regs", "r0=0".to_string()),
        ("regs/d", "r0=0".into()),
        ("regs/u", "r0=0".into()),
        ("regs/x", "r0=0x00000000".into()),
        ("regs/b", format!("r0={ZEROS}")),
    ] {
        assert_eq!(lines(&ok(&mut s, command))[0], expected, "{command}");
    }
}

#[test]
fn mem_formats_data_words_with_the_same_ranges_as_plain_mem() {
    let mut s = inline(LABELLED, 100);
    ok(&mut s, "s 4");
    let before = (snapshot(&s), ok(&mut s, "status"));
    let plain = ok(&mut s, "mem");
    assert_eq!(lines(&plain).len(), 16);
    assert_eq!(
        lines(&plain)[..4],
        ["mem[0]=0", "mem[1]=0", "mem[2]=-1", "mem[3]=0"]
    );
    assert_eq!(lines(&plain)[15], "mem[15]=0");
    assert_eq!(ok(&mut s, "mem/d"), plain);
    assert_eq!(ok(&mut s, "mem 2 1"), "mem[2]=-1\n");
    assert_eq!(ok(&mut s, "mem/d 2 1"), "mem[2]=-1\n");
    assert_eq!(ok(&mut s, "mem/x 2 1"), "mem[2]=0xffffffff\n");
    assert_eq!(ok(&mut s, "mem/u 2 1"), "mem[2]=4294967295\n");
    assert_eq!(ok(&mut s, "mem/b 2 1"), format!("mem[2]={ONES}\n"));
    assert_eq!(
        ok(&mut s, "mem/x 1 3"),
        "mem[1]=0x00000000\nmem[2]=0xffffffff\nmem[3]=0x00000000\n"
    );
    assert_eq!(ok(&mut s, "mem/u 0x12"), "mem[18]=0\nmem[19]=0\n");
    assert_eq!(ok(&mut s, "mem 18"), "mem[18]=0\nmem[19]=0\n");
    assert_eq!(lines(&ok(&mut s, "mem/x")).len(), 16);
    assert_eq!(lines(&ok(&mut s, "mem/b 3")).len(), 16);
    assert_eq!(lines(&ok(&mut s, "mem/x 0 20")).len(), 20);
    for command in [
        "mem 20",
        "mem/x 20",
        "mem/u 20",
        "mem/d 20",
        "mem/b 20",
        "mem/x 5 0",
    ] {
        assert_eq!(ok(&mut s, command), "no data words\n", "{command}");
    }
    assert_eq!((snapshot(&s), ok(&mut s, "status")), before);
    let mut empty = inline(".mem 0\nHALT\n", 100);
    assert_eq!(ok(&mut empty, "mem/x"), "no data words\n");
}

#[test]
fn inspection_errors_are_clear_and_keep_the_previous_state() {
    let mut s = inline(LABELLED, 100);
    ok(&mut s, "s 4");
    let before = (snapshot(&s), ok(&mut s, "status"), ok(&mut s, "diff prev"));
    let format = |name: &str, spec: &str| {
        format!("invalid {name} format '/{spec}': expected /x, /u, /d or /b")
    };
    let usage = |name: &str| format!("invalid command or arguments for '{name}' (see help)");
    for (command, message) in [
        ("labels extra", usage("labels")),
        ("labels a b", usage("labels")),
        ("labels/x", usage("labels/x")),
        ("status extra", usage("status")),
        ("status 1 2", usage("status")),
        ("status/x", usage("status/x")),
        ("regs 1", usage("regs")),
        ("regs r1", usage("regs")),
        ("regs/x r1", usage("regs/x")),
        ("regs/d 1 2", usage("regs/d")),
        ("regs/", format("regs", "")),
        ("regs/o", format("regs", "o")),
        ("regs/xx", format("regs", "xx")),
        ("regs/X", format("regs", "X")),
        ("regs/x/u", format("regs", "x/u")),
        ("regs/o r1", format("regs", "o")),
        ("mem/", format("mem", "")),
        ("mem/o", format("mem", "o")),
        ("mem/xx", format("mem", "xx")),
        ("mem/o 0 1", format("mem", "o")),
        ("mem/ 0 1 2", format("mem", "")),
        ("mem 0 1 2", usage("mem")),
        ("mem/x 0 1 2", usage("mem/x")),
        ("mem 21", "memory start is out of bounds".into()),
        ("mem/x 21", "memory start is out of bounds".into()),
        ("mem/b 99 1", "memory start is out of bounds".into()),
        ("mem 18 3", "memory range is out of bounds".into()),
        ("mem/u 18 3", "memory range is out of bounds".into()),
        ("mem/d 0 21", "memory range is out of bounds".into()),
        ("mem 0 x", "invalid memory length 'x'".into()),
        ("mem/x 0 -1", "invalid memory length '-1'".into()),
        ("mem/x -1", "invalid memory address '-1'".into()),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        let after = (snapshot(&s), ok(&mut s, "status"), ok(&mut s, "diff prev"));
        assert_eq!(after, before, "{command}");
    }
    assert!(run(&mut s, "mem/x bogus").is_err());
    for command in [
        "labels",
        "status",
        "regs",
        "regs/x",
        "regs/u",
        "regs/d",
        "regs/b",
        "mem",
        "mem/x",
        "mem/u 2",
        "mem/d 2 1",
        "mem/b 2 1",
    ] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains("displays:\n"), "{command}: {shown}");
        let after = (snapshot(&s), ok(&mut s, "status"), ok(&mut s, "diff prev"));
        assert_eq!(after, before, "{command}");
    }
}

#[test]
fn inspection_commands_show_no_displays_and_do_not_repeat() {
    let mut s = inline(HORIZON, 100);
    ok(&mut s, "display r2");
    for command in ["labels", "status", "regs/x", "mem/x"] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains("displays:\n"), "{command}: {shown}");
    }
    let mut out = Vec::new();
    run_commands(
        &mut s,
        Cursor::new("s\nlabels\n\nstatus\n\nregs/x\n\nmem/x\n\ngoto now\n\n"),
        &mut out,
        "stdin",
        true,
    )
    .unwrap();
    assert_eq!(s.position(), 6);
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.matches("no labels\n").count(), 1, "{text}");
    assert_eq!(text.matches("position: step").count(), 1, "{text}");
    assert_eq!(text.matches("r31=0x00000000\n").count(), 1, "{text}");
    assert_eq!(text.matches("mem[15]=0x00000000\n").count(), 1, "{text}");
    assert_eq!(text.matches("at step 5 | pc=5\n").count(), 1, "{text}");
    let mut failing = inline(HORIZON, 100);
    let mut out = Vec::new();
    run_commands(
        &mut failing,
        Cursor::new("s\nregs/o\n\nmem 0 1 2\n\nstatus now\n\n"),
        &mut out,
        "stdin",
        true,
    )
    .unwrap();
    assert_eq!(failing.position(), 4);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("error: invalid regs format '/o': expected /x, /u, /d or /b\n"),
        "{text}"
    );
    assert!(
        text.contains("error: invalid command or arguments for 'status' (see help)\n"),
        "{text}"
    );
}

#[test]
fn help_documents_v10_commands_in_aligned_columns() {
    for needle in [
        "goto STEP|init|prev|now|@NAME ",
        "labels ",
        "status ",
        "regs[/x|u|d|b] ",
        "mem[/x|u|d|b] [START [LEN]] ",
        "goto init travels to step 0",
        "goto now stays at the current step",
        "labels, status, regs and mem only inspect",
    ] {
        assert!(HELP.contains(needle), "{needle}");
    }
    let rows: Vec<_> = HELP.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    for row in &rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    for name in ["labels", "status", "regs[/x|u|d|b]"] {
        let found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        assert_eq!(found.count(), 1, "{name}");
    }
    let mut s = inline(HORIZON, 100);
    assert_eq!(ok(&mut s, "help"), HELP);
}

fn emu(args: &[&str], program: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg(program)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn emu_ok(args: &[&str], program: &Path) -> String {
    let output = emu(args, program);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && stderr.is_empty(), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

fn scratch(name: &str, text: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("debug_v10_{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::File::create(&path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    path
}

#[test]
fn cli_commands_run_goto_labels_status_and_formats() {
    let program = scratch("labelled.s", LABELLED);
    let out = emu_ok(
        &[
            "--steps",
            "100",
            "--commands",
            "s 4; goto init; goto prev; goto now; labels; status; mem/x 2 1; mem/u 2 1; \
             mem/d 2 1; mem/b 2 1; mem 2 1",
        ],
        &program,
    );
    let expected = format!(
        "at step 0 | pc=0 (main, start)\n\
         at step 4 | pc=4\n\
         at step 4 | pc=4\n\
         main: pc=0 | ADDI r1, -1\n\
         start: pc=0 | ADDI r1, -1\n\
         loop: pc=2 | ADDI r1, -2\n\
         end: pc=5 | <outside program>\n\
         position: step 4 | F pc=4 | HALT\n\
         step limit: 100 (initial 100)\n\
         previous: step 4 | pc=4\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 0\n\
         marks: 0\n\
         executed: 12 (8 forward, 4 backward)\n\
         mem[2]=0xffffffff\n\
         mem[2]=4294967295\n\
         mem[2]=-1\n\
         mem[2]={ONES}\n\
         mem[2]=-1\n"
    );
    assert!(out.ends_with(&expected), "{out}");
    let regs = emu_ok(
        &["--commands", "s 4; regs/x; regs/u; regs/b; regs/d"],
        &program,
    );
    for needle in [
        "r1=0xfffffffe\n",
        "r1=4294967294\n",
        "r1=0b11111111111111111111111111111110\n",
        "r1=-2\n",
    ] {
        assert!(regs.contains(needle), "{needle}: {regs}");
    }
    for (commands, message) in [
        (
            "s; regs/o",
            "--commands:2: invalid regs format '/o': expected /x, /u, /d or /b",
        ),
        (
            "mem/",
            "--commands:1: invalid mem format '/': expected /x, /u, /d or /b",
        ),
        (
            "s; s; mem/x 21",
            "--commands:3: memory start is out of bounds",
        ),
        (
            "labels now",
            "--commands:1: invalid command or arguments for 'labels' (see help)",
        ),
        (
            "status; status 1",
            "--commands:2: invalid command or arguments for 'status' (see help)",
        ),
        ("goto -1", "--commands:1: invalid step number '-1'"),
    ] {
        let failed = emu(&["--commands", commands], &program);
        assert!(!failed.status.success(), "{commands}");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(message), "{commands}: {stderr}");
    }
}

#[test]
fn cli_script_runs_goto_labels_status_and_formats() {
    let program = scratch("horizon.s", HORIZON);
    let script = scratch(
        "v10.cmds",
        "labels\ndisplay r2\ns 7\nsteps 3\ngoto 4\ngoto init\nstatus\ngoto now\n\
         regs/x\nmem/x\nhelp\n",
    );
    let text = emu_ok(&["--script", script.to_str().unwrap()], &program);
    assert!(text.starts_with("no labels\n"), "{text}");
    assert!(
        text.contains(
            "step limit: 3\n\
             step limit reached after 0 steps at pc=7\n\
             displays:\n\
             \x20 1: r2 = 5 (0x00000005)\n\
             at step 0 | pc=0\n\
             displays:\n\
             \x20 1: r2 = 0 (0x00000000)\n\
             position: step 0 | F pc=0 | ADDI r2, 1\n\
             step limit: 3 (initial 1000000)\n\
             previous: step 7 | pc=7\n\
             breakpoints: 0\n\
             watchpoints: 0\n\
             displays: 1\n\
             marks: 0\n\
             executed: 9 (7 forward, 2 backward)\n\
             at step 0 | pc=0\n\
             displays:\n\
             \x20 1: r2 = 0 (0x00000000)\n\
             r0=0x00000000\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("r31=0x00000000\nmem[0]=0x00000000\n"),
        "{text}"
    );
    assert!(
        text.ends_with(&format!("mem[15]=0x00000000\n{HELP}")),
        "{text}"
    );
    let bad = scratch("bad.cmds", "s\nstatus\nmem/xx 0\n");
    let failed = emu(&["--script", bad.to_str().unwrap()], &program);
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("bad.cmds:3: invalid mem format '/xx': expected /x, /u, /d or /b"),
        "{stderr}"
    );
}
