#![doc = "Debugger v9 tests: goto prev, diff between two endpoints, and a refused goto that keeps the previous state."]

use std::io::{Cursor, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::{env, fs, process};

use recant_emu::asm::assemble;
use recant_emu::debug::{Session, run_command_string, run_commands};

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

const EVERYTHING: &str = "\
.mem 4
.reg r3, 2
        ADDI r1, 3
        OUT_COMMIT r1
        ADDI r2, 5
        EXCH r2, [r3]
        PARK r1
s:      BRA t
        HALT
t:      CBRA s
        ADDI r4, 1
        HALT
";

const USAGE: &str = "invalid command or arguments for 'diff' (see help): \
                     expected diff [TARGET [TARGET]] where TARGET is init, prev, now or @NAME";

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

fn snapshot(session: &Session) -> (recant_emu::machine::Machine, i128) {
    (session.machine().clone(), session.position())
}

#[test]
fn refused_goto_across_a_burn_keeps_the_previous_state_for_diff_and_goto() {
    let mut s = inline(HORIZON, 100);
    ok(&mut s, "s 7; steps 3");
    let previous = ok(&mut s, "diff prev");
    assert_eq!(previous, "pc: 0 -> 7\nr2: 0 -> 5\n");
    let before = snapshot(&s);
    assert_eq!(
        ok(&mut s, "goto 4"),
        "step limit reached after 0 steps at pc=7\n"
    );
    assert_eq!(snapshot(&s), before);
    assert_eq!(ok(&mut s, "diff prev"), previous);
    assert_eq!(ok(&mut s, "goto prev"), "at step 0 | pc=0\n");
    assert_eq!(s.position(), 0);
    assert_eq!(ok(&mut s, "diff prev"), "pc: 7 -> 0\nr2: 5 -> 0\n");
    assert_eq!(ok(&mut s, "goto 3"), "at step 3 | pc=3\n");
    assert_eq!(ok(&mut s, "goto 3"), "at step 3 | pc=3\n");
    assert_eq!(ok(&mut s, "diff prev"), "no changes from previous state\n");
}

#[test]
fn goto_prev_without_a_previous_state_fails_and_changes_nothing() {
    let mut s = inline(HORIZON, 100);
    let before = snapshot(&s);
    assert_eq!(err(&mut s, "goto prev"), "--commands:1: no previous state");
    assert_eq!(snapshot(&s), before);
    assert_eq!(ok(&mut s, "diff prev"), "no previous state to diff\n");
    let error = err(&mut s, "goto prev extra");
    assert!(
        error.contains("invalid command or arguments for 'goto'"),
        "{error}"
    );
    assert_eq!(snapshot(&s), before);
}

#[test]
fn goto_prev_toggles_forward_backward_below_zero_and_across_a_burn() {
    let mut s = inline(HORIZON, 100);
    ok(&mut s, "s 7");
    assert_eq!(ok(&mut s, "goto 2"), "at step 2 | pc=2\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 7 | pc=7\n");
    assert_eq!(ok(&mut s, "diff prev"), "pc: 2 -> 7\nr2: 2 -> 5\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2\n");
    assert_eq!(ok(&mut s, "diff prev"), "pc: 7 -> 2\nr2: 5 -> 2\n");
    let mut b = fixture("trap_halt.s", 100);
    ok(&mut b, "sb");
    assert_eq!(b.position(), -1);
    assert_eq!(ok(&mut b, "goto prev"), "at step 0 | pc=2\n");
    assert_eq!(ok(&mut b, "goto prev"), "at step -1 | pc=1\n");
    assert_eq!(ok(&mut b, "diff prev"), "pc: 2 -> 1\nr1: 1 -> 0\n");
    let mut d = inline(HORIZON, 100);
    let shown = ok(&mut d, "display r2; s 6; goto prev");
    assert!(
        shown.ends_with("at step 0 | pc=0\ndisplays:\n  1: r2 = 0 (0x00000000)\n"),
        "{shown}"
    );
}

#[test]
fn an_empty_line_after_goto_prev_repeats_the_last_step_command() {
    let mut s = inline(HORIZON, 100);
    let mut out = Vec::new();
    run_commands(
        &mut s,
        Cursor::new("s 2\ngoto prev\n\nwhere\n"),
        &mut out,
        "stdin",
        true,
    )
    .unwrap();
    assert_eq!(s.position(), 2);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("at step 0 | pc=0\n"), "{text}");
    let mut piped = inline(HORIZON, 100);
    run_commands(
        &mut piped,
        Cursor::new("s 2\ngoto prev\n\n"),
        Vec::new(),
        "stdin",
        false,
    )
    .unwrap();
    assert_eq!(piped.position(), 0);
}

#[test]
fn diff_compares_any_two_endpoints_without_changing_state() {
    let mut s = inline(EVERYTHING, 100);
    ok(&mut s, "mark a; s 3; mark b; s 3; mark c");
    let forward = "pc: 0 -> 7\nbr: 0 -> 2\nr1: 0 -> 3\nmem[2]: 0 -> 5\n\
                   park[r1]: Live -> Peak\noutput: [] -> [3]\n";
    let backward = "pc: 7 -> 0\nbr: 2 -> 0\nr1: 3 -> 0\nmem[2]: 5 -> 0\n\
                    park[r1]: Peak -> Live\noutput: [3] -> []\n";
    let from_b = "pc: 3 -> 7\nbr: 0 -> 2\nr2: 5 -> 0\nmem[2]: 0 -> 5\npark[r1]: Live -> Peak\n";
    let to_b = "pc: 7 -> 3\nbr: 2 -> 0\nr2: 0 -> 5\nmem[2]: 5 -> 0\npark[r1]: Peak -> Live\n";
    let before = (snapshot(&s), ok(&mut s, "diff prev"));
    assert_eq!(before.1, from_b);
    for (command, expected) in [
        ("diff @a @c", forward.to_string()),
        ("diff @c @a", backward.into()),
        ("diff init @c", forward.into()),
        ("diff @c init", backward.into()),
        ("diff prev @c", from_b.into()),
        ("diff @c prev", to_b.into()),
        ("diff @c now", "no changes between @c and now\n".into()),
        ("diff now @a", backward.into()),
        ("diff @a @a", "no changes between @a and @a\n".into()),
        (
            "diff init init",
            "no changes between init and init\n".into(),
        ),
        (
            "diff prev prev",
            "no changes between prev and prev\n".into(),
        ),
        ("diff", forward.into()),
        ("diff init", forward.into()),
        ("diff now", "no changes from current state\n".into()),
        ("diff @b", from_b.into()),
        ("diff @c", "no changes from mark @c\n".into()),
        ("diff prev", from_b.into()),
    ] {
        assert_eq!(ok(&mut s, command), expected, "{command}");
    }
    assert_eq!((snapshot(&s), ok(&mut s, "diff prev")), before);
    let mut fresh = inline(EVERYTHING, 100);
    assert_eq!(ok(&mut fresh, "diff"), "no changes from initial state\n");
    assert_eq!(
        ok(&mut fresh, "diff init"),
        "no changes from initial state\n"
    );
}

#[test]
fn diff_checks_syntax_then_marks_then_the_previous_state() {
    let mut s = inline(EVERYTHING, 100);
    ok(&mut s, "s; mark a");
    let mut fresh = inline(EVERYTHING, 100);
    ok(&mut fresh, "mark a");
    for (stepped, command, message) in [
        (true, "diff prev @missing", "no mark named 'missing'"),
        (false, "diff prev @missing", "no mark named 'missing'"),
        (false, "diff @missing prev", "no mark named 'missing'"),
        (false, "diff prev bogus", USAGE),
        (false, "diff bogus prev", USAGE),
        (false, "diff prev @a", "no previous state"),
        (false, "diff @a prev", "no previous state"),
        (false, "diff @ @a", "empty mark name after '@'"),
        (false, "diff a", USAGE),
        (false, "diff a b c", USAGE),
        (false, "diff prev extra", USAGE),
        (false, "diff init now now", USAGE),
    ] {
        assert_eq!(
            run(if stepped { &mut s } else { &mut fresh }, command),
            Err(format!("--commands:1: {message}")),
            "{command}"
        );
    }
    assert_eq!(ok(&mut fresh, "diff prev"), "no previous state to diff\n");
}

#[test]
fn help_documents_goto_prev_and_two_endpoint_diff() {
    let help = recant_emu::debug::HELP;
    for needle in [
        "goto STEP|init|prev|now|@NAME ",
        "diff [FROM [TO]] ",
        "init, prev, now or @NAME",
        "goto prev travels to its step",
        "refused by the step limit",
    ] {
        assert!(help.contains(needle), "{needle}");
    }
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

fn scratch(name: &str, text: &str) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("debug_v9_{}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::File::create(&path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    path
}

#[test]
fn cli_goto_prev_refused_goto_and_two_endpoint_diff() {
    let program = scratch("horizon.s", HORIZON);
    let out = emu_ok(
        &[
            "--commands",
            "s 7; steps 3; goto 4; goto prev; steps 10; goto prev; diff prev now; diff now prev",
        ],
        &program,
    );
    assert!(
        out.ends_with(
            "step limit: 3\n\
             step limit reached after 0 steps at pc=7\n\
             at step 0 | pc=0\n\
             step limit: 10\n\
             at step 7 | pc=7\n\
             pc: 0 -> 7\nr2: 0 -> 5\n\
             pc: 7 -> 0\nr2: 5 -> 0\n"
        ),
        "{out}"
    );
    let failed = emu(
        &["--commands", "s 7; steps 3; goto 4; diff prev @top"],
        &program,
    );
    assert!(!failed.status.success());
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("--commands:4: no mark named 'top'"),
        "{stderr}"
    );
    let script = scratch(
        "v9.cmds",
        "s 7\nsteps 3\ngoto 4\ndiff prev\nsteps 10\nmark end\ngoto prev\n\
         diff prev\ngoto prev\ndiff init @end\ndiff @end init\nhelp\n",
    );
    let text = emu_ok(&["--script", script.to_str().unwrap()], &program);
    assert!(
        text.contains(
            "step limit: 3\n\
             step limit reached after 0 steps at pc=7\n\
             pc: 0 -> 7\nr2: 0 -> 5\n\
             step limit: 10\n\
             marked end at step 7 | pc=7\n\
             at step 0 | pc=0\n\
             pc: 7 -> 0\nr2: 5 -> 0\n\
             at step 7 | pc=7\n\
             pc: 0 -> 7\nr2: 0 -> 5\n\
             pc: 7 -> 0\nr2: 5 -> 0\n"
        ),
        "{text}"
    );
    assert!(text.ends_with(recant_emu::debug::HELP), "{text}");
}
