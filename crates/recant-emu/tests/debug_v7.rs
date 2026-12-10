#![doc = "Debugger v7 tests: binary print format, auto-display registration, listing, removal, toggling and output after every navigation stop."]

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{Session, run_command_string, run_commands};

const NEGATIVE: &str = "
        ADDI  r1, -1
        ADDI  r2, 7
        HALT
";

const ZERO32: &str = "0b00000000000000000000000000000000";

fn programs() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/programs"))
}

fn inline(source: &str, max_steps: u64) -> Session {
    Session::from_program(assemble(source).unwrap(), max_steps)
}

fn fixture(name: &str, max_steps: u64) -> Session {
    inline(
        &fs::read_to_string(programs().join(name)).unwrap(),
        max_steps,
    )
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
    run(session, commands).expect_err(commands)
}

#[test]
fn binary_print_shows_32_bits_for_words_pc_and_br() {
    let mut s = inline(NEGATIVE, 100);
    ok(&mut s, "s 2");
    assert_eq!(
        ok(&mut s, "p/b r1; print/b r2; p/b pc; p/b br; p/x r2"),
        "r1 = 0b11111111111111111111111111111111\n\
         r2 = 0b00000000000000000000000000000111\n\
         pc = 0b00000000000000000000000000000010\n\
         br = 0b00000000000000000000000000000000\n\
         r2 = 0x00000007\n"
    );
    let mut exch = fixture("op_exch.s", 100);
    assert_eq!(
        ok(&mut exch, "p/b mem[2]; print/b mem[0x2]"),
        "mem[2] = 0b00000000000000000000000001100011\n\
         mem[2] = 0b00000000000000000000000001100011\n"
    );
    let mut looped = fixture("ex_loop.s", 100);
    ok(&mut looped, "s 5");
    let before = (looped.machine().clone(), looped.position());
    assert_eq!(
        ok(&mut looped, "p/b br"),
        "br = 0b11111111111111111111111111111101\n"
    );
    assert_eq!((looped.machine().clone(), looped.position()), before);
    for (command, message) in [
        (
            "p/b park[r1]",
            "p/b cannot format the park flag park[r1]: use p park[r1]",
        ),
        ("print/b park[r2]", "print/b cannot format the park flag"),
        (
            "p/b r1 == 1",
            "p/b shows a value, not a condition: use p COND",
        ),
        (
            "p/b 5",
            "'5' is a literal: expected rN, mem[ADDR], pc or br",
        ),
        ("print/b Live", "'Live' is a literal"),
        ("p/b", "p/b requires one target: rN, mem[ADDR], pc or br"),
        ("p/b r1 r2", "p/b requires one target"),
        ("p/b r99", "invalid register 'r99'"),
        ("p/b mem[999]", "mem[999] is outside data memory"),
        (
            "p/z r1",
            "invalid print format '/z': expected /x, /u, /d or /b",
        ),
        (
            "print/bb r1",
            "invalid print format '/bb': expected /x, /u, /d or /b",
        ),
    ] {
        let error = err(&mut looped, command);
        assert!(error.contains(message), "{command}: {error}");
    }
}

#[test]
fn display_registers_targets_formats_and_conditions_with_their_values() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(
        ok(
            &mut s,
            "display r1; display/x r2; display r1 == 4; display pc; display park[r1]; \
             display/b r1; display/u br; display/d br; display mem[0]; \
             display r1 > 0 && r2 == 0"
        ),
        format!(
            "display 1: r1\n  1: r1 = 0 (0x00000000)\n\
             display 2: /x r2\n  2: r2 = 0x00000000\n\
             display 3: r1 == 4\n  3: r1 == 4 = false\n\
             display 4: pc\n  4: pc = 0\n\
             display 5: park[r1]\n  5: park[r1] = Live\n\
             display 6: /b r1\n  6: r1 = {ZERO32}\n\
             display 7: /u br\n  7: br = 0\n\
             display 8: /d br\n  8: br = 0\n\
             display 9: mem[0]\n  9: mem[0] = 0 (0x00000000)\n\
             display 10: r1 > 0 && r2 == 0\n  10: r1 > 0 && r2 == 0 = false\n"
        )
    );
    assert_eq!(
        ok(&mut s, "s"),
        "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\n\
         stepped 1 at pc=1 (top)\n\
         displays:\n\
         \x20 1: r1 = 5 (0x00000005)\n\
         \x20 2: r2 = 0x00000000\n\
         \x20 3: r1 == 4 = false\n\
         \x20 4: pc = 1 (top)\n\
         \x20 5: park[r1] = Live\n\
         \x20 6: r1 = 0b00000000000000000000000000000101\n\
         \x20 7: br = 0\n\
         \x20 8: br = 0\n\
         \x20 9: mem[0] = 0 (0x00000000)\n\
         \x20 10: r1 > 0 && r2 == 0 = true\n"
    );
    assert_eq!(
        ok(&mut s, "displays"),
        "display 1: r1\ndisplay 2: /x r2\ndisplay 3: r1 == 4\ndisplay 4: pc\n\
         display 5: park[r1]\ndisplay 6: /b r1\ndisplay 7: /u br\ndisplay 8: /d br\n\
         display 9: mem[0]\ndisplay 10: r1 > 0 && r2 == 0\n"
    );
    let mut negative = inline(NEGATIVE, 100);
    assert_eq!(
        ok(&mut negative, "display/d r1; display/u r1; display/x r1; s"),
        "display 1: /d r1\n  1: r1 = 0\n\
         display 2: /u r1\n  2: r1 = 0\n\
         display 3: /x r1\n  3: r1 = 0x00000000\n\
         F pc=0 ADDI r1, -1 | pc=1 | r1: 0 -> -1\n\
         stepped 1 at pc=1\n\
         displays:\n\
         \x20 1: r1 = -1\n\
         \x20 2: r1 = 4294967295\n\
         \x20 3: r1 = 0xffffffff\n"
    );
}

#[test]
fn displays_follow_every_navigation_stop() {
    let mut s = fixture("ex_loop.s", 100);
    ok(&mut s, "display r1; display/d br");
    for (command, expected) in [
        (
            "s 2",
            "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nF pc=1 CBNZ r2, -3 | pc=2\n\
             stepped 2 at pc=2\ndisplays:\n  1: r1 = 5 (0x00000005)\n  2: br = 0\n",
        ),
        (
            "sb",
            "B pc=1 CBNZ r2, -3 | pc=1\n\
             stepped 1 at pc=1 (top)\ndisplays:\n  1: r1 = 5 (0x00000005)\n  2: br = 0\n",
        ),
        (
            "until back",
            "until reached pc=4 (back) after 3 steps\n\
             displays:\n  1: r1 = 4 (0x00000004)\n  2: br = 0\n",
        ),
        (
            "until r1 == 3",
            "until r1 == 3 reached at pc=4 (back) after 4 steps\n\
             displays:\n  1: r1 = 3 (0x00000003)\n  2: br = 0\n",
        ),
        (
            "runtil top",
            "until reached pc=1 (top) after 3 steps\n\
             displays:\n  1: r1 = 4 (0x00000004)\n  2: br = -3\n",
        ),
        (
            "c",
            "stopped: THalt at pc=5 after 16 steps | machine pc=5\n\
             displays:\n  1: r1 = 0 (0x00000000)\n  2: br = 0\n",
        ),
        (
            "goto 5",
            "at step 5 | pc=1 (top)\ndisplays:\n  1: r1 = 4 (0x00000004)\n  2: br = -3\n",
        ),
        (
            "rc",
            "start reached after 5 steps at pc=0\n\
             displays:\n  1: r1 = 0 (0x00000000)\n  2: br = 0\n",
        ),
        (
            "s; reset",
            "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n\
             displays:\n  1: r1 = 5 (0x00000005)\n  2: br = 0\n\
             reset to pc=0\ndisplays:\n  1: r1 = 0 (0x00000000)\n  2: br = 0\n",
        ),
    ] {
        assert_eq!(ok(&mut s, command), expected, "{command}");
    }
    assert_eq!(ok(&mut s, "displays"), "display 1: r1\ndisplay 2: /d br\n");
    for quiet in [
        "where", "regs", "p r1", "p/b r1", "bl", "wl", "stats", "diff",
    ] {
        assert!(!ok(&mut s, quiet).contains("displays:"), "{quiet}");
    }
    let mut burn = fixture("op_burn.s", 100);
    assert_eq!(
        ok(&mut burn, "display pc; burn; rburn"),
        "display 1: pc\n  1: pc = 0\n\
         burn at pc=1 after 2 steps | machine pc=2\ndisplays:\n  1: pc = 2\n\
         burn at pc=1 after 0 steps | machine pc=2\ndisplays:\n  1: pc = 2\n"
    );
    let mut park = fixture("op_park.s", 100);
    let out = ok(&mut park, "display pc; park; rpark");
    let stops: Vec<_> = out.lines().filter(|line| line.contains(" steps")).collect();
    assert_eq!(stops.len(), 2, "{out}");
    assert!(stops[0].starts_with("park at pc="), "{out}");
    assert_eq!(out.matches("displays:\n  1: pc = ").count(), 2, "{out}");
}

#[test]
fn stops_print_nothing_extra_without_an_enabled_display() {
    let mut plain = fixture("ex_loop.s", 100);
    let navigation = "s; sb; until back; runtil top; c; goto 5; rc; reset";
    let expected = ok(&mut plain, navigation);
    assert!(!expected.contains("displays"), "{expected}");
    let mut s = fixture("ex_loop.s", 100);
    ok(
        &mut s,
        "display r1; display r2 == 0; disable d 1; disable display 2",
    );
    assert_eq!(ok(&mut s, navigation), expected);
    ok(&mut s, "undisplay 1; undisplay 2");
    assert_eq!(ok(&mut s, navigation), expected);
    assert_eq!(ok(&mut s, "displays"), "no displays\n");
}

#[test]
fn undisplay_removes_and_ids_are_never_reused() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(ok(&mut s, "displays"), "no displays\n");
    ok(&mut s, "display r1; display r2; display pc");
    assert_eq!(ok(&mut s, "undisplay 2"), "removed display 2: r2\n");
    assert_eq!(ok(&mut s, "undisplay 3"), "removed display 3: pc\n");
    assert_eq!(
        ok(&mut s, "display/x r2"),
        "display 4: /x r2\n  4: r2 = 0x00000000\n"
    );
    assert_eq!(ok(&mut s, "displays"), "display 1: r1\ndisplay 4: /x r2\n");
    assert_eq!(
        ok(&mut s, "s"),
        "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n  4: r2 = 0x00000000\n"
    );
    assert!(err(&mut s, "undisplay 2").contains("no display 2"));
    ok(&mut s, "undisplay 1; undisplay 4");
    assert_eq!(ok(&mut s, "displays"), "no displays\n");
    assert_eq!(
        ok(&mut s, "display br"),
        "display 5: br\n  5: br = 0 (0x00000000)\n"
    );
    ok(&mut s, "reset");
    assert_eq!(
        ok(&mut s, "display r1 == 0"),
        "display 6: r1 == 0\n  6: r1 == 0 = true\n"
    );
}

#[test]
fn disable_and_enable_toggle_displays_and_reset_keeps_them() {
    let mut s = fixture("ex_loop.s", 100);
    ok(&mut s, "display r1; display/b r2; display pc == 1");
    assert_eq!(
        ok(&mut s, "disable d 2; disable display 3"),
        "disabled display 2: /b r2\ndisabled display 3: pc == 1\n"
    );
    assert_eq!(
        ok(&mut s, "displays"),
        "display 1: r1\ndisplay 2: /b r2 [disabled]\ndisplay 3: pc == 1 [disabled]\n"
    );
    assert_eq!(
        ok(&mut s, "s"),
        "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n"
    );
    assert_eq!(
        ok(&mut s, "reset"),
        "reset to pc=0\ndisplays:\n  1: r1 = 0 (0x00000000)\n"
    );
    assert_eq!(
        ok(&mut s, "displays"),
        "display 1: r1\ndisplay 2: /b r2 [disabled]\ndisplay 3: pc == 1 [disabled]\n"
    );
    assert_eq!(
        ok(&mut s, "enable display 3; disable d 1; disable d 1"),
        "enabled display 3: pc == 1\ndisabled display 1: r1\ndisabled display 1: r1\n"
    );
    assert_eq!(
        ok(&mut s, "s"),
        "F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n\
         displays:\n  3: pc == 1 = true\n"
    );
    assert_eq!(
        ok(
            &mut s,
            "enable d 2; enable d 1; b top; w r2; disable b top; disable w 0"
        ),
        "enabled display 2: /b r2\nenabled display 1: r1\nbreakpoint at pc=1 (top)\n\
         watchpoint 0: r2\ndisabled breakpoint at pc=1 (top)\ndisabled watchpoint 0: r2\n"
    );
    assert_eq!(
        ok(&mut s, "displays"),
        "display 1: r1\ndisplay 2: /b r2\ndisplay 3: pc == 1\n"
    );
}

#[test]
fn display_errors_add_nothing_and_use_no_id() {
    let mut s = fixture("ex_loop.s", 100);
    for (command, message) in [
        ("display", "display requires an operand or condition"),
        ("display 5", "'5' is a literal"),
        ("display Live", "'Live' is a literal"),
        ("display nope", "invalid operand 'nope'"),
        ("display r99", "invalid register 'r99'"),
        ("display mem[999]", "mem[999] is outside data memory"),
        ("display r1 ==", "expected an operand at end of condition"),
        ("display r1 r2", "expected a comparison after 'r1'"),
        (
            "display/z r1",
            "invalid display format '/z': expected /x, /u, /d or /b",
        ),
        (
            "display/ r1",
            "invalid display format '/': expected /x, /u, /d or /b",
        ),
        ("display/xx r1", "invalid display format '/xx'"),
        (
            "display/x r1 == 1",
            "display/x shows a value, not a condition: use display COND",
        ),
        (
            "display/x",
            "display/x requires one target: rN, mem[ADDR], pc or br",
        ),
        ("display/u r1 r2", "display/u requires one target"),
        (
            "display/d 5",
            "'5' is a literal: expected rN, mem[ADDR], pc or br",
        ),
        (
            "display/b park[r1]",
            "display/b cannot format the park flag park[r1]: use display park[r1]",
        ),
        ("display/x r99", "invalid register 'r99'"),
        ("display/b mem[999]", "mem[999] is outside data memory"),
        ("undisplay 1", "no display 1"),
        ("undisplay x", "invalid display id 'x'"),
        ("undisplay -1", "invalid display id '-1'"),
        ("undisplay", "invalid command or arguments for 'undisplay'"),
        (
            "undisplay 1 2",
            "invalid command or arguments for 'undisplay'",
        ),
        ("displays 1", "invalid command or arguments for 'displays'"),
        ("displayx r1", "invalid command or arguments for 'displayx'"),
        ("disable d 1", "no display 1"),
        ("enable display 7", "no display 7"),
        ("disable d x", "invalid display id 'x'"),
        ("enable display -2", "invalid display id '-2'"),
        (
            "disable x 1",
            "invalid disable kind 'x': expected b, break, w, watch, d or display",
        ),
        (
            "enable displays 1",
            "invalid enable kind 'displays': expected b, break, w, watch, d or display",
        ),
        (
            "disable d",
            "usage: disable b|break PC|LABEL, disable w|watch INDEX or disable d|display ID",
        ),
        (
            "enable",
            "usage: enable b|break PC|LABEL, enable w|watch INDEX or enable d|display ID",
        ),
        ("disable display 1 2", "usage: disable b|break PC|LABEL"),
    ] {
        let error = err(&mut s, command);
        assert!(error.contains(message), "{command}: {error}");
        assert_eq!(ok(&mut s, "displays"), "no displays\n", "{command}");
    }
    assert_eq!(
        ok(&mut s, "display r1"),
        "display 1: r1\n  1: r1 = 0 (0x00000000)\n"
    );
    assert!(err(&mut s, "display r1; display nope; display r2").starts_with("--commands:2: "));
    assert_eq!(ok(&mut s, "displays"), "display 1: r1\ndisplay 2: r1\n");
    assert!(err(&mut s, "s 1 2").contains("invalid command"));
    assert!(err(&mut s, "goto x").contains("invalid step number 'x'"));
}

#[test]
fn v7_commands_do_not_repeat_on_an_empty_line() {
    let mut s = fixture("ex_loop.s", 100);
    let mut out = Vec::new();
    let input = "display r1\n\ns\n\ndisplays\n\np/b r1\n\ndisable d 1\n\nenable display 1\n\n\
                 display/x r2\n\nundisplay 1\n\nundisplay 9\n\n";
    run_commands(&mut s, Cursor::new(input), &mut out, "<stdin>", true).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(s.position(), 9, "{out}");
    assert_eq!(out.matches("stepped 1").count(), 9, "{out}");
    assert_eq!(
        out.matches("display 1: r1\n  1: r1 = 0").count(),
        1,
        "{out}"
    );
    assert_eq!(
        out.matches("recant-emu> display 1: r1\n").count(),
        2,
        "{out}"
    );
    assert_eq!(out.matches("r1 = 0b").count(), 1, "{out}");
    assert_eq!(out.matches("disabled display 1").count(), 1, "{out}");
    assert_eq!(out.matches("enabled display 1").count(), 1, "{out}");
    assert_eq!(out.matches("display 2: /x r2\n  2:").count(), 1, "{out}");
    assert_eq!(out.matches("removed display 1").count(), 1, "{out}");
    assert_eq!(out.matches("error: no display 9").count(), 1, "{out}");
    assert_eq!(ok(&mut s, "displays"), "display 2: /x r2\n");
}

#[test]
fn help_documents_v7_commands_in_aligned_columns() {
    let help = recant_emu::debug::HELP;
    for needle in [
        "p/x|u|d|b TARGET",
        "display TARGET|COND",
        "display/x|u|d|b TARGET",
        "undisplay ID",
        "disable d|display ID",
        "enable d|display ID",
        "displays  ",
        "print/b",
        "p/b",
        "keep breaks, watches and displays",
        "bl, wl and displays mark disabled",
        "are not used again after undisplay",
    ] {
        assert!(help.contains(needle), "{needle}");
    }
    let rows: Vec<_> = help.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    for row in rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(ok(&mut s, "help"), help);
}

fn emu(args: &[&str], program: &str, stdin: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(args)
        .arg(programs().join(program))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn emu_ok(args: &[&str], program: &str, stdin: &str) -> String {
    let output = emu(args, program, stdin);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && stderr.is_empty(), "{stderr}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cli_shows_displays_after_stops_and_prints_binary() {
    let out = emu_ok(
        &[
            "--commands",
            "display r1; display/b r2; display r1 == 4; s; disable d 2; until back; \
             displays; undisplay 1; display pc; goto 5; p/b br; reset",
        ],
        "ex_loop.s",
        "",
    );
    assert_eq!(
        out,
        format!(
            "display 1: r1\n  1: r1 = 0 (0x00000000)\n\
             display 2: /b r2\n  2: r2 = {ZERO32}\n\
             display 3: r1 == 4\n  3: r1 == 4 = false\n\
             F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n\
             displays:\n  1: r1 = 5 (0x00000005)\n  2: r2 = {ZERO32}\n  3: r1 == 4 = false\n\
             disabled display 2: /b r2\n\
             until reached pc=4 (back) after 3 steps\n\
             displays:\n  1: r1 = 4 (0x00000004)\n  3: r1 == 4 = true\n\
             display 1: r1\ndisplay 2: /b r2 [disabled]\ndisplay 3: r1 == 4\n\
             removed display 1: r1\n\
             display 4: pc\n  4: pc = 4 (back)\n\
             at step 5 | pc=1 (top)\n\
             displays:\n  3: r1 == 4 = true\n  4: pc = 1 (top)\n\
             br = 0b11111111111111111111111111111101\n\
             reset to pc=0\n\
             displays:\n  3: r1 == 4 = false\n  4: pc = 0\n"
        )
    );
    let piped = emu_ok(
        &["--debug"],
        "ex_loop.s",
        "display/x r1\ns\n\nc\nundisplay 1\nsb\ndisplays\nprint/b r2\n",
    );
    assert_eq!(
        piped,
        "display 1: /x r1\n  1: r1 = 0x00000000\n\
         F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\nstepped 1 at pc=1 (top)\n\
         displays:\n  1: r1 = 0x00000005\n\
         stopped: THalt at pc=5 after 20 steps | machine pc=5\n\
         displays:\n  1: r1 = 0x00000000\n\
         removed display 1: /x r1\n\
         B pc=4 BNZ r1, -3 | pc=4\nstepped 1 at pc=4 (back)\n\
         no displays\n\
         r2 = 0b00000000000000000000000000001111\n"
    );
    for (commands, message) in [
        ("display", "--commands:1: display requires an operand"),
        (
            "s; display/z r1",
            "--commands:2: invalid display format '/z'",
        ),
        ("undisplay 1", "--commands:1: no display 1"),
        ("disable d 4", "--commands:1: no display 4"),
        (
            "display/b park[r1]",
            "--commands:1: display/b cannot format the park flag",
        ),
        ("p/q r1", "--commands:1: invalid print format '/q'"),
    ] {
        let failed = emu(&["--commands", commands], "ex_loop.s", "");
        assert!(!failed.status.success(), "{commands}");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(message), "{commands}: {stderr}");
    }
}
