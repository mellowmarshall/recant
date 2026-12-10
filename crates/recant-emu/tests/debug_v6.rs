#![doc = "Debugger v6 tests: flat condition chains, atomic horizon goto, enable and disable, and formatted print."]

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::debug_cond::{CmpOp, Cond, Operand};
use recant_emu::machine::Trap;

const BURN_LATE: &str = "
        ADDI  r1, 1
        ADDI  r1, 1
        ADDI  r1, 1
        ADDI  r1, 1
        BURN  r1
        ADDI  r2, 1
        HALT
";

const NEGATIVE: &str = "
        ADDI  r1, -1
        ADDI  r2, 7
        HALT
";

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

fn report(steps: u64, stop: Stop) -> RunReport {
    RunReport { steps, stop }
}

fn cmp(reg: u8, value: u32) -> Cond {
    Cond::Cmp(Operand::Reg(reg), CmpOp::Eq, Operand::Int(value))
}

#[test]
fn long_and_or_chains_parse_display_evaluate_and_drop_flat() {
    let s = fixture("ex_loop.s", 100);
    let machine = s.machine();
    for (join, is_or) in [(" && ", false), (" || ", true)] {
        let mut terms = vec!["r1 == 0"; 50_000];
        let text = terms.join(join);
        let cond = Cond::parse(&text, machine).unwrap();
        match (&cond, is_or) {
            (Cond::And(items), false) | (Cond::Or(items), true) => {
                assert_eq!(items.len(), 50_000)
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(cond.to_string(), text);
        assert_eq!(Cond::parse(&cond.to_string(), machine), Ok(cond.clone()));
        assert!(cond.holds(machine));
        terms[49_999] = "r1 == 1";
        let last_false = Cond::parse(&terms.join(join), machine).unwrap();
        assert_eq!(last_false.holds(machine), is_or);
        let mut ones = vec!["r1 == 1"; 50_000];
        assert!(
            !Cond::parse(&ones.join(join), machine)
                .unwrap()
                .holds(machine)
        );
        ones[49_999] = "r1 == 0";
        let last_true = Cond::parse(&ones.join(join), machine).unwrap();
        assert_eq!(last_true.holds(machine), is_or);
        drop((cond, last_false, last_true));
    }
}

#[test]
fn chains_keep_precedence_parentheses_and_the_depth_limit() {
    let s = fixture("ex_loop.s", 100);
    let machine = s.machine();
    let mixed = Cond::parse("r1 == 0 || r2 == 0 && !(r3 == 0 || r4 == 1)", machine).unwrap();
    assert_eq!(
        mixed,
        Cond::Or(vec![
            cmp(1, 0),
            Cond::And(vec![
                cmp(2, 0),
                Cond::Not(Box::new(Cond::Or(vec![cmp(3, 0), cmp(4, 1)]))),
            ]),
        ])
    );
    assert_eq!(
        mixed.to_string(),
        "r1 == 0 || r2 == 0 && !(r3 == 0 || r4 == 1)"
    );
    assert!(mixed.holds(machine));
    for (text, shown) in [
        (
            "(r1 == 0 || r2 == 0) || r3 == 0",
            "(r1 == 0 || r2 == 0) || r3 == 0",
        ),
        (
            "(r1 == 0 && r2 == 0) && r3 == 0",
            "(r1 == 0 && r2 == 0) && r3 == 0",
        ),
        (
            "(r1 == 0 || r2 == 0) && r3 == 0",
            "(r1 == 0 || r2 == 0) && r3 == 0",
        ),
        (
            "r1 == 0 && r2 == 0 || r3 == 0",
            "r1 == 0 && r2 == 0 || r3 == 0",
        ),
        ("(r1 == 0)", "r1 == 0"),
        ("!!(r1 == 0)", "!!(r1 == 0)"),
    ] {
        let cond = Cond::parse(text, machine).unwrap();
        assert_eq!(cond.to_string(), shown, "{text}");
        assert_eq!(Cond::parse(shown, machine), Ok(cond), "{text}");
    }
    let flat = Cond::And(vec![cmp(1, 0), cmp(2, 0), cmp(3, 1)]);
    assert!(!flat.holds(machine));
    assert!(Cond::Or(vec![cmp(3, 1), cmp(2, 0)]).holds(machine));
    let deep = |n: usize| format!("{}r1 == 0{}", "(".repeat(n), ")".repeat(n));
    assert!(Cond::parse(&deep(64), machine).is_ok());
    assert_eq!(
        Cond::parse(&deep(65), machine),
        Err("condition is nested too deeply".into())
    );
    let nots = format!("{}r1 == 0", "!".repeat(65));
    assert_eq!(
        Cond::parse(&nots, machine),
        Err("condition is nested too deeply".into())
    );
}

#[test]
fn horizon_goto_without_budget_keeps_the_session_unchanged() {
    let mut s = inline(BURN_LATE, 4);
    assert_eq!(s.goto(4), report(4, Stop::Completed));
    assert_eq!(s.goto(6), report(2, Stop::Completed));
    let before = (s.machine().clone(), s.position(), s.totals().clone());
    assert_eq!(s.goto(3), report(0, Stop::Limit));
    assert_eq!(s.goto(4), report(0, Stop::Limit));
    assert_eq!(
        (s.machine().clone(), s.position(), s.totals().clone()),
        before
    );
    assert_eq!(s.goto(0), report(1, Stop::Completed));
    assert_eq!(
        (s.position(), s.machine(), s.totals().backward),
        (0, s.initial(), 1)
    );

    let mut roomy = inline(BURN_LATE, 100);
    assert_eq!(roomy.goto(6), report(6, Stop::Completed));
    assert_eq!(roomy.goto(3), report(4, Stop::Completed));
    assert_eq!((roomy.position(), roomy.machine().regs[1]), (3, 3));
    assert_eq!(roomy.totals().forward, 9);
    assert_eq!(roomy.totals().backward, 1);
    assert_eq!(roomy.goto(1), report(2, Stop::Completed));
    let halt = Stop::Trap {
        pc: 6,
        trap: Trap::THalt,
    };
    assert_eq!(roomy.goto(9), report(5, halt));

    let mut cli = fixture("op_burn.s", 2);
    assert_eq!(
        ok(&mut cli, "s; s; s; goto 1; where"),
        "F pc=0 ADDI r1, 77 | pc=1 | r1: 0 -> 77\nstepped 1 at pc=1\n\
         F pc=1 BURN r1 | pc=2 | r1: 77 -> 0\nstepped 1 at pc=2\n\
         F pc=2 ADDI r2, 1 | pc=3 | r2: 0 -> 1\nstepped 1 at pc=3\n\
         step limit reached after 0 steps at pc=3\nstep 3 | F pc=3 | HALT\n"
    );
}

#[test]
fn disabled_breakpoints_never_stop_any_run() {
    let mut s = fixture("ex_loop.s", 100);
    let top = s.labels()["top"];
    assert!(s.add_break(top).unwrap());
    assert!(s.break_enabled(top));
    assert!(s.set_break_enabled(top, false));
    assert!(!s.break_enabled(top));
    assert!(s.breaks().contains(&top));
    assert!(!s.set_break_enabled(3, false));
    assert!(!s.break_enabled(3));
    assert_eq!(
        s.cont(),
        report(
            21,
            Stop::Trap {
                pc: 5,
                trap: Trap::THalt
            }
        )
    );
    assert_eq!(s.rcont(), report(21, Stop::Start));
    assert_eq!(s.run_until(4), report(4, Stop::Until(4)));
    assert_eq!(s.run_runtil(0), report(4, Stop::Until(0)));
    s.reset();
    assert!(!s.break_enabled(top));
    assert!(s.set_break_enabled(top, true));
    assert_eq!(s.cont(), report(1, Stop::Breakpoint(top)));
    assert_eq!(s.run_until(4), report(3, Stop::Until(4)));
    assert_eq!(s.rcont(), report(3, Stop::Breakpoint(top)));

    s.set_break_enabled(top, false);
    assert!(s.add_break(top).is_ok());
    assert!(s.break_enabled(top));
    s.set_break_enabled(top, false);
    assert!(s.delete_break(top));
    assert!(!s.set_break_enabled(top, true));
    s.add_break(top).unwrap();
    assert!(s.break_enabled(top));

    let cond = Cond::parse("r1 == 2", s.machine()).unwrap();
    s.reset();
    s.add_break_if(4, Some(cond.clone())).unwrap();
    s.set_break_enabled(top, false);
    s.set_break_enabled(4, false);
    assert_eq!(s.break_cond(4), Some(&cond));
    assert!(matches!(s.cont().stop, Stop::Trap { .. }));
    s.set_break_enabled(4, true);
    s.reset();
    assert_eq!(s.cont(), report(12, Stop::Breakpoint(4)));

    let mut burn = inline(BURN_LATE, 100);
    burn.add_break(2).unwrap();
    burn.set_break_enabled(2, false);
    assert_eq!(burn.run_to_burn(), report(5, Stop::Burn(4)));
    assert_eq!(burn.run_to_rburn(), report(0, Stop::Burn(4)));
}

#[test]
fn disabled_watchpoints_keep_their_index_and_condition() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(s.add_watch(Watch::Reg(2)), Ok(0));
    assert!(s.watch_enabled(0));
    assert!(s.set_watch_enabled(0, false));
    assert!(!s.watch_enabled(0));
    assert!(!s.set_watch_enabled(1, false));
    assert!(!s.watch_enabled(1));
    assert!(matches!(s.cont().stop, Stop::Trap { .. }));
    assert_eq!(s.rcont(), report(21, Stop::Start));
    assert_eq!(s.run_until(4), report(4, Stop::Until(4)));
    s.set_watch_enabled(0, true);
    assert!(matches!(s.run_runtil(0).stop, Stop::Watchpoint(_)));
    s.reset();
    assert!(s.watch_enabled(0));
    s.set_watch_enabled(0, false);
    s.reset();
    assert!(!s.watch_enabled(0));
    assert_eq!(s.add_watch(Watch::Reg(2)), Ok(0));
    assert!(s.watch_enabled(0));
    assert!(matches!(s.cont().stop, Stop::Watchpoint(ref hits) if hits[0].0 == 0));

    let cond = Cond::parse("r1 == 1", s.machine()).unwrap();
    assert_eq!(s.add_watch_if(Watch::Reg(1), Some(cond.clone())), Ok(1));
    assert_eq!(s.add_watch(Watch::Reg(3)), Ok(2));
    s.set_watch_enabled(1, false);
    s.set_watch_enabled(2, false);
    assert_eq!(s.unwatch(0), Some(Watch::Reg(2)));
    assert_eq!(s.watches(), &[Watch::Reg(1), Watch::Reg(3)]);
    assert_eq!(s.watch_cond(0), Some(&cond));
    assert_eq!((s.watch_enabled(0), s.watch_enabled(1)), (false, false));
    s.set_watch_enabled(1, true);
    assert_eq!(s.unwatch(0), Some(Watch::Reg(1)));
    assert!(s.watch_enabled(0));
    assert!(!s.watch_enabled(1));
}

#[test]
fn enable_and_disable_commands_list_and_report() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(
        ok(
            &mut s,
            "b top; b back if r1 == 2; w r2; w r1 if r1 == 1; disable b top; \
             disable watch 0; bl; wl; c"
        ),
        "breakpoint at pc=1 (top)\nbreakpoint at pc=4 (back) if r1 == 2\n\
         watchpoint 0: r2\nwatchpoint 1: r1 if r1 == 1\n\
         disabled breakpoint at pc=1 (top)\ndisabled watchpoint 0: r2\n\
         breakpoint at pc=1 (top) [disabled]\nbreakpoint at pc=4 (back) if r1 == 2\n\
         watchpoint 0: r2 [disabled]\nwatchpoint 1: r1 if r1 == 1\n\
         breakpoint at pc=4 (back) after 12 steps\n"
    );
    assert_eq!(
        ok(
            &mut s,
            "disable break 4; enable b 1; enable w 0; bl; wl; reset; bl"
        ),
        "disabled breakpoint at pc=4 (back)\nenabled breakpoint at pc=1 (top)\n\
         enabled watchpoint 0: r2\nbreakpoint at pc=1 (top)\n\
         breakpoint at pc=4 (back) if r1 == 2 [disabled]\n\
         watchpoint 0: r2\nwatchpoint 1: r1 if r1 == 1\nreset to pc=0\n\
         breakpoint at pc=1 (top)\nbreakpoint at pc=4 (back) if r1 == 2 [disabled]\n"
    );
    assert_eq!(
        ok(
            &mut s,
            "disable b top; disable w 0; disable w 1; until back; rc"
        ),
        "disabled breakpoint at pc=1 (top)\ndisabled watchpoint 0: r2\n\
         disabled watchpoint 1: r1\nuntil reached pc=4 (back) after 4 steps\n\
         start reached after 4 steps at pc=0\n"
    );
    for (command, message) in [
        ("disable b 3", "no breakpoint at pc=3"),
        ("enable break 99", "no breakpoint at pc=99"),
        ("disable b nowhere", "nowhere"),
        ("disable w 5", "no watchpoint 5"),
        ("enable watch x", "invalid watch index 'x'"),
        (
            "disable x 1",
            "invalid disable kind 'x': expected b, break, w, watch, d or display",
        ),
        (
            "enable",
            "usage: enable b|break PC|LABEL, enable w|watch INDEX or enable d|display ID",
        ),
        ("disable b", "usage: disable b|break PC|LABEL"),
        ("enable b top extra", "usage: enable b|break PC|LABEL"),
        ("disable w 0 1", "usage: disable b|break PC|LABEL"),
    ] {
        let error = err(&mut s, command);
        assert!(error.contains(message), "{command}: {error}");
    }
}

#[test]
fn formatted_print_shows_hex_unsigned_and_signed_words() {
    let mut s = inline(NEGATIVE, 100);
    ok(&mut s, "s 2");
    assert_eq!(
        ok(
            &mut s,
            "p/x r1; p/u r1; p/d r1; print/x r2; print/u r2; print/d r2; \
             p/x pc; p/u pc; p/d br; p/x br; p r1"
        ),
        "r1 = 0xffffffff\nr1 = 4294967295\nr1 = -1\nr2 = 0x00000007\nr2 = 7\nr2 = 7\n\
         pc = 0x00000002\npc = 2\n\
         br = 0\nbr = 0x00000000\nr1 = -1 (0xffffffff)\n"
    );
    let mut exch = fixture("op_exch.s", 100);
    assert_eq!(
        ok(&mut exch, "p/x mem[2]; print/u mem[0x2]; p/d mem[2]"),
        "mem[2] = 0x00000063\nmem[2] = 99\nmem[2] = 99\n"
    );
    let mut looped = fixture("ex_loop.s", 100);
    ok(&mut looped, "s 5");
    let before = (looped.machine().clone(), looped.position());
    assert_eq!(
        ok(&mut looped, "p/x br; p/u br; p/d br"),
        "br = 0xfffffffd\nbr = 4294967293\nbr = -3\n"
    );
    assert_eq!((looped.machine().clone(), looped.position()), before);
    for (command, message) in [
        ("p/x park[r1]", "p/x cannot format the park flag park[r1]"),
        ("print/d park[r2]", "print/d cannot format the park flag"),
        ("p/x r1 == 1", "p/x shows a value, not a condition"),
        ("p/u r1==1", "p/u shows a value, not a condition"),
        (
            "p/x 5",
            "'5' is a literal: expected rN, mem[ADDR], pc or br",
        ),
        ("p/d Live", "'Live' is a literal"),
        (
            "p/z r1",
            "invalid print format '/z': expected /x, /u, /d or /b",
        ),
        (
            "p/ r1",
            "invalid print format '/': expected /x, /u, /d or /b",
        ),
        ("print/xx r1", "invalid print format '/xx'"),
        ("p/x", "p/x requires one target: rN, mem[ADDR], pc or br"),
        ("print/u r1 r2", "print/u requires one target"),
        ("p/x r99", "invalid register 'r99'"),
        ("p/x mem[999]", "mem[999] is outside data memory"),
    ] {
        let error = err(&mut looped, command);
        assert!(error.contains(message), "{command}: {error}");
    }
}

#[test]
fn new_commands_do_not_repeat_on_an_empty_line() {
    let mut s = fixture("ex_loop.s", 100);
    let mut out = Vec::new();
    let input = "b top\ns\ndisable b top\n\np/x r1\n\nenable b top\n\n";
    run_commands(&mut s, Cursor::new(input), &mut out, "<stdin>", true).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(out.matches("stepped 1").count(), 3, "{out}");
    assert_eq!(s.position(), 4);
    assert_eq!(out.matches("r1 = 0x00000005").count(), 1, "{out}");
}

#[test]
fn help_documents_v6_commands_in_aligned_columns() {
    let help = recant_emu::debug::HELP;
    for needle in [
        "disable b|break PC|LABEL",
        "enable b|break PC|LABEL",
        "disable w|watch INDEX",
        "enable w|watch INDEX",
        "p/x|u|d|b TARGET",
        "print/x",
        "[disabled]",
        "p, print TARGET|COND",
        "rburn",
        "rpark",
        "runtil PC|LABEL",
        "stats",
        "goto STEP",
    ] {
        assert!(help.contains(needle), "{needle}");
    }
    let rows: Vec<_> = help.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    for row in rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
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
fn cli_toggles_points_prints_formats_and_keeps_goto_atomic() {
    let out = emu_ok(
        &[
            "--commands",
            "b top; w r2; disable b top; disable w 0; bl; wl; until back; \
             enable w 0; c; p/x r2; goto 5; print/d br; p/u br; p/x br",
        ],
        "ex_loop.s",
        "",
    );
    assert_eq!(
        out,
        "breakpoint at pc=1 (top)\nwatchpoint 0: r2\ndisabled breakpoint at pc=1 (top)\n\
         disabled watchpoint 0: r2\nbreakpoint at pc=1 (top) [disabled]\n\
         watchpoint 0: r2 [disabled]\nuntil reached pc=4 (back) after 4 steps\n\
         enabled watchpoint 0: r2\nwatchpoint 0 at pc=3 after 3 steps | r2: 5 -> 9\n\
         r2 = 0x00000009\nat step 5 | pc=1 (top)\nbr = -3\nbr = 4294967293\nbr = 0xfffffffd\n"
    );
    let atomic = emu_ok(
        &["--steps", "2", "--debug"],
        "op_burn.s",
        "s\ns\ns\ngoto 1\nwhere\nstats\n",
    );
    assert!(
        atomic.ends_with(
            "step limit reached after 0 steps at pc=3\nstep 3 | F pc=3 | HALT\n\
             forward steps: 3\nbackward steps: 0\nexecuted steps: 3\n\
             ops: alu=2 shift=0 branch=0 memory=0 swap=0 park=0 io=0 burn=1 control=0\n"
        ),
        "{atomic}"
    );
    let replay = emu_ok(
        &["--steps", "3", "--debug"],
        "op_burn.s",
        "s\ns\ns\ngoto 1\nwhere\n",
    );
    assert!(
        replay.ends_with("at step 1 | pc=1\nstep 1 | F pc=1 | BURN r1\n"),
        "{replay}"
    );
    for (commands, message) in [
        ("disable b 3", "--commands:1: no breakpoint at pc=3"),
        ("s; p/z r1", "--commands:2: invalid print format '/z'"),
        (
            "p/x park[r1]",
            "--commands:1: p/x cannot format the park flag",
        ),
    ] {
        let failed = emu(&["--commands", commands], "ex_loop.s", "");
        assert!(!failed.status.success(), "{commands}");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(message), "{commands}: {stderr}");
    }
}
