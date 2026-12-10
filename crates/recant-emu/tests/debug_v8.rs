#![doc = "Debugger v8 tests: named step marks, and goto and diff against a mark."]

use std::fs;
use std::path::Path;

use recant_emu::asm::assemble;
use recant_emu::debug::{RunReport, Session, Stop, run_command_string};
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

const MIDWAY: &str = "
.pc 2
        ADDI  r1, 1
        ADDI  r1, 2
        ADDI  r1, 4
        BURN  r1
        ADDI  r2, 1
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

#[test]
fn marks_record_list_in_name_order_overwrite_and_remove() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(ok(&mut s, "marks"), "no marks\n");
    assert_eq!(
        ok(&mut s, "mark zed; s 4; mark _b-2; mark Alpha; marks"),
        "marked zed at step 0 | pc=0\n\
         F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\n\
         F pc=1 CBNZ r2, -3 | pc=2\n\
         F pc=2 ADD r2, r1 | pc=3 | r2: 0 -> 5\n\
         F pc=3 ADDI r1, -1 | pc=4 | r1: 5 -> 4\n\
         stepped 4 at pc=4 (back)\n\
         marked _b-2 at step 4 | pc=4 (back)\n\
         marked Alpha at step 4 | pc=4 (back)\n\
         Alpha: step 4 | pc=4 (back)\n\
         _b-2: step 4 | pc=4 (back)\n\
         zed: step 0 | pc=0\n"
    );
    let before = (s.machine().clone(), s.position(), s.totals().clone());
    assert_eq!(
        ok(&mut s, "sb; mark zed; marks"),
        "B pc=3 ADDI r1, -1 | pc=3 | r1: 4 -> 5\n\
         stepped 1 at pc=3\n\
         marked zed at step 3 | pc=3\n\
         Alpha: step 4 | pc=4 (back)\n\
         _b-2: step 4 | pc=4 (back)\n\
         zed: step 3 | pc=3\n"
    );
    assert_eq!(
        ok(
            &mut s,
            "s; unmark Alpha; unmark _b-2; marks; unmark zed; marks"
        ),
        "F pc=3 ADDI r1, -1 | pc=4 | r1: 5 -> 4\n\
         stepped 1 at pc=4 (back)\n\
         unmarked Alpha\nunmarked _b-2\nzed: step 3 | pc=3\nunmarked zed\nno marks\n"
    );
    assert_eq!(
        (s.machine().clone(), s.position()),
        (before.0, before.1),
        "marks do not move the machine"
    );
    assert_eq!(
        err(&mut s, "unmark zed"),
        "--commands:1: no mark named 'zed'"
    );
}

#[test]
fn goto_mark_travels_forward_and_backward_and_shows_displays() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(
        ok(&mut s, "mark start; s 3; mark mid; goto 9; mark late"),
        "marked start at step 0 | pc=0\n\
         F pc=0 ADDI r1, 5 | pc=1 | r1: 0 -> 5\n\
         F pc=1 CBNZ r2, -3 | pc=2\n\
         F pc=2 ADD r2, r1 | pc=3 | r2: 0 -> 5\n\
         stepped 3 at pc=3\n\
         marked mid at step 3 | pc=3\n\
         at step 9 | pc=1 (top)\n\
         marked late at step 9 | pc=1 (top)\n"
    );
    let late = s.machine().clone();
    assert_eq!(
        ok(&mut s, "goto @mid; where"),
        "at step 3 | pc=3\nstep 3 | F pc=3 | ADDI r1, -1\n"
    );
    assert_eq!(
        (s.position(), s.machine().regs[1], s.machine().regs[2]),
        (3, 5, 5)
    );
    assert_eq!(ok(&mut s, "goto @late"), "at step 9 | pc=1 (top)\n");
    assert_eq!((s.position(), s.machine()), (9, &late));
    assert_eq!(ok(&mut s, "goto @late"), "at step 9 | pc=1 (top)\n");
    assert_eq!(ok(&mut s, "goto @start"), "at step 0 | pc=0\n");
    assert_eq!((s.position(), s.machine()), (0, s.initial()));
    assert_eq!(
        ok(&mut s, "display r1; display/x r2; goto @mid; goto @late"),
        "display 1: r1\n  1: r1 = 0 (0x00000000)\n\
         display 2: /x r2\n  2: r2 = 0x00000000\n\
         at step 3 | pc=3\n\
         displays:\n\
         \x20 1: r1 = 5 (0x00000005)\n\
         \x20 2: r2 = 0x00000005\n\
         at step 9 | pc=1 (top)\n\
         displays:\n\
         \x20 1: r1 = 3 (0x00000003)\n\
         \x20 2: r2 = 0x00000009\n"
    );
    let mut tight = fixture("ex_loop.s", 4);
    ok(&mut tight, "s 4; s 4; mark far; goto 0; goto 0");
    assert_eq!(tight.position(), 0);
    assert_eq!(
        ok(&mut tight, "goto @far; where"),
        "step limit reached after 4 steps at pc=4 (back)\n\
         step 4 | F pc=4 (back) | BNZ r1, -3\n"
    );
    let mut breaks = fixture("ex_loop.s", 100);
    ok(&mut breaks, "s 9; mark late; goto 0; b top; w r2");
    assert_eq!(ok(&mut breaks, "goto @late"), "at step 9 | pc=1 (top)\n");
}

#[test]
fn goto_mark_replays_from_the_start_across_a_burn_horizon() {
    let mut s = inline(BURN_LATE, 100);
    ok(&mut s, "s 3; mark early; s 3; mark past");
    assert_eq!((s.position(), s.machine().regs[1]), (6, 0));
    assert_eq!(
        ok(&mut s, "goto @early; where"),
        "at step 3 | pc=3\nstep 3 | F pc=3 | ADDI r1, 1\n"
    );
    assert_eq!((s.position(), s.machine().regs[1]), (3, 3));
    assert_eq!((s.totals().forward, s.totals().backward), (9, 1));
    assert_eq!(ok(&mut s, "diff @early"), "no changes from mark @early\n");
    assert_eq!(
        ok(&mut s, "goto @past; diff @past"),
        "at step 6 | pc=6\nno changes from mark @past\n"
    );

    let mut tight = inline(BURN_LATE, 4);
    ok(&mut tight, "s 3; mark three; s 1; mark four; goto 6");
    let before = (
        tight.machine().clone(),
        tight.position(),
        tight.totals().clone(),
    );
    assert_eq!(
        ok(&mut tight, "goto @three"),
        "step limit reached after 0 steps at pc=6\n"
    );
    assert_eq!(
        ok(&mut tight, "goto @four"),
        "step limit reached after 0 steps at pc=6\n"
    );
    assert_eq!(
        (
            tight.machine().clone(),
            tight.position(),
            tight.totals().clone()
        ),
        before
    );
    assert_eq!(
        ok(&mut tight, "steps 6; goto @four"),
        "step limit: 6\nat step 4 | pc=4\n"
    );
    assert_eq!((tight.position(), tight.machine().regs[1]), (4, 4));
}

#[test]
fn goto_mark_reaches_negative_steps_backward_but_not_through_a_horizon() {
    let mut s = inline(MIDWAY, 100);
    assert_eq!(
        ok(&mut s, "sb 2; mark neg; where"),
        "B pc=1 ADDI r1, 2 | pc=1 | r1: 0 -> -2\n\
         B pc=0 ADDI r1, 1 | pc=0 | r1: -2 -> -3\n\
         stepped 2 at pc=0\n\
         marked neg at step -2 | pc=0\n\
         step -2 | F pc=0 | ADDI r1, 1\n"
    );
    let neg = s.machine().clone();
    assert_eq!(
        ok(&mut s, "s 3; mark one"),
        "F pc=0 ADDI r1, 1 | pc=1 | r1: -3 -> -2\n\
         F pc=1 ADDI r1, 2 | pc=2 | r1: -2 -> 0\n\
         F pc=2 ADDI r1, 4 | pc=3 | r1: 0 -> 4\n\
         stepped 3 at pc=3\n\
         marked one at step 1 | pc=3\n"
    );
    assert_eq!(
        ok(&mut s, "goto @neg; marks"),
        "at step -2 | pc=0\nneg: step -2 | pc=0\none: step 1 | pc=3\n"
    );
    assert_eq!((s.position(), s.machine()), (-2, &neg));
    assert_eq!(ok(&mut s, "diff @neg"), "no changes from mark @neg\n");
    assert_eq!(
        ok(&mut s, "goto @one; diff @neg"),
        "at step 1 | pc=3\npc: 0 -> 3\nr1: -3 -> 4\n"
    );
    assert_eq!(
        ok(&mut s, "goto 0; where"),
        "at step 0 | pc=2\nstep 0 | F pc=2 | ADDI r1, 4\n"
    );
    assert_eq!(s.machine(), s.initial());

    ok(&mut s, "goto 3");
    let before = (s.machine().clone(), s.position());
    assert_eq!(
        ok(&mut s, "goto @neg"),
        "stopped: THorizon at pc=3 after 1 steps | machine pc=4\n"
    );
    assert_eq!((s.position(), s.machine().pc), (2, 4));
    assert_eq!(
        ok(&mut s, "goto @one; where"),
        "at step 1 | pc=3\nstep 1 | F pc=3 | BURN r1\n"
    );
    assert_eq!(s.machine().regs[1], 4);
    assert_ne!((s.machine().clone(), s.position()), before);

    let mut api = inline(MIDWAY, 100);
    assert_eq!(api.goto_position(-2), report(2, Stop::Completed));
    assert_eq!((api.position(), api.machine()), (-2, &neg));
    let tpc = Stop::Trap {
        pc: u32::MAX,
        trap: Trap::TPc,
    };
    assert_eq!(api.goto_position(-5), report(0, tpc));
    assert_eq!(api.position(), -2);
    assert_eq!(api.goto(1), report(3, Stop::Completed));
    assert_eq!(api.goto_position(1), report(0, Stop::Completed));
}

#[test]
fn diff_mark_shows_changes_from_the_mark_snapshot() {
    let mut s = fixture("op_out_commit.s", 100);
    ok(&mut s, "mark start");
    assert_eq!(ok(&mut s, "diff @start"), "no changes from mark @start\n");
    ok(&mut s, "c");
    let whole = ok(&mut s, "diff");
    assert!(whole.contains("output: [] -> ["), "{whole}");
    assert_eq!(ok(&mut s, "diff @start"), whole);

    let mut looped = fixture("ex_loop.s", 100);
    ok(&mut looped, "s 4; mark four; s 5");
    assert_eq!(
        ok(&mut looped, "diff @four"),
        "pc: 4 -> 1\nbr: 0 -> -3\nr1: 4 -> 3\nr2: 5 -> 9\n"
    );
    assert_eq!(
        ok(&mut looped, "goto 0; diff @four"),
        "at step 0 | pc=0\npc: 4 -> 0\nr1: 4 -> 0\nr2: 5 -> 0\n"
    );
    assert_eq!(
        ok(&mut looped, "mark four; diff @four"),
        "marked four at step 0 | pc=0\nno changes from mark @four\n"
    );

    let mut park = fixture("op_park.s", 100);
    ok(&mut park, "mark live; park");
    let changed = ok(&mut park, "diff @live");
    assert!(changed.contains("park[r"), "{changed}");
    assert_eq!(
        ok(&mut park, "goto @live; diff @live"),
        "at step 0 | pc=0\nno changes from mark @live\n"
    );
}

#[test]
fn reset_keeps_marks_and_their_snapshots() {
    let mut s = fixture("ex_loop.s", 100);
    ok(
        &mut s,
        "s 4; mark four; display r1; s 2; mark six; b top; w r1",
    );
    assert_eq!(
        ok(&mut s, "reset; marks; diff @four"),
        "reset to pc=0\ndisplays:\n\x20 1: r1 = 0 (0x00000000)\n\
         four: step 4 | pc=4 (back)\nsix: step 6 | pc=2\n\
         pc: 4 -> 0\nr1: 4 -> 0\nr2: 5 -> 0\n"
    );
    assert_eq!((s.position(), s.totals().executed()), (0, 0));
    assert_eq!(
        ok(&mut s, "goto @six; diff @six"),
        "at step 6 | pc=2\ndisplays:\n\x20 1: r1 = 4 (0x00000004)\nno changes from mark @six\n"
    );
    assert_eq!(s.totals().forward, 6);
}

#[test]
fn mark_errors_are_clear_and_leave_the_session_unchanged() {
    let mut s = fixture("ex_loop.s", 100);
    ok(&mut s, "s 3; mark here; s 2");
    let before = (s.machine().clone(), s.position(), s.totals().clone());
    let previous = ok(&mut s, "diff prev");
    let listed = ok(&mut s, "marks");
    for (command, message) in [
        (
            "mark 123",
            "invalid mark name '123': expected a letter or _, then letters, digits, _ or -",
        ),
        ("mark @foo", "invalid mark name '@foo'"),
        ("mark a/b", "invalid mark name 'a/b'"),
        ("mark -a", "invalid mark name '-a'"),
        ("mark caf\u{e9}", "invalid mark name 'caf\u{e9}'"),
        ("mark", "usage: mark NAME"),
        ("mark a b", "usage: mark NAME"),
        ("marks here", "usage: marks"),
        ("unmark", "usage: unmark NAME"),
        ("unmark here extra", "usage: unmark NAME"),
        ("unmark nope", "no mark named 'nope'"),
        ("unmark @here", "no mark named '@here'"),
        ("goto @", "empty mark name after '@'"),
        ("goto @nope", "no mark named 'nope'"),
        (
            "goto @here extra",
            "invalid command or arguments for 'goto'",
        ),
        ("goto here", "invalid step number 'here'"),
        ("goto -1", "invalid step number '-1'"),
        ("goto", "invalid command or arguments for 'goto'"),
        ("diff @", "empty mark name after '@'"),
        ("diff @nope", "no mark named 'nope'"),
        (
            "diff here",
            "invalid command or arguments for 'diff' (see help): expected diff [TARGET [TARGET]] where TARGET is init, prev, now or @NAME",
        ),
        (
            "diff foo",
            "invalid command or arguments for 'diff' (see help): expected diff [TARGET [TARGET]] where TARGET is init, prev, now or @NAME",
        ),
        (
            "diff prev extra",
            "invalid command or arguments for 'diff' (see help): expected diff [TARGET [TARGET]] where TARGET is init, prev, now or @NAME",
        ),
        (
            "diff @here extra",
            "invalid command or arguments for 'diff' (see help): expected diff [TARGET [TARGET]] where TARGET is init, prev, now or @NAME",
        ),
    ] {
        let error = err(&mut s, command);
        assert!(error.contains(message), "{command}: {error}");
        assert!(error.starts_with("--commands:1: "), "{command}: {error}");
    }
    assert_eq!(
        (s.machine().clone(), s.position(), s.totals().clone()),
        before
    );
    assert_eq!(ok(&mut s, "marks"), listed);
    assert_eq!(ok(&mut s, "diff prev"), previous);
}
