use recant_emu::debug::Session;

use crate::debug_harness::{err, inline, ok, snapshot};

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

fn status_line(session: &mut Session, field: &str) -> String {
    let status = ok(session, "status");
    let line = status.lines().find(|line| line.starts_with(field));
    line.unwrap_or_else(|| panic!("{field}: {status}"))
        .to_string()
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
