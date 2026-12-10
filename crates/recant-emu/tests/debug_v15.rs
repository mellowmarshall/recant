#![doc = "Debugger v15 tests: the bulk disable and enable commands and the flags register-file bounds check."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

const PROG: &str = "\
        ADDI r1, 1
one:    ADDI r1, 1
two:    ADDI r2, 5
skip:   BNZ r0, skip
three:  ADDI r1, 1
last:   HALT
";

const SMALL: &str = "\
.regs 8
        ADDI r1, 1
one:    ADDI r1, 1
        PARK r7
last:   HALT
";

const SETUP: &str = "b one if r1 == 1; b three; w r2; w r1 if r1 == 3; display r1; display/x r2";

const USAGE_DISABLE: &str =
    "usage: disable b|break PC|LABEL, disable w|watch INDEX or disable d|display ID";

const USAGE_ENABLE: &str =
    "usage: enable b|break PC|LABEL, enable w|watch INDEX or enable d|display ID";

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

fn observed(session: &mut Session) -> ((Machine, i128), String, String, String) {
    (
        snapshot(session),
        ok(session, "status"),
        ok(session, "diff prev"),
        ok(session, "bl; wl; displays"),
    )
}

fn interactive(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "stdin", true).unwrap();
    String::from_utf8(out).unwrap()
}

fn kind(command: &str, kind: &str) -> String {
    format!("invalid {command} kind '{kind}': expected b, break, w, watch, d or display")
}

fn outside(index: usize) -> String {
    format!("register r{index} is outside the register file (0..8)")
}

fn bad_flags(target: &str) -> String {
    format!("invalid flags target '{target}': expected rN")
}

fn halted(steps: u64) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Trap {
            pc: 5,
            trap: Trap::THalt,
        },
    }
}

#[test]
fn set_all_breaks_enabled_keeps_every_breakpoint_and_condition() {
    let mut s = inline(PROG, 100);
    assert_eq!(s.set_all_breaks_enabled(false), 0);
    assert_eq!(s.set_all_breaks_enabled(true), 0);
    assert!(s.breaks().is_empty());
    s.add_break(4).unwrap();
    assert_eq!(s.set_all_breaks_enabled(false), 1);
    assert!(!s.break_enabled(4));
    assert_eq!(s.set_all_breaks_enabled(true), 1);
    assert!(s.break_enabled(4));
    ok(&mut s, "b one if r1 == 1; b two");
    let cond = |s: &Session| s.break_cond(1).map(ToString::to_string);
    for _ in 0..2 {
        assert_eq!(s.set_all_breaks_enabled(false), 3);
        assert_eq!(s.breaks().iter().copied().collect::<Vec<_>>(), [1, 2, 4]);
        assert!([1, 2, 4].iter().all(|&pc| !s.break_enabled(pc)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 1"));
    }
    assert_eq!(s.cont(), halted(5));
    s.reset();
    assert!([1, 2, 4].iter().all(|&pc| !s.break_enabled(pc)));
    assert_eq!(s.breaks().len(), 3);
    assert!(s.set_break_enabled(2, true));
    assert!(s.break_enabled(2) && !s.break_enabled(1));
    for _ in 0..2 {
        assert_eq!(s.set_all_breaks_enabled(true), 3);
        assert!([1, 2, 4].iter().all(|&pc| s.break_enabled(pc)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 1"));
        assert!(s.break_cond(2).is_none() && s.break_cond(4).is_none());
    }
    assert_eq!(s.cont().stop, Stop::Breakpoint(1));
    s.reset();
    assert!([1, 2, 4].iter().all(|&pc| s.break_enabled(pc)));
    assert!(!s.break_enabled(3));
}

#[test]
fn set_all_watches_enabled_keeps_every_index_and_condition() {
    let mut s = inline(PROG, 100);
    assert_eq!(s.set_all_watches_enabled(false), 0);
    assert_eq!(s.set_all_watches_enabled(true), 0);
    assert_eq!(s.add_watch(Watch::Reg(2)).unwrap(), 0);
    assert_eq!(s.set_all_watches_enabled(false), 1);
    assert!(!s.watch_enabled(0));
    assert_eq!(s.set_all_watches_enabled(true), 1);
    assert!(s.watch_enabled(0));
    ok(&mut s, "w r1 if r1 == 3; w mem[0]");
    let order = [Watch::Reg(2), Watch::Reg(1), Watch::Mem(0)];
    let cond = |s: &Session| s.watch_cond(1).map(ToString::to_string);
    for _ in 0..2 {
        assert_eq!(s.set_all_watches_enabled(false), 3);
        assert_eq!(s.watches(), order);
        assert!((0..3).all(|index| !s.watch_enabled(index)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 3"));
    }
    assert_eq!(s.cont(), halted(5));
    s.reset();
    assert!((0..3).all(|index| !s.watch_enabled(index)));
    assert!(s.set_watch_enabled(2, true));
    assert!(s.watch_enabled(2) && !s.watch_enabled(0));
    for _ in 0..2 {
        assert_eq!(s.set_all_watches_enabled(true), 3);
        assert_eq!(s.watches(), order);
        assert!((0..3).all(|index| s.watch_enabled(index)));
        assert_eq!(cond(&s).as_deref(), Some("r1 == 3"));
        assert!(s.watch_cond(0).is_none() && s.watch_cond(2).is_none());
    }
    assert!(matches!(s.cont().stop, Stop::Watchpoint(_)));
    assert_eq!(s.position(), 3);
    s.reset();
    assert!((0..3).all(|index| s.watch_enabled(index)));
    assert!(!s.watch_enabled(3));
}

#[test]
fn set_all_displays_enabled_keeps_every_display_id() {
    let mut s = inline(PROG, 100);
    assert_eq!(s.set_all_displays_enabled(false), 0);
    assert_eq!(s.set_all_displays_enabled(true), 0);
    assert_eq!(ok(&mut s, "displays"), "no displays\n");
    ok(&mut s, "display r1");
    assert_eq!(s.set_all_displays_enabled(false), 1);
    assert_eq!(ok(&mut s, "displays"), "display 1: r1 [disabled]\n");
    assert_eq!(s.set_all_displays_enabled(true), 1);
    assert_eq!(ok(&mut s, "displays"), "display 1: r1\n");
    ok(
        &mut s,
        "display/x r2; display r1 == 3; undisplay 2; display mem[0]",
    );
    let off = "display 1: r1 [disabled]\n\
               display 3: r1 == 3 [disabled]\n\
               display 4: mem[0] [disabled]\n";
    let on = "display 1: r1\ndisplay 3: r1 == 3\ndisplay 4: mem[0]\n";
    for _ in 0..2 {
        assert_eq!(s.set_all_displays_enabled(false), 3);
        assert_eq!(ok(&mut s, "displays"), off);
    }
    let stepped = ok(&mut s, "s");
    assert_eq!(stepped, ok(&mut inline(PROG, 100), "s"));
    assert!(!stepped.contains("displays:"), "{stepped}");
    s.reset();
    assert_eq!(ok(&mut s, "displays"), off);
    assert_eq!(ok(&mut s, "enable d 3; displays"), {
        "enabled display 3: r1 == 3\n\
         display 1: r1 [disabled]\n\
         display 3: r1 == 3\n\
         display 4: mem[0] [disabled]\n"
    });
    for _ in 0..2 {
        assert_eq!(s.set_all_displays_enabled(true), 3);
        assert_eq!(ok(&mut s, "displays"), on);
    }
    s.reset();
    assert_eq!(ok(&mut s, "displays"), on);
    assert!(ok(&mut s, "display r2").starts_with("display 5: r2\n"));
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
    let prompt = "recant-emu> ";
    let expected = [
        "breakpoint at pc=1 (one)\n",
        "disabled 1 breakpoint, 0 watchpoints, 0 displays\n",
        "",
        "enabled 1 breakpoint, 0 watchpoints, 0 displays\n",
        "",
        "",
    ];
    let expected: String = expected
        .iter()
        .map(|part| format!("{prompt}{part}"))
        .collect();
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
fn flags_rejects_a_register_outside_the_register_file() {
    let mut s = inline(SMALL, 100);
    let live: String = (0..8).map(|i| format!("park[r{i}]=Live\n")).collect();
    assert_eq!(ok(&mut s, "flags"), live);
    assert_eq!(
        ok(&mut s, "flags r0; flags r7; flags R7; flags r07"),
        "park[r0]=Live\npark[r7]=Live\npark[r7]=Live\npark[r7]=Live\n"
    );
    ok(&mut s, "display r1; c");
    let parked = live.replace("park[r7]=Live", "park[r7]=Peak");
    assert_eq!(ok(&mut s, "flags"), parked);
    assert_eq!(
        ok(&mut s, "flags r0; flags r7"),
        "park[r0]=Live\npark[r7]=Peak\n"
    );
    let before = observed(&mut s);
    for (command, message) in [
        ("flags r8", outside(8)),
        ("flags R8", outside(8)),
        ("flags r08", outside(8)),
        ("flags r20", outside(20)),
        ("flags r31", outside(31)),
        ("flags r32", bad_flags("r32")),
        ("flags foo", bad_flags("foo")),
        ("flags r", bad_flags("r")),
        ("flags 8", bad_flags("8")),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let text = interactive(&mut inline(SMALL, 100), "s\nflags r8\n\nflags r7\n");
    assert!(text.contains(&format!("error: {}\n", outside(8))), "{text}");
    assert!(text.contains("park[r7]=Live\n"), "{text}");
    let mut full = inline(PROG, 100);
    assert_eq!(ok(&mut full, "flags").lines().count(), 32);
    assert_eq!(ok(&mut full, "flags r8; flags r20; flags r31"), {
        "park[r8]=Live\npark[r20]=Live\npark[r31]=Live\n"
    });
    assert_eq!(err(&mut full, "flags r32"), bad_flags("r32"));
}

#[test]
fn bad_forms_fail_and_keep_every_enabled_state() {
    let mut s = inline(PROG, 100);
    ok(&mut s, SETUP);
    ok(&mut s, "disable b three; disable w 0; disable d 2; s 2");
    let before = observed(&mut s);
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
        assert_eq!(observed(&mut s), before, "{command}");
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

#[test]
fn help_documents_the_bulk_commands_and_the_flags_bounds() {
    for sentence in [
        "disable breaks|watches|displays|all disables every breakpoint, watch or display, or all of them,",
        "and enable breaks|watches|displays|all enables them again. Each keeps every condition, watch index",
        "and display ID. Neither is a stop, repeats or changes the previous state.",
        "flags rN fails for a register outside the register file that .regs sets.",
        "disable b|break PC|LABEL       disable a breakpoint, keeping it and its condition",
        "enable d|display ID            enable a disabled display",
        "flags [rN]                     show park flags, or only the park flag of register rN",
    ] {
        assert!(HELP.contains(sentence), "{sentence}");
    }
    assert_eq!(HELP.split("\n\n").count(), 3);
    assert_eq!(HELP.split("\n\n").next().unwrap().lines().count(), 56);
    let shown = ok(&mut inline(PROG, 100), "help");
    assert_eq!(shown, HELP);
    assert!(shown.contains("disable breaks|watches|displays|all"));
    assert!(shown.contains("enable breaks|watches|displays|all"));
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
fn cli_commands_run_the_bulk_commands_on_a_stdin_program() {
    let commands = "b one if r1 == 1; b three; w r2; display r1; disable all; c; status; \
                    enable all; reset; c; bl; wl; displays; disable breaks; enable watches; c; \
                    help";
    let out = emu_ok(&["--debug", "--commands", commands], PROG);
    let expected = format!(
        "breakpoint at pc=1 (one) if r1 == 1\n\
         breakpoint at pc=4 (three)\n\
         watchpoint 0: r2\n\
         display 1: r1\n  1: r1 = 0 (0x00000000)\n\
         disabled 2 breakpoints, 1 watchpoint, 1 display\n\
         stopped: THalt at pc=5 (last) after 5 steps | machine pc=5 (last)\n\
         position: step 5 | F pc=5 (last) | HALT\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 0 | pc=0\n\
         breakpoints: 2 (2 disabled)\n\
         watchpoints: 1 (1 disabled)\n\
         displays: 1 (1 disabled)\n\
         marks: 0\n\
         executed: 5 (5 forward, 0 backward)\n\
         enabled 2 breakpoints, 1 watchpoint, 1 display\n\
         reset to pc=0\n\
         displays:\n  1: r1 = 0 (0x00000000)\n\
         breakpoint at pc=1 (one) after 1 steps\n\
         displays:\n  1: r1 = 1 (0x00000001)\n\
         breakpoint at pc=1 (one) if r1 == 1\n\
         breakpoint at pc=4 (three)\n\
         watchpoint 0: r2\n\
         display 1: r1\n\
         disabled 2 breakpoints\n\
         enabled 1 watchpoint\n\
         watchpoint 0 at pc=3 (skip) after 2 steps | r2: 0 -> 5\n\
         displays:\n  1: r1 = 2 (0x00000002)\n\
         {HELP}"
    );
    assert_eq!(out, expected);
    let flags = emu_ok(&["--debug", "--commands", "c; flags; flags r7"], SMALL);
    let shown: String = (0..7).map(|i| format!("park[r{i}]=Live\n")).collect();
    assert_eq!(
        flags,
        format!(
            "stopped: THalt at pc=3 (last) after 3 steps | machine pc=3 (last)\n\
             {shown}park[r7]=Peak\npark[r7]=Peak\n"
        )
    );
}

#[test]
fn cli_commands_report_bulk_and_flags_errors() {
    for (commands, message) in [
        ("disable BREAKS", USAGE_DISABLE.to_string()),
        ("enable", USAGE_ENABLE.to_string()),
        ("disable d", USAGE_DISABLE.to_string()),
        ("disable all extra", kind("disable", "all")),
        ("disable x 1", kind("disable", "x")),
        ("enable displays 1", kind("enable", "displays")),
        ("flags r8", outside(8)),
        ("flags r20", outside(20)),
        ("flags r32", bad_flags("r32")),
        ("flags foo", bad_flags("foo")),
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("disable all; {commands}")],
            SMALL,
        );
        assert!(!output.status.success(), "{commands}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "disabled 0 breakpoints, 0 watchpoints, 0 displays\n",
            "{commands}"
        );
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
fn cli_piped_session_runs_the_bulk_commands_and_the_flags_bounds_check() {
    let dir =
        TempDir(std::env::temp_dir().join(format!("recant-debug-v15-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, SMALL).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"b one\ndisable breaks\nc\nflags r7\nenable all\nrc\nc\nflags r8\nc\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        "breakpoint at pc=1 (one)\n\
         disabled 1 breakpoint\n\
         stopped: THalt at pc=3 (last) after 3 steps | machine pc=3 (last)\n\
         park[r7]=Peak\n\
         enabled 1 breakpoint, 0 watchpoints, 0 displays\n\
         breakpoint at pc=1 (one) after 2 steps\n\
         stopped: THalt at pc=3 (last) after 2 steps | machine pc=3 (last)\n"
    );
    assert!(stderr.ends_with(&format!(":8: {}\n", outside(8))));
    drop(dir);
    let leftover = std::env::temp_dir().join(format!("recant-debug-v15-{}", std::process::id()));
    assert!(!leftover.exists());
}
