#![doc = "Debugger v13 tests: the find program search and the clear bulk cleanup."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, Session, Watch, run_command_string, run_commands};
use recant_emu::machine::Machine;

const PROGRAM: &str = "\
start:  ADDI r1, 2
        ADD r2, r1
        XOR r3, r1
mid:    SLLX r4, r2, 1
        ROTL r5, 2
        IN_EXCH r6
        ADD r1, r3
loop:
again:  BNZ r1, end
        BRA end
        .word 0xffffffff
end:    HALT
        HALT
";

const ADDS: &str = "\
pc=1 | ADD r2, r1
pc=6 | ADD r1, r3
";

const HALTS: &str = "\
pc=10 (end) | HALT
pc=11 | HALT
";

const R1: &str = "\
pc=0 (start) | ADDI r1, 2
pc=1 | ADD r2, r1
pc=2 | XOR r3, r1
pc=6 | ADD r1, r3
pc=7 (again, loop) | BNZ r1, 3
";

const R2: &str = "\
pc=1 | ADD r2, r1
pc=3 (mid) | SLLX r4, r2, 1
";

const POINTS: &str = "b 1; b mid if r1 == 2; disable b 1; w r1; w r2 if r2 > 0; disable w 0; \
                      display r1; display/x r2; mark a; mark b";

const CLEAR_USAGE: &str = "usage: clear breaks|b | watches|w | displays|d | marks|m | all";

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

fn invalid(name: &str) -> String {
    format!("invalid command or arguments for '{name}' (see help)")
}

fn unknown_find(query: &str) -> String {
    format!("unknown find target '{query}': expected an instruction mnemonic, ILLEGAL or rN")
}

fn invalid_clear(kind: &str) -> String {
    format!("invalid clear target '{kind}': expected breaks, watches, displays, marks or all")
}

#[test]
fn find_lists_a_mnemonic_in_any_letter_case_in_pc_order_with_labels() {
    let mut s = inline(PROGRAM, 100);
    for (query, expected) in [
        ("ADD", ADDS),
        ("add", ADDS),
        ("Add", ADDS),
        ("xor", "pc=2 | XOR r3, r1\n"),
        ("XOR", "pc=2 | XOR r3, r1\n"),
        ("In_Exch", "pc=5 | IN_EXCH r6\n"),
        ("Halt", HALTS),
        ("HALT", HALTS),
        ("sllx", "pc=3 (mid) | SLLX r4, r2, 1\n"),
        ("bnz", "pc=7 (again, loop) | BNZ r1, 3\n"),
        ("ILLEGAL", "pc=9 | .word 0xffffffff\n"),
        ("illegal", "pc=9 | .word 0xffffffff\n"),
        ("BURN", "no matches for 'BURN'\n"),
        ("burn", "no matches for 'BURN'\n"),
        ("Out_Commit", "no matches for 'OUT_COMMIT'\n"),
    ] {
        assert_eq!(ok(&mut s, &format!("find {query}")), expected, "{query}");
    }
    let mut legal = inline("ADDI r1, 1\nHALT\n", 100);
    assert_eq!(ok(&mut legal, "find ILLEGAL"), "no matches for 'ILLEGAL'\n");
}

#[test]
fn find_lists_a_register_operand_and_ignores_shift_amounts() {
    let mut s = inline(PROGRAM, 100);
    for (query, expected) in [
        ("r1", R1),
        ("R1", R1),
        ("r2", R2),
        ("r4", "pc=3 (mid) | SLLX r4, r2, 1\n"),
        ("r5", "pc=4 | ROTL r5, 2\n"),
        ("r6", "pc=5 | IN_EXCH r6\n"),
        ("r0", "no matches for 'r0'\n"),
        ("r9", "no matches for 'r9'\n"),
        ("r31", "no matches for 'r31'\n"),
    ] {
        assert_eq!(ok(&mut s, &format!("find {query}")), expected, "{query}");
    }
    let mut shifts = inline(
        "SLLX r4, r5, 2\nROTL r3, 1\nSRLX r6, r7, 1\nROTR r8, 2\n",
        100,
    );
    assert_eq!(ok(&mut shifts, "find r2"), "no matches for 'r2'\n");
    assert_eq!(ok(&mut shifts, "find r1"), "no matches for 'r1'\n");
    assert_eq!(ok(&mut shifts, "find r5"), "pc=0 | SLLX r4, r5, 2\n");
    assert_eq!(ok(&mut shifts, "find r8"), "pc=3 | ROTR r8, 2\n");
    let mut zero = inline("ADD r1, r0\nBRA 0\nHALT\n", 100);
    assert_eq!(ok(&mut zero, "find r0"), "pc=0 | ADD r1, r0\n");
}

#[test]
fn find_rejects_bad_forms_and_keeps_the_previous_state() {
    let mut s = inline(PROGRAM, 100);
    ok(&mut s, "s 2");
    let before = observed(&mut s);
    for (command, message) in [
        ("find NOPE", unknown_find("NOPE")),
        ("find r32", unknown_find("r32")),
        ("find r", unknown_find("r")),
        ("find mid", unknown_find("mid")),
        ("find 3", unknown_find("3")),
        ("find", invalid("find")),
        ("find ADD r1", invalid("find")),
        ("find/x ADD", invalid("find/x")),
        ("find/ ADD", invalid("find/")),
        ("FIND ADD", invalid("FIND")),
        ("Find ADD", invalid("Find")),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(PROGRAM, 100);
    let text = interactive(&mut failing, "s\nfind NOPE\n\nfind\n\n");
    assert_eq!(failing.position(), 3);
    for message in [unknown_find("NOPE"), invalid("find")] {
        assert!(text.contains(&format!("error: {message}\n")), "{text}");
    }
}

#[test]
fn clear_breaks_removes_conditional_and_disabled_breakpoints() {
    for kind in ["breaks", "b"] {
        let mut s = inline(PROGRAM, 100);
        ok(&mut s, POINTS);
        assert_eq!(s.breaks().len(), 2);
        assert_eq!(
            ok(&mut s, &format!("clear {kind}")),
            "cleared 2 breakpoints\n"
        );
        assert!(s.breaks().is_empty());
        assert!(s.break_cond(3).is_none());
        assert!(!s.break_enabled(1) && !s.break_enabled(3));
        assert_eq!(ok(&mut s, "bl"), "no breakpoints\n");
        assert_eq!(s.watches().len(), 2);
        assert_eq!(
            ok(&mut s, &format!("clear {kind}")),
            "cleared 0 breakpoints\n"
        );
        assert_eq!(ok(&mut s, "b 1"), "breakpoint at pc=1\n");
        assert_eq!(ok(&mut s, "bl"), "breakpoint at pc=1\n");
        assert_eq!(
            ok(&mut s, &format!("clear {kind}")),
            "cleared 1 breakpoint\n"
        );
    }
    let mut s = inline(PROGRAM, 100);
    s.add_break(1).unwrap();
    s.add_break(3).unwrap();
    s.set_break_enabled(3, false);
    assert_eq!(s.clear_breaks(), 2);
    assert_eq!(s.clear_breaks(), 0);
    s.add_break(3).unwrap();
    assert!(s.break_enabled(3));
}

#[test]
fn clear_watches_removes_conditional_and_disabled_watchpoints() {
    for kind in ["watches", "w"] {
        let mut s = inline(PROGRAM, 100);
        ok(&mut s, POINTS);
        assert_eq!(
            ok(&mut s, &format!("clear {kind}")),
            "cleared 2 watchpoints\n"
        );
        assert!(s.watches().is_empty());
        assert!(s.watch_cond(1).is_none());
        assert!(!s.watch_enabled(0) && !s.watch_enabled(1));
        assert_eq!(ok(&mut s, "wl"), "no watchpoints\n");
        assert_eq!(s.breaks().len(), 2);
        assert_eq!(
            ok(&mut s, &format!("clear {kind}")),
            "cleared 0 watchpoints\n"
        );
        assert_eq!(ok(&mut s, "w r3"), "watchpoint 0: r3\n");
        assert_eq!(ok(&mut s, "wl"), "watchpoint 0: r3\n");
        assert_eq!(
            ok(&mut s, &format!("clear {kind}")),
            "cleared 1 watchpoint\n"
        );
    }
    let mut s = inline(PROGRAM, 100);
    s.add_watch(Watch::Reg(1)).unwrap();
    s.add_watch(Watch::Reg(2)).unwrap();
    s.set_watch_enabled(0, false);
    assert_eq!(s.clear_watches(), 2);
    assert_eq!(s.clear_watches(), 0);
    assert_eq!(s.add_watch(Watch::Reg(2)).unwrap(), 0);
    assert!(s.watch_enabled(0));
}

#[test]
fn clear_displays_never_reuses_a_display_id() {
    for kind in ["displays", "d"] {
        let mut s = inline(PROGRAM, 100);
        ok(&mut s, POINTS);
        ok(&mut s, "disable d 1");
        assert_eq!(ok(&mut s, &format!("clear {kind}")), "cleared 2 displays\n");
        assert_eq!(ok(&mut s, "displays"), "no displays\n");
        assert_eq!(ok(&mut s, &format!("clear {kind}")), "cleared 0 displays\n");
        assert_eq!(
            ok(&mut s, "display r3"),
            "display 3: r3\n  3: r3 = 0 (0x00000000)\n"
        );
        assert_eq!(ok(&mut s, "displays"), "display 3: r3\n");
        assert_eq!(ok(&mut s, &format!("clear {kind}")), "cleared 1 display\n");
        assert!(ok(&mut s, "display r1").starts_with("display 4: r1\n"));
        let stepped = ok(&mut s, "s");
        assert!(stepped.ends_with("displays:\n  4: r1 = 2 (0x00000002)\n"));
        assert_eq!(s.breaks().len(), 2);
        assert_eq!(ok(&mut s, "marks").lines().count(), 2);
    }
    let mut s = inline(PROGRAM, 100);
    ok(&mut s, "display r1; display r2");
    assert_eq!(s.clear_displays(), 2);
    assert_eq!(s.clear_displays(), 0);
    assert!(ok(&mut s, "display r1").starts_with("display 3: r1\n"));
}

#[test]
fn clear_marks_removes_every_mark_and_keeps_the_previous_state() {
    for kind in ["marks", "m"] {
        let mut s = inline(PROGRAM, 100);
        ok(&mut s, POINTS);
        ok(&mut s, "s 2; mark c");
        let previous = ok(&mut s, "diff prev");
        let machine = snapshot(&s);
        assert_eq!(ok(&mut s, &format!("clear {kind}")), "cleared 3 marks\n");
        assert_eq!(ok(&mut s, "marks"), "no marks\n");
        assert_eq!(ok(&mut s, "diff prev"), previous);
        assert_eq!(snapshot(&s), machine);
        assert_eq!(err(&mut s, "goto @a"), "no mark named 'a'");
        assert_eq!(ok(&mut s, &format!("clear {kind}")), "cleared 0 marks\n");
        ok(&mut s, "mark a");
        assert_eq!(ok(&mut s, &format!("clear {kind}")), "cleared 1 mark\n");
        assert_eq!(s.breaks().len(), 2);
        assert_eq!(s.watches().len(), 2);
        let travelled = ok(&mut s, "goto prev; where");
        assert!(travelled.ends_with("step 0 | F pc=0 (start) | ADDI r1, 2\n"));
    }
    let mut s = inline(PROGRAM, 100);
    ok(&mut s, "mark a; mark b");
    assert_eq!(s.clear_marks(), 2);
    assert_eq!(s.clear_marks(), 0);
}

#[test]
fn clear_all_reports_each_count_in_singular_or_plural() {
    let mut s = inline(PROGRAM, 100);
    assert_eq!(
        ok(&mut s, "clear all"),
        "cleared 0 breakpoints, 0 watchpoints, 0 displays, 0 marks\n"
    );
    ok(&mut s, "b 1; w r1; display r1; mark a");
    assert_eq!(
        ok(&mut s, "clear all"),
        "cleared 1 breakpoint, 1 watchpoint, 1 display, 1 mark\n"
    );
    ok(&mut s, POINTS);
    ok(&mut s, "b 4; mark c; mark d");
    assert_eq!(
        ok(&mut s, "clear all"),
        "cleared 3 breakpoints, 2 watchpoints, 2 displays, 4 marks\n"
    );
    assert_eq!(
        ok(&mut s, "bl; wl; displays; marks"),
        "no breakpoints\nno watchpoints\nno displays\nno marks\n"
    );
    assert!(ok(&mut s, "display r2").starts_with("display 4: r2\n"));
    ok(&mut s, "b 1; w r2; clear displays; mark a");
    assert_eq!(
        ok(&mut s, "clear all"),
        "cleared 1 breakpoint, 1 watchpoint, 0 displays, 1 mark\n"
    );
    let stop = ok(&mut s, "c");
    assert!(
        stop.contains("stopped: TIn at pc=5 after 5 steps"),
        "{stop}"
    );
    assert_eq!(s.position(), 5);
}

#[test]
fn clear_rejects_bad_forms_and_removes_nothing() {
    let mut s = inline(PROGRAM, 100);
    ok(&mut s, POINTS);
    ok(&mut s, "s 2");
    let before = observed(&mut s);
    let lists = ok(&mut s, "bl; wl; displays; marks");
    for (command, message) in [
        ("clear", CLEAR_USAGE.to_string()),
        ("clear breaks extra", CLEAR_USAGE.to_string()),
        ("clear all all", CLEAR_USAGE.to_string()),
        ("clear foo", invalid_clear("foo")),
        ("clear BREAKS", invalid_clear("BREAKS")),
        ("clear All", invalid_clear("All")),
        ("clear break", invalid_clear("break")),
        ("CLEAR all", invalid("CLEAR")),
        ("Clear breaks", invalid("Clear")),
        ("clear/x all", invalid("clear/x")),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
        assert_eq!(ok(&mut s, "bl; wl; displays; marks"), lists, "{command}");
    }
}

#[test]
fn find_and_clear_execute_no_steps_and_show_no_displays() {
    let mut s = inline(PROGRAM, 100);
    ok(&mut s, POINTS);
    ok(&mut s, "s 2");
    let before = observed(&mut s);
    for command in [
        "find ADD",
        "find r1",
        "find ILLEGAL",
        "find BURN",
        "find r9",
    ] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains("displays:\n"), "{command}: {shown}");
        assert!(!shown.contains("r1 = "), "{command}: {shown}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let machine = snapshot(&s);
    let previous = ok(&mut s, "diff prev");
    for command in [
        "clear marks",
        "clear breaks",
        "clear watches",
        "clear all",
        "clear displays",
        "clear d",
    ] {
        let shown = ok(&mut s, command);
        assert_eq!(shown.lines().count(), 1, "{command}: {shown}");
        assert!(shown.starts_with("cleared "), "{command}: {shown}");
        assert_eq!(snapshot(&s), machine, "{command}");
        assert_eq!(ok(&mut s, "diff prev"), previous, "{command}");
        let status = ok(&mut s, "status");
        assert!(status.contains("previous: step 0 | pc=0 (start)\n"));
        assert!(status.contains("executed: 2 (2 forward, 0 backward)\n"));
    }
    assert_eq!(s.totals().executed(), 2);
    let status = ok(&mut s, "status");
    for line in ["breakpoints: 0\n", "watchpoints: 0\n", "displays: 0\n"] {
        assert!(status.contains(line), "{status}");
    }
    assert!(status.contains("marks: 0\n"), "{status}");
}

#[test]
fn find_and_clear_do_not_repeat_on_an_empty_line() {
    let script = "b 6\nfind XOR\n\nfind r6\n\nclear breaks\n\nclear all\n\n";
    let once = |text: &str| {
        for line in [
            "pc=2 | XOR r3, r1\n",
            "pc=5 | IN_EXCH r6\n",
            "cleared 1 breakpoint\n",
            "cleared 0 breakpoints, 0 watchpoints, 0 displays, 0 marks\n",
        ] {
            assert_eq!(text.matches(line).count(), 1, "{line}: {text}");
        }
    };
    let mut alone = inline(PROGRAM, 100);
    once(&interactive(&mut alone, script));
    assert_eq!(alone.position(), 0);
    let mut stepped = inline(PROGRAM, 100);
    let text = interactive(&mut stepped, &format!("s\n{script}"));
    assert_eq!(stepped.position(), 5);
    once(&text);
    assert_eq!(text.matches("stepped 1 at ").count(), 5, "{text}");
}

#[test]
fn help_documents_v13_commands_in_aligned_columns() {
    let rows: Vec<_> = HELP.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for row in &rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    for (name, text) in [
        (
            "find MNEMONIC|rN",
            "list every program word with that mnemonic, or ILLEGAL, or with register rN as an operand",
        ),
        (
            "clear KIND",
            "remove every breakpoint, watch, display or mark: KIND is breaks, watches, displays, marks or all",
        ),
        ("halts", "list every HALT in the program"),
        ("marks", "list marks by name"),
        ("undisplay ID", "remove a display by its ID"),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert!(row[column..].starts_with(text), "{row}");
    }
    for sentence in [
        "find takes a mnemonic in any letter case, counts no shift amount as a register, and only inspects.",
        "clear accepts b, w, d and m as short kinds. It is not a stop, does not change the previous state,",
        "and display IDs it removes are not used again.",
        "Display IDs start at 1 and are not used again after undisplay.",
        "ios, branches and halts list every matching program word by PC, reached or not, and only inspect.",
        "disasm N alone uses N as the WINDOW: write @N, or give a WINDOW, to center on PC N. disasm only inspects.",
        "diff prev compares with the machine state before the last step, continue, burn, park,",
    ] {
        assert!(HELP.contains(sentence), "{sentence}");
    }
    assert_eq!(ok(&mut inline(PROGRAM, 100), "help"), HELP);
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
fn cli_commands_run_find_and_clear_on_a_stdin_program() {
    let commands = "find add; find Halt; find ILLEGAL; find BURN; find r1; find r2; find r9; \
                    b 1; b mid if r1 == 2; disable b 1; w r2 if r2 > 0; display r1; mark a; \
                    s 2; clear all; clear d; display r3; clear b; s; status";
    let out = emu_ok(&["--debug", "--commands", commands], PROGRAM);
    let expected = format!(
        "{ADDS}{HALTS}pc=9 | .word 0xffffffff\nno matches for 'BURN'\n{R1}{R2}\
         no matches for 'r9'\n\
         breakpoint at pc=1\n\
         breakpoint at pc=3 (mid) if r1 == 2\n\
         disabled breakpoint at pc=1\n\
         watchpoint 0: r2 if r2 > 0\n\
         display 1: r1\n  1: r1 = 0 (0x00000000)\n\
         marked a at step 0 | pc=0 (start)\n\
         F pc=0 ADDI r1, 2 | pc=1 | r1: 0 -> 2\n\
         F pc=1 ADD r2, r1 | pc=2 | r2: 0 -> 2\n\
         watchpoint 0 at pc=2 after 2 steps | r2: 0 -> 2\n\
         displays:\n  1: r1 = 2 (0x00000002)\n\
         cleared 2 breakpoints, 1 watchpoint, 1 display, 1 mark\n\
         cleared 0 displays\n\
         display 2: r3\n  2: r3 = 0 (0x00000000)\n\
         cleared 0 breakpoints\n\
         F pc=2 XOR r3, r1 | pc=3 | r3: 0 -> 2\n\
         stepped 1 at pc=3 (mid)\n\
         displays:\n  2: r3 = 2 (0x00000002)\n\
         position: step 3 | F pc=3 (mid) | SLLX r4, r2, 1\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 2 | pc=2\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 1\n\
         marks: 0\n\
         executed: 3 (3 forward, 0 backward)\n"
    );
    assert_eq!(out, expected);
}

#[test]
fn cli_commands_report_find_and_clear_errors() {
    for (commands, message) in [
        ("find NOPE", unknown_find("NOPE")),
        ("find r32", unknown_find("r32")),
        ("find", invalid("find")),
        ("find ADD r1", invalid("find")),
        ("find/x ADD", invalid("find/x")),
        ("FIND ADD", invalid("FIND")),
        ("clear", CLEAR_USAGE.to_string()),
        ("clear breaks extra", CLEAR_USAGE.to_string()),
        ("clear foo", invalid_clear("foo")),
        ("clear BREAKS", invalid_clear("BREAKS")),
        ("CLEAR all", invalid("CLEAR")),
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("find add; {commands}")],
            PROGRAM,
        );
        assert!(!output.status.success(), "{commands}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), ADDS, "{commands}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let expected = format!("--commands:2: {message}\n");
        assert!(stderr.ends_with(&expected), "{commands}: {stderr}");
    }
}

#[doc = "Scratch directory cleaned up even when a test assertion fails."]
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_interactive_session_runs_find_and_clear_from_stdin() {
    let dir =
        TempDir(std::env::temp_dir().join(format!("recant-debug-v13-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, PROGRAM).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"b 1\nfind rotl\nclear b\nfind nope\nclear all\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        "breakpoint at pc=1\npc=4 | ROTL r5, 2\ncleared 1 breakpoint\n"
    );
    assert!(stderr.ends_with(&format!(":4: {}\n", unknown_find("nope"))));
}
