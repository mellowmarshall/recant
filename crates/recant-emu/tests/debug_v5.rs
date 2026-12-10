#![doc = "Debugger v5 tests: print, where, goto, diff and the v4 polish fixes."]

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::debug_cond::{Cond, Operand};
use recant_emu::machine::{NULL_ZERO, PEAK, Trap};

const VALUES: &str = "
        ADDI  r1, 5
        ADDI  r3, -1
        PARK  r1
        PARKZ r4
        HALT
";

const BURN_LATE: &str = "
        ADDI  r1, 1
        ADDI  r1, 1
        ADDI  r1, 1
        ADDI  r1, 1
        BURN  r1
        ADDI  r2, 1
        HALT
";

const BURNS: &str = "
        ADDI  r1, 77
        BURN  r1
        ADDI  r2, 1
        BURN  r2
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
    run(session, commands).unwrap()
}

fn err(session: &mut Session, commands: &str) -> String {
    run(session, commands).unwrap_err()
}

fn report(steps: u64, stop: Stop) -> RunReport {
    RunReport { steps, stop }
}

fn frozen(session: &Session) -> (recant_emu::machine::Machine, i128, u64) {
    (
        session.machine().clone(),
        session.position(),
        session.totals().executed(),
    )
}

#[test]
fn print_shows_registers_memory_flags_pc_and_br() {
    let mut program = assemble(VALUES).unwrap();
    program.machine.mem[2] = -7i32 as u32;
    let mut s = Session::from_program(program, 100);
    ok(&mut s, "s 4");
    assert_eq!(
        ok(
            &mut s,
            "p r1; print r3; p r0; p mem[2]; p mem[0]; p park[r1]; p park[r4]; p park[r2]; p pc; p br"
        ),
        "r1 = 5 (0x00000005)\nr3 = -1 (0xffffffff)\nr0 = 0 (0x00000000)\n\
         mem[2] = -7 (0xfffffff9)\nmem[0] = 0 (0x00000000)\npark[r1] = Peak\n\
         park[r4] = NullZero\npark[r2] = Live\npc = 4\nbr = 0 (0x00000000)\n"
    );
    assert_eq!(s.machine().park[1], PEAK);
    assert_eq!(s.machine().park[4], NULL_ZERO);

    let mut l = fixture("ex_loop.s", 100);
    ok(&mut l, "s 5");
    assert_eq!(
        ok(&mut l, "p pc; p br; s 3; p pc"),
        "pc = 1 (top)\nbr = -3 (0xfffffffd)\n\
         F pc=1 CBNZ r2, -3 | pc=2 | br: -3 -> 0\n\
         F pc=2 ADD r2, r1 | pc=3 | r2: 5 -> 9\n\
         F pc=3 ADDI r1, -1 | pc=4 | r1: 4 -> 3\n\
         stepped 3 at pc=4 (back)\npc = 4 (back)\n"
    );
}

#[test]
fn print_evaluates_conditions_without_changing_state() {
    let mut s = fixture("ex_loop.s", 100);
    ok(&mut s, "s 12");
    let before = frozen(&s);
    assert_eq!(
        ok(
            &mut s,
            "p r1 == 2 && r2 > 0; print r1 == 1 || mem[0] < 0; p !(r1 == 1); p pc==4&&park[r1]==Live"
        ),
        "r1 == 2 && r2 > 0 = true\nr1 == 1 || mem[0] < 0 = false\n\
         !(r1 == 1) = true\npc == 4 && park[r1] == Live = true\n"
    );
    ok(&mut s, "p r1; where; diff");
    assert_eq!(frozen(&s), before);
}

#[test]
fn print_rejects_missing_literal_and_invalid_operands() {
    let mut s = fixture("ex_loop.s", 100);
    for (commands, message) in [
        ("p", "--commands:1: print requires an operand or condition"),
        (
            "print",
            "--commands:1: print requires an operand or condition",
        ),
        ("print 5", "--commands:1: '5' is a literal"),
        ("p Live", "--commands:1: 'Live' is a literal"),
        ("p mem[4]", "--commands:1: mem[4] is outside data memory"),
        ("p r40", "--commands:1: invalid register 'r40'"),
        ("p bogus", "--commands:1: invalid operand 'bogus'"),
        (
            "p r1 ==",
            "--commands:1: expected an operand at end of condition",
        ),
        ("p r1 = 1", "--commands:1: single '=' is not an operator"),
        ("p 1 == 2", "--commands:1: cannot compare two literals"),
    ] {
        let error = err(&mut s, commands);
        assert!(error.starts_with(message), "{commands}: {error}");
    }
    let m = s.machine();
    assert_eq!(Operand::parse_target("r2", m), Ok(Operand::Reg(2)));
    assert_eq!(Operand::parse_target("park[r1]", m), Ok(Operand::Park(1)));
    assert!(Operand::parse_target("7", m).is_err());
    assert_eq!(Operand::Reg(2).value(m), 0);
}

#[test]
fn where_reports_step_direction_pc_labels_and_instruction() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(ok(&mut s, "where"), "step 0 | F pc=0 | ADDI r1, 5\n");
    ok(&mut s, "s 12");
    assert_eq!(
        ok(&mut s, "where"),
        "step 12 | F pc=4 (back) | BNZ r1, -3\n"
    );
    ok(&mut s, "sb 2");
    assert_eq!(ok(&mut s, "where"), "step 10 | F pc=2 | ADD r2, r1\n");
    ok(&mut s, "goto 5");
    assert_eq!(ok(&mut s, "where"), "step 5 | F pc=1 (top) | CBNZ r2, -3\n");
    assert_eq!(s.position(), 5);
    assert!(err(&mut s, "where now").contains("invalid command or arguments for 'where'"));

    let mut off = inline("ADDI r1, 1\n", 100);
    ok(&mut off, "s");
    assert_eq!(
        ok(&mut off, "where"),
        "step 1 | F pc=1 | <outside program>\n"
    );
}

#[test]
fn goto_moves_forward_and_backward_ignoring_breaks_and_watches() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(s.goto(0), report(0, Stop::Completed));
    s.add_break(s.labels()["top"]).unwrap();
    s.add_watch(Watch::Reg(2)).unwrap();
    s.add_break_if(4, Some(Cond::parse("r1 == 3", s.machine()).unwrap()))
        .unwrap();
    assert_eq!(s.goto(12), report(12, Stop::Completed));
    assert_eq!((s.position(), s.machine().regs[2]), (12, 12));
    assert_eq!(s.goto(12), report(0, Stop::Completed));
    assert_eq!(s.goto(5), report(7, Stop::Completed));
    assert_eq!(s.position(), 5);
    let mut fresh = fixture("ex_loop.s", 100);
    fresh.goto(5);
    assert_eq!(s.machine(), fresh.machine());
    assert_eq!((s.totals().forward, s.totals().backward), (12, 7));
    assert_eq!(s.breaks().len(), 2);
    assert_eq!(s.watches(), [Watch::Reg(2)]);

    assert_eq!(
        ok(&mut s, "goto 0; goto 0; goto 5; goto 5"),
        "at step 0 | pc=0\nat step 0 | pc=0\nat step 5 | pc=1 (top)\nat step 5 | pc=1 (top)\n"
    );
}

#[test]
fn goto_replays_from_the_start_across_a_burn_horizon() {
    let mut s = inline(BURNS, 100);
    assert_eq!(s.goto(4), report(4, Stop::Completed));
    assert_eq!(s.goto(1), report(1, Stop::Completed));
    let mut fresh = inline(BURNS, 100);
    fresh.goto(1);
    assert_eq!(s.machine(), fresh.machine());
    assert_eq!(s.position(), 1);
    assert_eq!((s.totals().forward, s.totals().backward), (5, 0));
    assert_eq!(s.step_back(1, |_| Ok::<_, ()>(())).unwrap().steps, 1);
    assert_eq!(s.position(), 0);
    assert_eq!(s.machine(), s.initial());

    let mut late = inline(BURN_LATE, 100);
    late.goto(6);
    assert_eq!(late.goto(5), report(1, Stop::Completed));
    assert_eq!(late.goto(2), report(2, Stop::Completed));
    assert_eq!((late.position(), late.machine().regs[1]), (2, 2));
}

#[test]
fn goto_shares_one_step_limit_and_stops_on_traps() {
    let mut s = inline(BURN_LATE, 4);
    assert_eq!(s.goto(4), report(4, Stop::Completed));
    assert_eq!(s.goto(6), report(2, Stop::Completed));
    let (machine, totals) = (s.machine().clone(), s.totals().clone());
    assert_eq!(s.goto(4), report(0, Stop::Limit));
    assert_eq!((s.position(), s.machine().regs[2]), (6, 1));
    assert_eq!((s.machine(), s.totals()), (&machine, &totals));
    let halt = Stop::Trap {
        pc: 6,
        trap: Trap::THalt,
    };
    assert_eq!(s.goto(10), report(0, halt.clone()));
    s.reset();
    assert_eq!(s.goto(10), report(4, Stop::Limit));
    assert_eq!(s.goto(10), report(2, halt));
    assert_eq!(s.position(), 6);

    let mut limited = fixture("ex_loop.s", 5);
    assert_eq!(limited.goto(10), report(5, Stop::Limit));
    assert_eq!(limited.position(), 5);
    assert_eq!(
        ok(&mut limited, "goto 12"),
        "step limit reached after 5 steps at pc=2\n"
    );

    let mut halted = fixture("ex_loop.s", 100);
    assert_eq!(
        ok(&mut halted, "goto 50"),
        "stopped: THalt at pc=5 after 21 steps | machine pc=5\n"
    );
    assert_eq!(halted.position(), 21);
    for (commands, message) in [
        ("goto", "invalid command or arguments for 'goto'"),
        ("goto 1 2", "invalid command or arguments for 'goto'"),
        ("goto -1", "invalid step number '-1'"),
        ("goto top", "invalid step number 'top'"),
    ] {
        assert!(err(&mut halted, commands).contains(message), "{commands}");
    }
}

#[test]
fn diff_lists_every_change_from_the_initial_state() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(ok(&mut s, "diff"), "no changes from initial state\n");
    ok(&mut s, "s 5");
    assert_eq!(
        ok(&mut s, "diff"),
        "pc: 0 -> 1\nbr: 0 -> -3\nr1: 0 -> 4\nr2: 0 -> 5\n"
    );
    ok(&mut s, "rc");
    assert_eq!(ok(&mut s, "diff"), "no changes from initial state\n");
    assert!(err(&mut s, "diff all").contains("invalid command or arguments for 'diff'"));

    let mut exch = fixture("op_exch.s", 100);
    assert_eq!(
        ok(&mut exch, "goto 3; diff"),
        "at step 3 | pc=3\npc: 0 -> 3\nr1: 2 -> 3\nr2: 5 -> 0\nmem[2]: 99 -> 5\nmem[3]: 0 -> 99\n"
    );
    let mut parks = inline(VALUES, 100);
    assert_eq!(
        ok(&mut parks, "goto 4; diff"),
        "at step 4 | pc=4\npc: 0 -> 4\nr1: 0 -> 5\nr3: 0 -> -1\n\
         park[r1]: Live -> Peak\npark[r4]: Live -> NullZero\n"
    );
    let mut input = fixture("op_in_exch.s", 100);
    assert_eq!(
        ok(&mut input, "goto 2; diff"),
        "at step 2 | pc=2\npc: 0 -> 2\nr1: 0 -> 5\nr2: 0 -> 5\ninput: [5, 6] -> [6]\n"
    );
    let mut output = fixture("op_out_commit.s", 100);
    assert_eq!(
        ok(&mut output, "goto 4; diff"),
        "at step 4 | pc=4\npc: 0 -> 4\nr1: 0 -> 7\noutput: [] -> [3, 7]\n"
    );
    assert_eq!(
        ok(&mut output, "goto 0; diff"),
        "at step 0 | pc=0\nno changes from initial state\n"
    );
}

fn interactive(commands: &str) -> (Session, String) {
    let mut s = fixture("ex_loop.s", 100);
    let mut out = Vec::new();
    run_commands(&mut s, Cursor::new(commands), &mut out, "stdin", true).unwrap();
    (s, String::from_utf8(out).unwrap())
}

#[test]
fn comments_and_separators_do_not_repeat_but_empty_lines_do() {
    let (s, out) = interactive("step 2\n# comment\n;\n   # indented comment\np r1\nwhere\ndiff\n");
    assert_eq!((s.totals().forward, s.position()), (2, 2));
    assert_eq!(out.matches("stepped 2 at").count(), 1, "{out}");
    let (s, out) = interactive("step 2\n# comment\n\n");
    assert_eq!(s.position(), 4);
    assert_eq!(out.matches("stepped 2 at").count(), 2, "{out}");
    let (s, _) = interactive("step 2\np r1\nwhere\ndiff\ngoto 0\n\n");
    assert_eq!(s.position(), 2);
    let (s, out) = interactive("step 2\ngoto 7\n\n");
    assert_eq!(s.position(), 9);
    assert!(out.contains("at step 7 | pc=3"), "{out}");
}

#[test]
fn deeply_nested_conditions_fail_cleanly() {
    let s = fixture("ex_loop.s", 100);
    let m = s.machine();
    let nots = format!("{}r1 == 0", "!".repeat(200));
    let parens = format!("{}r1 == 0{}", "(".repeat(200), ")".repeat(200));
    let huge = format!("{}r1 == 0", "!(".repeat(100_000));
    for text in [nots, parens, huge] {
        assert_eq!(
            Cond::parse(&text, m),
            Err("condition is nested too deeply".into())
        );
    }
    let moderate = format!("{}r1 == 0{}", "!(".repeat(10), ")".repeat(10));
    assert!(Cond::parse(&moderate, m).unwrap().holds(m));
    let edge = format!("{}r1 == 0", "!".repeat(64));
    assert!(Cond::parse(&edge, m).unwrap().holds(m));
    let over = format!("{}r1 == 0", "!".repeat(65));
    assert!(Cond::parse(&over, m).is_err());
}

#[test]
fn until_on_a_bare_machine_value_asks_for_a_comparison() {
    let mut s = fixture("ex_loop.s", 100);
    for (commands, hint) in [
        ("until r1", "'r1' (e.g. r1 == 0)"),
        ("runtil mem[0]", "'mem[0]' (e.g. mem[0] == 0)"),
        ("until pc", "'pc' (e.g. pc == 0)"),
        ("until br", "'br' (e.g. br == 0)"),
        ("until park[r1]", "'park[r1]' (e.g. park[r1] == Live)"),
    ] {
        let error = err(&mut s, commands);
        assert_eq!(
            error,
            format!("--commands:1: expected a comparison after {hint}")
        );
    }
    assert_eq!(
        err(&mut s, "until bogus"),
        "--commands:1: unknown label `bogus`"
    );
    let mut labelled = inline("ADDI r1, 1\nbr: ADDI r2, 1\npc: HALT\n", 100);
    assert_eq!(
        ok(&mut labelled, "until br; until pc"),
        "until reached pc=1 (br) after 1 steps\nuntil reached pc=2 (pc) after 1 steps\n"
    );
}

#[test]
fn help_documents_v5_commands_in_aligned_columns() {
    let help = recant_emu::debug::HELP;
    for needle in [
        "p, print TARGET|COND",
        "where",
        "goto STEP",
        "diff",
        "runtil PC|LABEL",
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
fn cli_prints_wheres_gotos_and_diffs() {
    let out = emu_ok(
        &[
            "--commands",
            "b top; w r2; goto 12; where; p r1; p r2 == 12 && pc == 4; goto 5; where; diff",
        ],
        "ex_loop.s",
        "",
    );
    assert_eq!(
        out,
        "breakpoint at pc=1 (top)\nwatchpoint 0: r2\nat step 12 | pc=4 (back)\n\
         step 12 | F pc=4 (back) | BNZ r1, -3\nr1 = 2 (0x00000002)\n\
         r2 == 12 && pc == 4 = true\nat step 5 | pc=1 (top)\n\
         step 5 | F pc=1 (top) | CBNZ r2, -3\npc: 0 -> 1\nbr: 0 -> -3\nr1: 0 -> 4\nr2: 0 -> 5\n"
    );
    let burn = emu_ok(
        &["--debug"],
        "op_burn.s",
        "goto 3\nrburn\ngoto 1\nwhere\ndiff\nsb\nwhere\n",
    );
    assert_eq!(
        burn,
        "at step 3 | pc=3\nburn at pc=1 after 1 steps | machine pc=2\n\
         at step 1 | pc=1\nstep 1 | F pc=1 | BURN r1\npc: 0 -> 1\nr1: 0 -> 77\n\
         B pc=0 ADDI r1, 77 | pc=0 | r1: 77 -> 0\nstepped 1 at pc=0\n\
         step 0 | F pc=0 | ADDI r1, 77\n"
    );
    let failed = emu(&["--commands", "s; p 5"], "ex_loop.s", "");
    assert!(!failed.status.success());
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("--commands:2: '5' is a literal"),
        "{failed:?}"
    );
}
