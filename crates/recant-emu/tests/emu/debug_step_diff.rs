use std::io::Cursor;

use recant_emu::debug::{Session, run_commands};

use crate::debug_harness::{batch, err_raw, fixture, interactive, ok};

fn prev_matches_mark(session: &mut Session, command: &str) {
    ok(session, "mark before");
    ok(session, command);
    let from_mark = ok(session, "diff @before");
    assert_ne!(from_mark, "no changes from mark @before\n", "{command}");
    assert_eq!(ok(session, "diff prev"), from_mark, "{command}");
}

#[test]
fn diff_prev_compares_with_the_state_before_each_execution_command() {
    let mut s = fixture("ex_loop.s", 100);
    assert_eq!(ok(&mut s, "diff prev"), "no previous state to diff\n");
    assert_eq!(ok(&mut s, "diff"), "no changes from initial state\n");
    ok(&mut s, "s");
    assert_eq!(ok(&mut s, "diff prev"), "pc: 0 -> 1\nr1: 0 -> 5\n");
    ok(&mut s, "s 3");
    assert_eq!(
        ok(&mut s, "diff prev"),
        "pc: 1 -> 4\nr1: 5 -> 4\nr2: 0 -> 5\n"
    );
    assert_eq!(ok(&mut s, "diff"), "pc: 0 -> 4\nr1: 0 -> 4\nr2: 0 -> 5\n");
    ok(&mut s, "sb");
    assert_eq!(ok(&mut s, "diff prev"), "pc: 4 -> 3\nr1: 4 -> 5\n");
    ok(&mut s, "s 0");
    assert_eq!(ok(&mut s, "diff prev"), "no changes from previous state\n");
    ok(&mut s, "goto 3");
    assert_eq!(ok(&mut s, "diff prev"), "no changes from previous state\n");
    ok(&mut s, "goto 5");
    assert_eq!(
        ok(&mut s, "diff prev"),
        "pc: 3 -> 1\nbr: 0 -> -3\nr1: 5 -> 4\n"
    );
    ok(&mut s, "mark five; s 2; goto @five");
    assert_eq!(
        ok(&mut s, "diff prev"),
        "pc: 3 -> 1\nbr: 0 -> -3\nr2: 9 -> 5\n"
    );
    ok(&mut s, "reset");
    assert_eq!(
        ok(&mut s, "diff prev"),
        "pc: 1 -> 0\nbr: -3 -> 0\nr1: 4 -> 0\nr2: 5 -> 0\n"
    );
    assert_eq!(ok(&mut s, "diff"), "no changes from initial state\n");
    ok(&mut s, "reset");
    assert_eq!(ok(&mut s, "diff prev"), "no changes from previous state\n");

    let mut runs = fixture("ex_loop.s", 100);
    for command in [
        "step 2",
        "b back",
        "c",
        "cont",
        "step-back 2",
        "until top",
        "until r1 == 2",
        "until if r1 == 1",
        "runtil top",
        "runtil if r1 == 3",
        "c",
        "rc",
        "rcont",
        "goto 7",
        "reset",
    ] {
        if command == "b back" {
            ok(&mut runs, command);
        } else {
            prev_matches_mark(&mut runs, command);
        }
    }
    let mut burn = fixture("op_burn.s", 100);
    prev_matches_mark(&mut burn, "burn");
    assert_eq!(ok(&mut burn, "diff prev"), "pc: 0 -> 2\n");
    ok(&mut burn, "s; rburn");
    assert_eq!(ok(&mut burn, "diff prev"), "pc: 3 -> 2\nr2: 1 -> 0\n");
    let mut park = fixture("op_park.s", 100);
    prev_matches_mark(&mut park, "park");
    prev_matches_mark(&mut park, "rpark");
}

#[test]
fn inspection_configuration_and_failed_commands_keep_the_previous_state() {
    let mut s = fixture("ex_loop.s", 100);
    ok(
        &mut s,
        "p r1; where; diff; regs; mark early; steps; b top; display r1; help",
    );
    assert_eq!(ok(&mut s, "diff prev"), "no previous state to diff\n");
    for failed in [
        "goto @missing",
        "goto abc",
        "until bogus",
        "s abc",
        "c extra",
        "reset now",
    ] {
        err_raw(&mut s, failed);
    }
    assert_eq!(ok(&mut s, "diff prev"), "no previous state to diff\n");
    ok(&mut s, "undisplay 1; db top; s 2; s");
    let previous = "pc: 2 -> 3\nr2: 0 -> 5\n";
    assert_eq!(ok(&mut s, "diff prev"), previous);
    ok(
        &mut s,
        "p r1; print r1 == 5; p/x r2; where; diff; diff prev; diff @early; regs; mem; mem 0 2; \
         flags; state; disasm; disasm 1; stats; mark m; marks; unmark m; steps; steps 7; \
         steps reset; b top; b back if r1 == 1; bl; disable b top; enable b top; db top; \
         delete back; w r1; w r2 if r2 > 0; wl; disable w 0; enable w 0; dw 1; unwatch 0; \
         display r1; display/x r2; displays; disable d 2; enable d 2; undisplay 2; undisplay 3; \
         help",
    );
    assert_eq!(ok(&mut s, "diff prev"), previous);
    for failed in [
        "goto @missing",
        "goto @",
        "goto abc",
        "goto -1",
        "until bogus",
        "until if",
        "runtil 99",
        "runtil r1 ==",
        "s abc",
        "sb -1",
        "step 1 2",
        "c extra",
        "burn 1",
        "rpark 1",
        "reset now",
        "diff foo",
        "steps 0",
        "mark 1",
        "nonsense",
    ] {
        err_raw(&mut s, failed);
        assert_eq!(ok(&mut s, "diff prev"), previous, "{failed}");
    }
    assert_eq!(ok(&mut s, "diff"), "pc: 0 -> 3\nr1: 0 -> 5\nr2: 0 -> 5\n");
    assert_eq!(s.position(), 3);
}

#[test]
fn steps_shows_sets_and_restores_the_live_step_limit() {
    let mut s = fixture("ex_loop.s", 5);
    assert_eq!(
        ok(&mut s, "steps; c"),
        "step limit: 5\nstep limit reached after 5 steps at pc=1 (top)\n"
    );
    assert_eq!(
        ok(&mut s, "steps 100; steps; c"),
        "step limit: 100\nstep limit: 100\nstopped: THalt at pc=5 after 16 steps | machine pc=5\n"
    );
    assert_eq!(
        ok(&mut s, "reset; steps; c"),
        "reset to pc=0\nstep limit: 100\nstopped: THalt at pc=5 after 21 steps | machine pc=5\n"
    );
    assert_eq!(
        ok(&mut s, "goto 0; s 50"),
        "at step 0 | pc=0\n".to_owned()
            + &{
                let mut fresh = fixture("ex_loop.s", 100);
                ok(&mut fresh, "s 50")
            }
    );
    assert_eq!(
        ok(&mut s, "steps reset; steps; reset; c"),
        "step limit: 5\nstep limit: 5\nreset to pc=0\n\
         step limit reached after 5 steps at pc=1 (top)\n"
    );
    assert_eq!(
        ok(&mut s, "steps 2; s 4; sb 4; steps 1; c; goto 9"),
        "step limit: 2\n\
         F pc=1 CBNZ r2, -3 | pc=2 | br: -3 -> 0\n\
         F pc=2 ADD r2, r1 | pc=3 | r2: 5 -> 9\n\
         step limit reached after 2 steps at pc=3\n\
         B pc=2 ADD r2, r1 | pc=2 | r2: 9 -> 5\n\
         B pc=1 CBNZ r2, -3 | pc=1 | br: 0 -> -3\n\
         step limit reached after 2 steps at pc=1 (top)\n\
         step limit: 1\n\
         step limit reached after 1 steps at pc=2\n\
         step limit reached after 1 steps at pc=3\n"
    );
    let max = u64::MAX;
    assert_eq!(
        ok(&mut s, &format!("steps {max}; steps reset")),
        format!("step limit: {max}\nstep limit: 5\n")
    );
}

#[test]
fn steps_rejects_bad_limits_and_keeps_the_current_one() {
    let mut s = fixture("ex_loop.s", 5);
    ok(&mut s, "steps 9; s 2; display r1");
    let before = (s.machine().clone(), s.position(), s.totals().clone());
    for (command, message) in [
        ("steps 0", "step limit must be at least 1"),
        ("steps -1", "invalid step limit '-1'"),
        ("steps foo", "invalid step limit 'foo'"),
        ("steps 0x10", "invalid step limit '0x10'"),
        (
            "steps 18446744073709551616",
            "invalid step limit '18446744073709551616'",
        ),
        ("steps 1 2", "usage: steps [N|reset]"),
        ("steps 10 20", "usage: steps [N|reset]"),
        ("steps reset extra", "usage: steps [N|reset]"),
        ("steps RESET", "invalid step limit 'RESET'"),
    ] {
        let error = err_raw(&mut s, command);
        assert!(error.contains(message), "{command}: {error}");
        assert_eq!(ok(&mut s, "steps"), "step limit: 9\n", "{command}");
    }
    assert_eq!(
        (s.machine().clone(), s.position(), s.totals().clone()),
        before
    );
    assert_eq!(
        ok(&mut s, "steps 3"),
        "step limit: 3\n",
        "steps shows no displays"
    );
    assert_eq!(
        ok(&mut s, "mark m; marks; diff prev; diff @m; diff; unmark m")
            .matches("displays:")
            .count(),
        0
    );
}

#[test]
fn mark_and_step_limit_commands_do_not_repeat_or_replace_the_repeated_command() {
    let mut s = fixture("ex_loop.s", 100);
    let input = "s\nmark a\n\ndiff prev\n\nsteps\n\nsteps 50\n\nmarks\n\ndiff @a\n\nunmark a\n\n\
                 steps reset\n\ngoto @nope\n\n";
    let out = interactive(&mut s, input);
    assert_eq!(out.matches("stepped 1").count(), 10, "{out}");
    assert_eq!(s.position(), 10);
    assert_eq!(out.matches("> marked a at step 1").count(), 1, "{out}");
    assert_eq!(out.matches("unmarked a").count(), 1, "{out}");
    assert_eq!(out.matches("step limit: ").count(), 3, "{out}");
    assert_eq!(
        out.matches("error: no mark named 'nope'").count(),
        1,
        "{out}"
    );

    let mut gone = fixture("ex_loop.s", 100);
    let out = interactive(&mut gone, "mark a\ns 2\ngoto @a\n\nmark b\n\n");
    assert_eq!(out.matches("> at step 0").count(), 1, "{out}");
    assert_eq!(out.matches("stepped 2").count(), 3, "{out}");
    assert_eq!(gone.position(), 4);

    let mut piped = fixture("ex_loop.s", 100);
    batch(&mut piped, "s\nmark a\n\n\n");
    assert_eq!(piped.position(), 1);
    let mut bad = fixture("ex_loop.s", 100);
    let failed = run_commands(
        &mut bad,
        Cursor::new("s\nmark a\ndiff @b\n"),
        Vec::new(),
        "stdin",
        false,
    );
    assert_eq!(failed, Err("stdin:3: no mark named 'b'".into()));
}
