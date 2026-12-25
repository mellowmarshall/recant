use recant_emu::asm::assemble;
use recant_emu::debug::Session;

use crate::debug_harness::{err, inline, interactive, invalid, observed, ok, run, snapshot};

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

const ONES: &str = "0b11111111111111111111111111111111";
const ZEROS: &str = "0b00000000000000000000000000000000";

fn status_line(session: &mut Session, field: &str) -> String {
    let status = ok(session, "status");
    let line = status.lines().find(|line| line.starts_with(field));
    line.unwrap_or_else(|| panic!("{field}: {status}"))
        .to_string()
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

#[test]
fn status_summarizes_a_fresh_session() {
    let mut s = inline(LABELLED, 100);
    assert_eq!(
        ok(&mut s, "status"),
        "position: step 0 | F pc=0 (main, start) | ADDI r1, -1\n\
         step limit: 100 (initial 100)\n\
         previous: none\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 0\n\
         marks: 0\n\
         executed: 0 (0 forward, 0 backward)\n"
    );
    let where_line = ok(&mut s, "where");
    assert_eq!(
        status_line(&mut s, "position"),
        format!("position: {}", where_line.trim_end())
    );
}

#[test]
fn status_counts_points_displays_marks_limit_and_steps() {
    let mut s = inline(LABELLED, 100);
    ok(
        &mut s,
        "b 2; b 3 if r1 == 0; w r1; w mem[2]; w r2; display r1; display/x r2; mark a",
    );
    assert_eq!(
        lines(&ok(&mut s, "status"))[3..7],
        [
            "breakpoints: 2",
            "watchpoints: 3",
            "displays: 2",
            "marks: 1"
        ]
    );
    ok(
        &mut s,
        "disable b 3; disable w 0; disable w 2; disable d 2; steps 50; s 2; sb; mark b",
    );
    assert_eq!(
        ok(&mut s, "status"),
        "position: step 1 | F pc=1 | EXCH r1, [r3]\n\
         step limit: 50 (initial 100)\n\
         previous: step 2 | pc=2 (loop)\n\
         breakpoints: 2 (1 disabled)\n\
         watchpoints: 3 (2 disabled)\n\
         displays: 2 (1 disabled)\n\
         marks: 2\n\
         executed: 3 (2 forward, 1 backward)\n"
    );
    ok(
        &mut s,
        "disable b 2; disable w 1; disable d 1; unmark a; steps reset",
    );
    assert_eq!(
        lines(&ok(&mut s, "status"))[1..7],
        [
            "step limit: 100 (initial 100)",
            "previous: step 2 | pc=2 (loop)",
            "breakpoints: 2 (2 disabled)",
            "watchpoints: 3 (3 disabled)",
            "displays: 2 (2 disabled)",
            "marks: 1"
        ]
    );
    ok(
        &mut s,
        "enable b 2; enable b 3; enable w 0; enable w 1; enable w 2; enable d 1; enable d 2; \
         db 2; dw 0; undisplay 1",
    );
    assert_eq!(
        lines(&ok(&mut s, "status"))[3..6],
        ["breakpoints: 1", "watchpoints: 2", "displays: 1"]
    );
    ok(&mut s, "reset");
    assert_eq!(
        ok(&mut s, "status"),
        "position: step 0 | F pc=0 (main, start) | ADDI r1, -1\n\
         step limit: 100 (initial 100)\n\
         previous: step 1 | pc=1\n\
         breakpoints: 1\n\
         watchpoints: 2\n\
         displays: 1\n\
         marks: 1\n\
         executed: 0 (0 forward, 0 backward)\n"
    );
}

#[test]
fn status_shows_a_position_outside_the_program_and_a_backward_direction() {
    let mut outside = inline(".pc 9\nHALT\n", 100);
    assert_eq!(
        status_line(&mut outside, "position"),
        "position: step 0 | F pc=9 | <outside program>"
    );
    let mut backward = inline(".dir bwd\n.pc 2\n.reg r1, 1\nHALT\nADDI r1, 1\nHALT\n", 100);
    ok(&mut backward, "sb");
    assert_eq!(
        status_line(&mut backward, "position"),
        "position: step -1 | B pc=1 | ADDI r1, 1"
    );
    assert_eq!(
        status_line(&mut backward, "executed"),
        "executed: 1 (0 forward, 1 backward)"
    );
}

#[test]
fn regs_formats_every_register_with_negative_values() {
    let mut s = inline(LABELLED, 100);
    ok(&mut s, "s 4");
    let before = (snapshot(&s), ok(&mut s, "status"));
    let plain = ok(&mut s, "regs");
    assert_eq!(lines(&plain).len(), 32);
    assert_eq!(lines(&plain)[..4], ["r0=0", "r1=-2", "r2=5", "r3=2"]);
    assert_eq!(lines(&plain)[31], "r31=0");
    assert_eq!(ok(&mut s, "regs/d"), plain);
    let hex = ok(&mut s, "regs/x");
    assert_eq!(
        lines(&hex)[..4],
        [
            "r0=0x00000000",
            "r1=0xfffffffe",
            "r2=0x00000005",
            "r3=0x00000002"
        ]
    );
    let unsigned = ok(&mut s, "regs/u");
    assert_eq!(
        lines(&unsigned)[..4],
        ["r0=0", "r1=4294967294", "r2=5", "r3=2"]
    );
    let binary = ok(&mut s, "regs/b");
    assert_eq!(lines(&binary)[0], format!("r0={ZEROS}"));
    assert_eq!(lines(&binary)[1], "r1=0b11111111111111111111111111111110");
    assert_eq!(lines(&binary)[2], "r2=0b00000000000000000000000000000101");
    for text in [&hex, &unsigned, &binary] {
        assert_eq!(lines(text).len(), 32);
    }
    assert_eq!((snapshot(&s), ok(&mut s, "status")), before);
}

#[test]
fn regs_always_shows_r0_as_zero() {
    let mut program = assemble(LABELLED).unwrap();
    program.machine.regs[0] = 0xdead_beef;
    let mut s = Session::from_program(program, 100);
    for (command, expected) in [
        ("regs", "r0=0".to_string()),
        ("regs/d", "r0=0".into()),
        ("regs/u", "r0=0".into()),
        ("regs/x", "r0=0x00000000".into()),
        ("regs/b", format!("r0={ZEROS}")),
    ] {
        assert_eq!(lines(&ok(&mut s, command))[0], expected, "{command}");
    }
}

#[test]
fn mem_formats_data_words_with_the_same_ranges_as_plain_mem() {
    let mut s = inline(LABELLED, 100);
    ok(&mut s, "s 4");
    let before = (snapshot(&s), ok(&mut s, "status"));
    let plain = ok(&mut s, "mem");
    assert_eq!(lines(&plain).len(), 16);
    assert_eq!(
        lines(&plain)[..4],
        ["mem[0]=0", "mem[1]=0", "mem[2]=-1", "mem[3]=0"]
    );
    assert_eq!(lines(&plain)[15], "mem[15]=0");
    assert_eq!(ok(&mut s, "mem/d"), plain);
    assert_eq!(ok(&mut s, "mem 2 1"), "mem[2]=-1\n");
    assert_eq!(ok(&mut s, "mem/d 2 1"), "mem[2]=-1\n");
    assert_eq!(ok(&mut s, "mem/x 2 1"), "mem[2]=0xffffffff\n");
    assert_eq!(ok(&mut s, "mem/u 2 1"), "mem[2]=4294967295\n");
    assert_eq!(ok(&mut s, "mem/b 2 1"), format!("mem[2]={ONES}\n"));
    assert_eq!(
        ok(&mut s, "mem/x 1 3"),
        "mem[1]=0x00000000\nmem[2]=0xffffffff\nmem[3]=0x00000000\n"
    );
    assert_eq!(ok(&mut s, "mem/u 0x12"), "mem[18]=0\nmem[19]=0\n");
    assert_eq!(ok(&mut s, "mem 18"), "mem[18]=0\nmem[19]=0\n");
    assert_eq!(lines(&ok(&mut s, "mem/x")).len(), 16);
    assert_eq!(lines(&ok(&mut s, "mem/b 3")).len(), 16);
    assert_eq!(lines(&ok(&mut s, "mem/x 0 20")).len(), 20);
    for command in [
        "mem 20",
        "mem/x 20",
        "mem/u 20",
        "mem/d 20",
        "mem/b 20",
        "mem/x 5 0",
    ] {
        assert_eq!(ok(&mut s, command), "no data words\n", "{command}");
    }
    assert_eq!((snapshot(&s), ok(&mut s, "status")), before);
    let mut empty = inline(".mem 0\nHALT\n", 100);
    assert_eq!(ok(&mut empty, "mem/x"), "no data words\n");
}

#[test]
fn inspection_errors_are_clear_and_keep_the_previous_state() {
    let mut s = inline(LABELLED, 100);
    ok(&mut s, "s 4");
    let before = observed(&mut s);
    let format = |name: &str, spec: &str| {
        format!("invalid {name} format '/{spec}': expected /x, /u, /d or /b")
    };
    for (command, message) in [
        ("labels extra", invalid("labels")),
        ("labels a b", invalid("labels")),
        ("labels/x", invalid("labels/x")),
        ("status extra", invalid("status")),
        ("status 1 2", invalid("status")),
        ("status/x", invalid("status/x")),
        ("regs 1", invalid("regs")),
        ("regs r1", invalid("regs")),
        ("regs/x r1", invalid("regs/x")),
        ("regs/d 1 2", invalid("regs/d")),
        ("regs/", format("regs", "")),
        ("regs/o", format("regs", "o")),
        ("regs/xx", format("regs", "xx")),
        ("regs/X", format("regs", "X")),
        ("regs/x/u", format("regs", "x/u")),
        ("regs/o r1", format("regs", "o")),
        ("mem/", format("mem", "")),
        ("mem/o", format("mem", "o")),
        ("mem/xx", format("mem", "xx")),
        ("mem/o 0 1", format("mem", "o")),
        ("mem/ 0 1 2", format("mem", "")),
        ("mem 0 1 2", invalid("mem")),
        ("mem/x 0 1 2", invalid("mem/x")),
        ("mem 21", "memory start is out of bounds".into()),
        ("mem/x 21", "memory start is out of bounds".into()),
        ("mem/b 99 1", "memory start is out of bounds".into()),
        ("mem 18 3", "memory range is out of bounds".into()),
        ("mem/u 18 3", "memory range is out of bounds".into()),
        ("mem/d 0 21", "memory range is out of bounds".into()),
        ("mem 0 x", "invalid memory length 'x'".into()),
        ("mem/x 0 -1", "invalid memory length '-1'".into()),
        ("mem/x -1", "invalid memory address '-1'".into()),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    assert!(run(&mut s, "mem/x bogus").is_err());
    for command in [
        "labels",
        "status",
        "regs",
        "regs/x",
        "regs/u",
        "regs/d",
        "regs/b",
        "mem",
        "mem/x",
        "mem/u 2",
        "mem/d 2 1",
        "mem/b 2 1",
    ] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains("displays:\n"), "{command}: {shown}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
}

#[test]
fn inspection_commands_show_no_displays_and_do_not_repeat() {
    let mut s = inline(HORIZON, 100);
    ok(&mut s, "display r2");
    for command in ["labels", "status", "regs/x", "mem/x"] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains("displays:\n"), "{command}: {shown}");
    }
    let text = interactive(
        &mut s,
        "s\nlabels\n\nstatus\n\nregs/x\n\nmem/x\n\ngoto now\n\n",
    );
    assert_eq!(s.position(), 6);
    assert_eq!(text.matches("no labels\n").count(), 1, "{text}");
    assert_eq!(text.matches("position: step").count(), 1, "{text}");
    assert_eq!(text.matches("r31=0x00000000\n").count(), 1, "{text}");
    assert_eq!(text.matches("mem[15]=0x00000000\n").count(), 1, "{text}");
    assert_eq!(text.matches("at step 5 | pc=5\n").count(), 1, "{text}");
    let mut failing = inline(HORIZON, 100);
    let text = interactive(&mut failing, "s\nregs/o\n\nmem 0 1 2\n\nstatus now\n\n");
    assert_eq!(failing.position(), 4);
    assert!(
        text.contains("error: invalid regs format '/o': expected /x, /u, /d or /b\n"),
        "{text}"
    );
    assert!(
        text.contains("error: invalid command or arguments for 'status' (see help)\n"),
        "{text}"
    );
}
