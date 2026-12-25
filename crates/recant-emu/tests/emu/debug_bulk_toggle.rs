use recant_emu::debug::{RunReport, Session, Stop};
use recant_emu::machine::Trap;

use crate::debug_harness::{
    Observed, err, inline, interactive, observed, ok, prompted, snapshot, trapped,
};

const PROG: &str = "\
        ADDI r1, 1
one:    ADDI r1, 1
two:    ADDI r2, 5
skip:   BNZ r0, skip
three:  ADDI r1, 1
last:   HALT
";

const SETUP: &str = "b one if r1 == 1; b three; w r2; w r1 if r1 == 3; display r1; display/x r2";

const USAGE_DISABLE: &str =
    "usage: disable b|break PC|LABEL, disable w|watch INDEX or disable d|display ID";

const USAGE_ENABLE: &str =
    "usage: enable b|break PC|LABEL, enable w|watch INDEX or enable d|display ID";

fn kind(command: &str, kind: &str) -> String {
    format!("invalid {command} kind '{kind}': expected b, break, w, watch, d or display")
}

fn halted(steps: u64) -> RunReport {
    trapped(steps, 5, Trap::THalt)
}

fn full_state(session: &mut Session) -> (Observed, String) {
    (observed(session), ok(session, "bl; wl; displays"))
}

#[test]
fn bulk_commands_report_singular_and_plural_counts() {
    let mut s = inline(PROG, 100);
    for (command, line) in [
        ("disable breaks", "disabled 0 breakpoints\n"),
        ("enable breaks", "enabled 0 breakpoints\n"),
        ("disable watches", "disabled 0 watchpoints\n"),
        ("enable watches", "enabled 0 watchpoints\n"),
        ("disable displays", "disabled 0 displays\n"),
        ("enable displays", "enabled 0 displays\n"),
        (
            "disable all",
            "disabled 0 breakpoints, 0 watchpoints, 0 displays\n",
        ),
        (
            "enable all",
            "enabled 0 breakpoints, 0 watchpoints, 0 displays\n",
        ),
    ] {
        assert_eq!(ok(&mut s, command), line, "{command}");
    }
    ok(&mut s, "b one; w r2; display r1");
    for (command, line) in [
        ("disable breaks", "disabled 1 breakpoint\n"),
        ("enable breaks", "enabled 1 breakpoint\n"),
        ("disable watches", "disabled 1 watchpoint\n"),
        ("enable watches", "enabled 1 watchpoint\n"),
        ("disable displays", "disabled 1 display\n"),
        ("enable displays", "enabled 1 display\n"),
        (
            "disable all",
            "disabled 1 breakpoint, 1 watchpoint, 1 display\n",
        ),
        (
            "enable all",
            "enabled 1 breakpoint, 1 watchpoint, 1 display\n",
        ),
    ] {
        assert_eq!(ok(&mut s, command), line, "{command}");
    }
    ok(&mut s, "b three; w r1; undisplay 1");
    for (command, line) in [
        ("disable breaks", "disabled 2 breakpoints\n"),
        ("enable breaks", "enabled 2 breakpoints\n"),
        ("disable watches", "disabled 2 watchpoints\n"),
        ("enable watches", "enabled 2 watchpoints\n"),
        ("disable displays", "disabled 0 displays\n"),
        (
            "disable all",
            "disabled 2 breakpoints, 2 watchpoints, 0 displays\n",
        ),
        (
            "enable all",
            "enabled 2 breakpoints, 2 watchpoints, 0 displays\n",
        ),
    ] {
        assert_eq!(ok(&mut s, command), line, "{command}");
    }
    ok(&mut s, "db one; display r1; display r2; display pc");
    assert_eq!(
        ok(&mut s, "disable all; disable all; enable all"),
        "disabled 1 breakpoint, 2 watchpoints, 3 displays\n\
         disabled 1 breakpoint, 2 watchpoints, 3 displays\n\
         enabled 1 breakpoint, 2 watchpoints, 3 displays\n"
    );
}

#[test]
fn bulk_commands_mark_lists_and_status_counts() {
    let mut s = inline(PROG, 100);
    ok(&mut s, SETUP);
    let lists = "bl; wl; displays";
    let on = "breakpoint at pc=1 (one) if r1 == 1\n\
              breakpoint at pc=4 (three)\n\
              watchpoint 0: r2\n\
              watchpoint 1: r1 if r1 == 3\n\
              display 1: r1\n\
              display 2: /x r2\n";
    let off = "breakpoint at pc=1 (one) if r1 == 1 [disabled]\n\
               breakpoint at pc=4 (three) [disabled]\n\
               watchpoint 0: r2 [disabled]\n\
               watchpoint 1: r1 if r1 == 3 [disabled]\n\
               display 1: r1 [disabled]\n\
               display 2: /x r2 [disabled]\n";
    let counts = |s: &mut Session| {
        let status = ok(s, "status");
        let rows: Vec<_> = status.lines().skip(3).take(3).collect();
        rows.join("|")
    };
    assert_eq!(ok(&mut s, lists), on);
    assert_eq!(counts(&mut s), "breakpoints: 2|watchpoints: 2|displays: 2");
    assert_eq!(ok(&mut s, "disable breaks"), "disabled 2 breakpoints\n");
    assert_eq!(
        counts(&mut s),
        "breakpoints: 2 (2 disabled)|watchpoints: 2|displays: 2"
    );
    assert_eq!(
        ok(&mut s, "bl"),
        off.lines().take(2).fold(String::new(), |a, l| a + l + "\n")
    );
    assert_eq!(
        ok(&mut s, "wl; displays"),
        on.lines().skip(2).fold(String::new(), |a, l| a + l + "\n")
    );
    assert_eq!(ok(&mut s, "disable watches"), "disabled 2 watchpoints\n");
    assert_eq!(
        counts(&mut s),
        "breakpoints: 2 (2 disabled)|watchpoints: 2 (2 disabled)|displays: 2"
    );
    assert_eq!(ok(&mut s, "disable displays"), "disabled 2 displays\n");
    assert_eq!(ok(&mut s, lists), off);
    assert_eq!(
        counts(&mut s),
        "breakpoints: 2 (2 disabled)|watchpoints: 2 (2 disabled)|displays: 2 (2 disabled)"
    );
    assert_eq!(
        ok(&mut s, "enable b three; enable w 0; enable d 2"),
        "enabled breakpoint at pc=4 (three)\n\
         enabled watchpoint 0: r2\n\
         enabled display 2: /x r2\n"
    );
    assert_eq!(
        counts(&mut s),
        "breakpoints: 2 (1 disabled)|watchpoints: 2 (1 disabled)|displays: 2 (1 disabled)"
    );
    assert_eq!(
        ok(&mut s, "enable all"),
        "enabled 2 breakpoints, 2 watchpoints, 2 displays\n"
    );
    assert_eq!(ok(&mut s, lists), on);
    assert_eq!(counts(&mut s), "breakpoints: 2|watchpoints: 2|displays: 2");
    assert_eq!(
        ok(
            &mut s,
            "disable b one; disable w 1; disable d 1; disable all"
        ),
        "disabled breakpoint at pc=1 (one)\n\
         disabled watchpoint 1: r1\n\
         disabled display 1: r1\n\
         disabled 2 breakpoints, 2 watchpoints, 2 displays\n"
    );
    assert_eq!(ok(&mut s, lists), off);
    assert_eq!(
        ok(&mut s, "b two; w mem[0]; display pc; bl; wl; displays"),
        "breakpoint at pc=2 (two)\n\
         watchpoint 2: mem[0]\n\
         display 3: pc\n  3: pc = 0\n\
         breakpoint at pc=1 (one) if r1 == 1 [disabled]\n\
         breakpoint at pc=2 (two)\n\
         breakpoint at pc=4 (three) [disabled]\n\
         watchpoint 0: r2 [disabled]\n\
         watchpoint 1: r1 if r1 == 3 [disabled]\n\
         watchpoint 2: mem[0]\n\
         display 1: r1 [disabled]\n\
         display 2: /x r2 [disabled]\n\
         display 3: pc\n"
    );
}

#[test]
fn disable_all_lets_execution_run_past_every_stop_without_displays() {
    let mut off = inline(PROG, 100);
    let mut bare = inline(PROG, 100);
    ok(&mut off, SETUP);
    assert_eq!(
        ok(&mut off, "disable all"),
        "disabled 2 breakpoints, 2 watchpoints, 2 displays\n"
    );
    for command in [
        "c",
        "rc",
        "until three",
        "runtil one",
        "branch",
        "rbranch",
        "s 5",
        "sb 2",
        "until r1 == 3",
        "reset",
        "goto 4",
    ] {
        let shown = ok(&mut off, command);
        assert_eq!(shown, ok(&mut bare, command), "{command}");
        assert!(!shown.contains("displays:"), "{command}: {shown}");
        assert!(!shown.contains("breakpoint"), "{command}: {shown}");
        assert!(!shown.contains("watchpoint"), "{command}: {shown}");
        assert_eq!(snapshot(&off), snapshot(&bare), "{command}");
    }
    let mut text = inline(PROG, 100);
    assert_eq!(
        ok(&mut text, &format!("{SETUP}; disable all; c"))
            .lines()
            .last(),
        Some("stopped: THalt at pc=5 (last) after 5 steps | machine pc=5 (last)")
    );
    let mut api = inline(PROG, 100);
    ok(&mut api, SETUP);
    api.set_all_breaks_enabled(false);
    assert!(matches!(api.cont().stop, Stop::Watchpoint(_)));
    api.reset();
    api.set_all_watches_enabled(false);
    assert_eq!(api.cont(), halted(5));
    assert_eq!(api.run_to_branch(), halted(0));
    api.reset();
    api.set_all_breaks_enabled(true);
    assert_eq!(api.cont().stop, Stop::Breakpoint(1));
}

#[test]
fn enable_all_restores_every_stop_and_display() {
    let mut s = inline(PROG, 100);
    ok(&mut s, SETUP);
    assert_eq!(
        ok(&mut s, "disable all; c; reset; enable all"),
        "disabled 2 breakpoints, 2 watchpoints, 2 displays\n\
         stopped: THalt at pc=5 (last) after 5 steps | machine pc=5 (last)\n\
         reset to pc=0\n\
         enabled 2 breakpoints, 2 watchpoints, 2 displays\n"
    );
    assert_eq!(
        ok(&mut s, "c; c; c; c"),
        "breakpoint at pc=1 (one) after 1 steps\n\
         displays:\n  1: r1 = 1 (0x00000001)\n  2: r2 = 0x00000000\n\
         watchpoint 0 at pc=3 (skip) after 2 steps | r2: 0 -> 5\n\
         displays:\n  1: r1 = 2 (0x00000002)\n  2: r2 = 0x00000005\n\
         breakpoint at pc=4 (three) after 1 steps\n\
         displays:\n  1: r1 = 2 (0x00000002)\n  2: r2 = 0x00000005\n\
         watchpoint 1 at pc=5 (last) after 1 steps | r1: 2 -> 3\n\
         displays:\n  1: r1 = 3 (0x00000003)\n  2: r2 = 0x00000005\n"
    );
    assert_eq!(
        ok(
            &mut s,
            "disable breaks; disable watches; rc; enable breaks; c"
        ),
        "disabled 2 breakpoints\n\
         disabled 2 watchpoints\n\
         start reached after 5 steps at pc=0\n\
         displays:\n  1: r1 = 0 (0x00000000)\n  2: r2 = 0x00000000\n\
         enabled 2 breakpoints\n\
         breakpoint at pc=1 (one) after 1 steps\n\
         displays:\n  1: r1 = 1 (0x00000001)\n  2: r2 = 0x00000000\n"
    );
    assert_eq!(
        ok(
            &mut s,
            "disable displays; c; enable watches; enable displays; c"
        ),
        "disabled 2 displays\n\
         breakpoint at pc=4 (three) after 3 steps\n\
         enabled 2 watchpoints\n\
         enabled 2 displays\n\
         watchpoint 1 at pc=5 (last) after 1 steps | r1: 2 -> 3\n\
         displays:\n  1: r1 = 3 (0x00000003)\n  2: r2 = 0x00000005\n"
    );
}

#[test]
fn bulk_commands_do_not_repeat_and_keep_the_previous_state() {
    let mut alone = inline(PROG, 100);
    let text = interactive(&mut alone, "b one\ndisable all\n\nenable all\n\n");
    assert_eq!(alone.position(), 0);
    let expected = prompted(&[
        "breakpoint at pc=1 (one)\n",
        "disabled 1 breakpoint, 0 watchpoints, 0 displays\n",
        "",
        "enabled 1 breakpoint, 0 watchpoints, 0 displays\n",
        "",
        "",
    ]);
    assert_eq!(text, expected);
    let mut stepped = inline(PROG, 100);
    let text = interactive(
        &mut stepped,
        "display r1\ns\ndisable all\n\nenable displays\n\ndisable breaks\n\n",
    );
    assert_eq!(stepped.position(), 4);
    assert_eq!(
        text.matches("disabled 0 breakpoints, ").count(),
        1,
        "{text}"
    );
    assert_eq!(text.matches("enabled 1 display\n").count(), 1, "{text}");
    assert_eq!(
        text.matches("disabled 0 breakpoints\n").count(),
        1,
        "{text}"
    );
    assert_eq!(text.matches("displays:\n").count(), 3, "{text}");
    let mut s = inline(PROG, 100);
    ok(&mut s, "b three; w r2; s 2; s 2");
    let before = (snapshot(&s), ok(&mut s, "diff prev"));
    let totals = s.totals().executed();
    for command in [
        "disable all",
        "enable all",
        "disable breaks",
        "disable watches",
        "disable displays",
        "enable breaks",
        "enable watches",
        "enable displays",
        "disable all",
    ] {
        let shown = ok(&mut s, command);
        assert_eq!(shown.lines().count(), 1, "{command}: {shown}");
        assert_eq!((snapshot(&s), ok(&mut s, "diff prev")), before, "{command}");
        assert!(ok(&mut s, "status").contains("previous: step 2 | pc=2 (two)\n"));
        assert_eq!(s.totals().executed(), totals, "{command}");
    }
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2 (two)\n");
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(ok(&mut s, "goto prev"), "at step 3 | pc=3 (skip)\n");
}

#[test]
fn bulk_toggle_bad_forms_fail_and_keep_every_enabled_state() {
    let mut s = inline(PROG, 100);
    ok(&mut s, SETUP);
    ok(&mut s, "disable b three; disable w 0; disable d 2; s 2");
    let before = full_state(&mut s);
    for (command, message) in [
        ("disable d", USAGE_DISABLE.to_string()),
        ("enable", USAGE_ENABLE.to_string()),
        ("disable", USAGE_DISABLE.to_string()),
        ("disable x 1", kind("disable", "x")),
        ("enable displays 1", kind("enable", "displays")),
        ("disable all extra", kind("disable", "all")),
        ("enable all extra", kind("enable", "all")),
        ("disable breaks 1", kind("disable", "breaks")),
        ("enable watches 0", kind("enable", "watches")),
        ("disable all all all", USAGE_DISABLE.to_string()),
        ("disable BREAKS", USAGE_DISABLE.to_string()),
        ("enable ALL", USAGE_ENABLE.to_string()),
        ("disable All", USAGE_DISABLE.to_string()),
        ("enable Watches", USAGE_ENABLE.to_string()),
        ("disable b", USAGE_DISABLE.to_string()),
        ("enable w", USAGE_ENABLE.to_string()),
        ("disable break", USAGE_DISABLE.to_string()),
        ("enable marks", USAGE_ENABLE.to_string()),
        (
            "DISABLE all",
            "invalid command or arguments for 'DISABLE' (see help)".to_string(),
        ),
        (
            "disable/x all",
            "invalid command or arguments for 'disable/x' (see help)".to_string(),
        ),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(full_state(&mut s), before, "{command}");
    }
    let mut failing = inline(PROG, 100);
    let text = interactive(&mut failing, "s\ndisable BREAKS\n\ndisable all extra\n\n");
    assert_eq!(failing.position(), 3);
    assert!(
        text.contains(&format!("error: {USAGE_DISABLE}\n")),
        "{text}"
    );
    let extra = kind("disable", "all");
    assert!(text.contains(&format!("error: {extra}\n")), "{text}");
    assert!(!text.contains("disabled "), "{text}");
}
