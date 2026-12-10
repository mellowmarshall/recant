#![doc = "Debugger v14 tests: the branch and rbranch navigation and the flags register filter."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

const TAKEN: &str = "\
        ADDI r1, 2
top:    BNZ r1, mid
        HALT
mid:    CBNZ r1, top
pos:    BGTZ r1, far
        HALT
far:    CBGTZ r1, pos
jump:   BRA end
        HALT
end:    CBRA jump
        SWAPBR r3
        PARK r4
        PARKZ r5
last:   HALT
";

const UNTAKEN: &str = "\
        ADDI r2, 1
a:      BNZ r1, a
        CBNZ r1, a
        ADDI r2, 1
        BGTZ r1, a
        CBGTZ r1, a
        ADDI r2, 1
        HALT
";

const SWAP: &str = "\
        ADDI r3, 2
        SWAPBR r3
        HALT
        SWAPBR r3
        ADDI r1, 1
        HALT
";

const HORIZON: &str = "\
.input 5
        ADDI r1, 1
        IN_EXCH r2
        ADDI r1, 1
        ADDI r1, 1
skip:   BNZ r0, skip
        HALT
";

const PLAIN: &str = "\
        ADDI r1, 1
        ADDI r1, 1
        HALT
";

const FORWARD: [(u32, u64, &str); 7] = [
    (
        1,
        2,
        "branch at pc=1 (top) after 2 steps | machine pc=3 (mid)\n",
    ),
    (
        3,
        1,
        "branch at pc=3 (mid) after 1 steps | machine pc=4 (pos)\n",
    ),
    (
        4,
        1,
        "branch at pc=4 (pos) after 1 steps | machine pc=6 (far)\n",
    ),
    (
        6,
        1,
        "branch at pc=6 (far) after 1 steps | machine pc=7 (jump)\n",
    ),
    (
        7,
        1,
        "branch at pc=7 (jump) after 1 steps | machine pc=9 (end)\n",
    ),
    (9, 1, "branch at pc=9 (end) after 1 steps | machine pc=10\n"),
    (10, 1, "branch at pc=10 after 1 steps | machine pc=11\n"),
];

const BACKWARD: [(u32, u64, &str); 7] = [
    (10, 3, "branch at pc=10 after 3 steps | machine pc=10\n"),
    (
        9,
        1,
        "branch at pc=9 (end) after 1 steps | machine pc=9 (end)\n",
    ),
    (
        7,
        1,
        "branch at pc=7 (jump) after 1 steps | machine pc=7 (jump)\n",
    ),
    (
        6,
        1,
        "branch at pc=6 (far) after 1 steps | machine pc=6 (far)\n",
    ),
    (
        4,
        1,
        "branch at pc=4 (pos) after 1 steps | machine pc=4 (pos)\n",
    ),
    (
        3,
        1,
        "branch at pc=3 (mid) after 1 steps | machine pc=3 (mid)\n",
    ),
    (
        1,
        1,
        "branch at pc=1 (top) after 1 steps | machine pc=1 (top)\n",
    ),
];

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

fn observed(session: &mut Session) -> ((Machine, i128), String, String) {
    (
        snapshot(session),
        ok(session, "status"),
        ok(session, "diff prev"),
    )
}

fn interactive(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "stdin", true).unwrap();
    String::from_utf8(out).unwrap()
}

fn invalid(name: &str) -> String {
    format!("invalid command or arguments for '{name}' (see help)")
}

fn bad_flags(target: &str) -> String {
    format!("invalid flags target '{target}': expected rN")
}

fn branch(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Branch(pc),
    }
}

fn all_flags(parked: &[(usize, &str)]) -> String {
    (0..32)
        .map(|i| {
            let state = parked.iter().find(|&&(reg, _)| reg == i);
            format!("park[r{i}]={}\n", state.map_or("Live", |&(_, name)| name))
        })
        .collect()
}

#[test]
fn branch_stops_after_each_of_the_seven_opcodes_when_taken() {
    let mut api = inline(TAKEN, 100);
    let mut text = inline(TAKEN, 100);
    for (pc, steps, line) in FORWARD {
        assert_eq!(api.run_to_branch(), branch(steps, pc), "{line}");
        assert_eq!(ok(&mut text, "branch"), line);
    }
    assert_eq!((api.machine().pc, api.machine().br), (11, 0));
    assert_eq!(api.position(), 8);
    let halted = RunReport {
        steps: 2,
        stop: Stop::Trap {
            pc: 13,
            trap: Trap::THalt,
        },
    };
    assert_eq!(api.run_to_branch(), halted);
    assert_eq!(
        ok(&mut text, "branch"),
        "stopped: THalt at pc=13 (last) after 2 steps | machine pc=13 (last)\n"
    );
    assert_eq!(snapshot(&api), snapshot(&text));
}

#[test]
fn rbranch_undoes_each_of_the_seven_opcodes_when_taken() {
    let mut api = inline(TAKEN, 100);
    let mut text = inline(TAKEN, 100);
    api.cont();
    ok(&mut text, "c");
    assert_eq!(api.position(), 10);
    for (pc, steps, line) in BACKWARD {
        assert_eq!(api.run_to_rbranch(), branch(steps, pc), "{line}");
        assert_eq!(api.machine().pc, pc, "{line}");
        assert_eq!(ok(&mut text, "rbranch"), line);
    }
    assert_eq!((api.position(), api.machine().br), (1, 0));
    let start = RunReport {
        steps: 1,
        stop: Stop::Start,
    };
    assert_eq!(api.run_to_rbranch(), start);
    assert_eq!(
        ok(&mut text, "rbranch"),
        "start reached after 1 steps at pc=0\n"
    );
    assert_eq!(snapshot(&api), snapshot(&inline(TAKEN, 100)));
    assert_eq!(snapshot(&text), snapshot(&api));
}

#[test]
fn branch_and_rbranch_stop_on_untaken_conditional_branches() {
    let mut s = inline(UNTAKEN, 100);
    for (pc, steps) in [(1, 2), (2, 1), (4, 2), (5, 1)] {
        assert_eq!(s.run_to_branch(), branch(steps, pc));
        assert_eq!((s.machine().pc, s.machine().br), (pc + 1, 0));
    }
    assert_eq!(s.machine().regs[2], 2);
    for (pc, steps) in [(5, 1), (4, 1), (2, 2), (1, 1)] {
        assert_eq!(s.run_to_rbranch(), branch(steps, pc));
        assert_eq!((s.machine().pc, s.machine().br), (pc, 0));
    }
    assert_eq!(s.run_to_rbranch().stop, Stop::Start);
    let mut text = inline(UNTAKEN, 100);
    assert_eq!(
        ok(&mut text, "branch; branch; branch; branch; branch"),
        "branch at pc=1 (a) after 2 steps | machine pc=2\n\
         branch at pc=2 after 1 steps | machine pc=3\n\
         branch at pc=4 after 2 steps | machine pc=5\n\
         branch at pc=5 after 1 steps | machine pc=6\n\
         stopped: THalt at pc=7 after 1 steps | machine pc=7\n"
    );
    assert_eq!(
        ok(&mut text, "rbranch; rbranch; rbranch; rbranch; rbranch"),
        "branch at pc=5 after 2 steps | machine pc=5\n\
         branch at pc=4 after 1 steps | machine pc=4\n\
         branch at pc=2 after 2 steps | machine pc=2\n\
         branch at pc=1 (a) after 1 steps | machine pc=1 (a)\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn rbranch_stops_at_the_start_when_no_earlier_branch_exists() {
    let mut s = inline(PLAIN, 100);
    ok(&mut s, "s 2");
    let start = RunReport {
        steps: 2,
        stop: Stop::Start,
    };
    assert_eq!(s.run_to_rbranch(), start);
    assert_eq!(snapshot(&s), snapshot(&inline(PLAIN, 100)));
    let mut text = inline(PLAIN, 100);
    assert_eq!(
        ok(&mut text, "s 2; rbranch").lines().last(),
        Some("start reached after 2 steps at pc=0")
    );
    let mut none = inline(PLAIN, 100);
    assert_eq!(
        ok(&mut none, "branch"),
        "stopped: THalt at pc=2 after 2 steps | machine pc=2\n"
    );
}

#[test]
fn a_breakpoint_wins_over_a_branch_stop_on_the_same_step() {
    let mut s = inline(TAKEN, 100);
    s.add_break(3).unwrap();
    let hit = RunReport {
        steps: 2,
        stop: Stop::Breakpoint(3),
    };
    assert_eq!(s.run_to_branch(), hit);
    assert_eq!(s.run_to_branch(), branch(1, 3));
    assert!(s.delete_break(3));
    s.add_break(1).unwrap();
    assert_eq!(s.run_to_rbranch(), branch(1, 3));
    let back = RunReport {
        steps: 1,
        stop: Stop::Breakpoint(1),
    };
    assert_eq!(s.run_to_rbranch(), back);
    let mut text = inline(TAKEN, 100);
    assert_eq!(
        ok(&mut text, "b mid; branch; branch; db mid; b top; rbranch"),
        "breakpoint at pc=3 (mid)\n\
         breakpoint at pc=3 (mid) after 2 steps\n\
         branch at pc=3 (mid) after 1 steps | machine pc=4 (pos)\n\
         deleted breakpoint at pc=3 (mid)\n\
         breakpoint at pc=1 (top)\n\
         branch at pc=3 (mid) after 1 steps | machine pc=3 (mid)\n"
    );
    assert_eq!(
        ok(&mut text, "rbranch"),
        "breakpoint at pc=1 (top) after 1 steps\n"
    );
    let mut off = inline(TAKEN, 100);
    assert_eq!(
        ok(&mut off, "b mid; disable b mid; branch").lines().last(),
        Some("branch at pc=1 (top) after 2 steps | machine pc=3 (mid)")
    );
}

#[test]
fn a_watchpoint_wins_over_a_branch_stop_on_the_same_step() {
    let mut s = inline(SWAP, 100);
    assert_eq!(s.add_watch(Watch::Reg(3)).unwrap(), 0);
    let first = s.run_to_branch();
    assert_eq!(first.steps, 1);
    assert!(matches!(first.stop, Stop::Watchpoint(_)), "{first:?}");
    let second = s.run_to_branch();
    assert_eq!(second.steps, 1);
    assert!(matches!(second.stop, Stop::Watchpoint(_)), "{second:?}");
    assert_eq!((s.machine().pc, s.machine().br), (3, 2));
    let mut text = inline(SWAP, 100);
    assert_eq!(
        ok(
            &mut text,
            "w r3; branch; branch; dw 0; branch; rbranch; w r3; rbranch"
        ),
        "watchpoint 0: r3\n\
         watchpoint 0 at pc=1 after 1 steps | r3: 0 -> 2\n\
         watchpoint 0 at pc=3 after 1 steps | r3: 2 -> 0\n\
         removed watchpoint 0: r3\n\
         branch at pc=3 after 1 steps | machine pc=4\n\
         branch at pc=3 after 1 steps | machine pc=3\n\
         watchpoint 0: r3\n\
         watchpoint 0 at pc=1 after 1 steps | r3: 0 -> 2\n"
    );
    let mut both = inline(SWAP, 100);
    assert_eq!(
        ok(&mut both, "w r3; b 3; s; branch").lines().last(),
        Some("watchpoint 0 at pc=3 after 1 steps | r3: 2 -> 0")
    );
}

#[test]
fn branch_and_rbranch_report_traps_and_the_step_limit() {
    let mut s = inline(HORIZON, 100);
    assert_eq!(
        ok(&mut s, "steps 2; branch"),
        "step limit: 2\nstep limit reached after 2 steps at pc=2\n"
    );
    ok(&mut s, "steps 100");
    assert_eq!(s.run_to_branch(), branch(3, 4));
    let halted = RunReport {
        steps: 0,
        stop: Stop::Trap {
            pc: 5,
            trap: Trap::THalt,
        },
    };
    assert_eq!(s.run_to_branch(), halted);
    assert_eq!(
        ok(&mut s, "branch"),
        "stopped: THalt at pc=5 after 0 steps | machine pc=5\n"
    );
    assert_eq!(s.run_to_rbranch(), branch(1, 4));
    let horizon = RunReport {
        steps: 2,
        stop: Stop::Trap {
            pc: 1,
            trap: Trap::THorizon,
        },
    };
    assert_eq!(s.run_to_rbranch(), horizon);
    assert_eq!(
        ok(&mut s, "rbranch"),
        "stopped: THorizon at pc=1 after 0 steps | machine pc=2\n"
    );
    ok(&mut s, "s 2; steps 1");
    let limit = RunReport {
        steps: 1,
        stop: Stop::Limit,
    };
    assert_eq!(s.run_to_rbranch(), limit);
    assert_eq!(s.machine().pc, 3);
}

#[test]
fn branch_and_rbranch_record_the_previous_state() {
    let mut s = inline(TAKEN, 100);
    assert_eq!(
        ok(&mut s, "branch; diff prev"),
        "branch at pc=1 (top) after 2 steps | machine pc=3 (mid)\n\
         pc: 0 -> 3\nbr: 0 -> 2\nr1: 0 -> 2\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 0 | pc=0\n"));
    assert_eq!(
        ok(&mut s, "branch; diff prev"),
        "branch at pc=3 (mid) after 1 steps | machine pc=4 (pos)\n\
         pc: 3 -> 4\nbr: 2 -> 0\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 2 | pc=3 (mid)\n"));
    assert_eq!(
        ok(&mut s, "rbranch; diff prev"),
        "branch at pc=3 (mid) after 1 steps | machine pc=3 (mid)\n\
         pc: 4 -> 3\nbr: 0 -> 2\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 3 | pc=4 (pos)\n"));
    assert_eq!(ok(&mut s, "goto prev"), "at step 3 | pc=4 (pos)\n");
    assert_eq!((s.position(), s.machine().pc), (3, 4));
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=3 (mid)\n");
    let mut trapped = inline(PLAIN, 100);
    ok(&mut trapped, "s; branch");
    assert!(ok(&mut trapped, "status").contains("previous: step 1 | pc=1\n"));
}

#[test]
fn branch_and_rbranch_show_displays_and_repeat_on_an_empty_line() {
    let mut s = inline(UNTAKEN, 100);
    let text = interactive(
        &mut s,
        "display r2\nbranch\n\n\nflags r1\n\nrbranch\n\n# note\n\n",
    );
    let prompt = "recant-emu> ";
    let expected = [
        "display 1: r2\n  1: r2 = 0 (0x00000000)\n",
        "branch at pc=1 (a) after 2 steps | machine pc=2\ndisplays:\n  1: r2 = 1 (0x00000001)\n",
        "branch at pc=2 after 1 steps | machine pc=3\ndisplays:\n  1: r2 = 1 (0x00000001)\n",
        "branch at pc=4 after 2 steps | machine pc=5\ndisplays:\n  1: r2 = 2 (0x00000002)\n",
        "park[r1]=Live\n",
        "branch at pc=5 after 1 steps | machine pc=6\ndisplays:\n  1: r2 = 2 (0x00000002)\n",
        "branch at pc=5 after 1 steps | machine pc=5\ndisplays:\n  1: r2 = 2 (0x00000002)\n",
        "branch at pc=4 after 1 steps | machine pc=4\ndisplays:\n  1: r2 = 2 (0x00000002)\n",
        "",
        "branch at pc=2 after 2 steps | machine pc=2\ndisplays:\n  1: r2 = 1 (0x00000001)\n",
        "",
    ];
    let expected: String = expected
        .iter()
        .map(|part| format!("{prompt}{part}"))
        .collect();
    assert_eq!(text, expected);
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    let mut batch = inline(UNTAKEN, 100);
    let mut out = Vec::new();
    run_commands(
        &mut batch,
        Cursor::new("branch\n\n\n"),
        &mut out,
        "f",
        false,
    )
    .unwrap();
    assert_eq!(batch.position(), 2);
}

#[test]
fn flags_shows_all_registers_or_one_register_in_each_park_state() {
    let mut s = inline(TAKEN, 100);
    assert_eq!(ok(&mut s, "flags"), all_flags(&[]));
    for target in ["r0", "r1", "R1", "r01", "r4", "r5", "r31"] {
        let index: usize = target[1..].parse().unwrap();
        assert_eq!(
            ok(&mut s, &format!("flags {target}")),
            format!("park[r{index}]=Live\n"),
            "{target}"
        );
    }
    ok(&mut s, "c");
    let parked = all_flags(&[(4, "Peak"), (5, "NullZero")]);
    assert_eq!(ok(&mut s, "flags"), parked);
    assert_eq!(parked.lines().count(), 32);
    for (target, line) in [
        ("r0", "park[r0]=Live\n"),
        ("r1", "park[r1]=Live\n"),
        ("R1", "park[r1]=Live\n"),
        ("r01", "park[r1]=Live\n"),
        ("r4", "park[r4]=Peak\n"),
        ("R4", "park[r4]=Peak\n"),
        ("r04", "park[r4]=Peak\n"),
        ("r5", "park[r5]=NullZero\n"),
        ("R05", "park[r5]=NullZero\n"),
        ("r31", "park[r31]=Live\n"),
    ] {
        assert_eq!(ok(&mut s, &format!("flags {target}")), line, "{target}");
        assert!(parked.contains(line), "{target}");
    }
    ok(&mut s, "rpark");
    assert_eq!(
        ok(&mut s, "flags r5; flags r4"),
        "park[r5]=Live\npark[r4]=Peak\n"
    );
}

#[test]
fn flags_only_inspects_and_does_not_repeat() {
    let mut s = inline(TAKEN, 100);
    ok(&mut s, "display r1; b mid; w r1; mark a; c");
    let before = observed(&mut s);
    for command in ["flags", "flags r0", "flags r1", "flags R1", "flags r31"] {
        let shown = ok(&mut s, command);
        assert!(!shown.contains("displays:\n"), "{command}: {shown}");
        assert!(!shown.contains("r1 = "), "{command}: {shown}");
        assert!(
            shown.lines().all(|line| line.starts_with("park[r")),
            "{shown}"
        );
        assert_eq!(observed(&mut s), before, "{command}");
    }
    assert_eq!(s.totals().executed(), 1);
    let mut alone = inline(TAKEN, 100);
    let text = interactive(&mut alone, "flags r4\n\nflags\n\n");
    assert_eq!(alone.position(), 0);
    assert_eq!(text.matches("park[r4]=Live\n").count(), 2, "{text}");
    assert_eq!(text.matches("park[r0]=Live\n").count(), 1, "{text}");
    let mut stepped = inline(TAKEN, 100);
    let text = interactive(&mut stepped, "s\nflags r4\n\nflags\n\n");
    assert_eq!(stepped.position(), 3);
    assert_eq!(text.matches("park[r4]=Live\n").count(), 2, "{text}");
}

#[test]
fn bad_forms_fail_and_keep_the_machine_and_previous_state() {
    let mut s = inline(TAKEN, 100);
    ok(&mut s, "display r1; s 2");
    let before = observed(&mut s);
    for (command, message) in [
        ("branch 1", invalid("branch")),
        ("branch top", invalid("branch")),
        ("rbranch 1", invalid("rbranch")),
        ("rbranch x", invalid("rbranch")),
        ("branch/x", invalid("branch/x")),
        ("rbranch/x", invalid("rbranch/x")),
        ("BRANCH", invalid("BRANCH")),
        ("RBRANCH", invalid("RBRANCH")),
        ("Branch", invalid("Branch")),
        ("flags r32", bad_flags("r32")),
        ("flags foo", bad_flags("foo")),
        ("flags r", bad_flags("r")),
        ("flags 1", bad_flags("1")),
        ("flags park[r1]", bad_flags("park[r1]")),
        ("flags r1 r2", invalid("flags")),
        ("flags/x", invalid("flags/x")),
        ("flags/x r1", invalid("flags/x")),
        ("flags/", invalid("flags/")),
        ("FLAGS", invalid("FLAGS")),
        ("Flags r1", invalid("Flags")),
    ] {
        assert_eq!(err(&mut s, command), message, "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(TAKEN, 100);
    let text = interactive(&mut failing, "s\nbranch 1\n\nflags r32\n\nFLAGS\n\n");
    assert_eq!(failing.position(), 4);
    for message in [invalid("branch"), bad_flags("r32"), invalid("FLAGS")] {
        assert!(text.contains(&format!("error: {message}\n")), "{text}");
    }
    assert!(!text.contains("branch at "), "{text}");
}

#[test]
fn help_documents_v14_commands_in_aligned_columns() {
    let rows: Vec<_> = HELP.split("\n\n").next().unwrap().lines().collect();
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for row in &rows {
        assert!(row[..column].ends_with("  "), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    for (name, text) in [
        (
            "branch",
            "continue forward until a BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA or SWAPBR completes",
        ),
        (
            "rbranch",
            "continue backward until a BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA or SWAPBR is undone",
        ),
        (
            "flags [rN]",
            "show park flags, or only the park flag of register rN",
        ),
        (
            "branches",
            "list every BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA and SWAPBR in the program by PC with its labels",
        ),
        (
            "park",
            "continue forward until a PARK, WAKE, PARKZ or WAKEZ completes",
        ),
        ("rpark", "continue backward until one of those is undone"),
        ("state", "show machine state"),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert_eq!(&row[column..], text, "{row}");
    }
    let names: Vec<_> = rows.iter().map(|row| row[..column].trim_end()).collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    assert_eq!(at("branch"), at("rpark") + 1);
    assert_eq!(at("rbranch"), at("branch") + 1);
    assert_eq!(rows.len(), 56);
    for sentence in [
        "branch and rbranch stop after a branch or jump word, taken or not. Each is a stop, repeats on an",
        "empty line in a terminal and sets the state that diff prev and goto prev use. A watchpoint or",
        "breakpoint hit wins over a branch stop on the same step.",
        "flags rN shows the park flag of one register. flags only inspects: it is not a stop, does not",
        "repeat and does not change the previous state.",
        "A watchpoint or breakpoint hit wins over a burn, park or until stop on the same step.",
        "An empty line in a terminal repeats the last step, continue, burn, park or until command.",
        "find takes a mnemonic in any letter case, counts no shift amount as a register, and only inspects.",
    ] {
        assert!(HELP.contains(sentence), "{sentence}");
    }
    assert_eq!(ok(&mut inline(PLAIN, 100), "help"), HELP);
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
fn cli_commands_run_branch_rbranch_and_flags_on_a_stdin_program() {
    let forward: String = FORWARD.iter().map(|&(_, _, line)| line).collect();
    let backward: String = BACKWARD.iter().map(|&(_, _, line)| line).collect();
    let commands = "rbranch; branch; branch; branch; branch; branch; branch; branch; branch; \
                    flags r4; flags R5; flags r01; \
                    rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; rbranch; \
                    flags r4; display r1; branch; diff prev; goto prev; status";
    let out = emu_ok(&["--debug", "--commands", commands], TAKEN);
    let expected = format!(
        "stopped: TPc at pc=4294967295 after 0 steps | machine pc=0\n\
         {forward}\
         stopped: THalt at pc=13 (last) after 2 steps | machine pc=13 (last)\n\
         park[r4]=Peak\npark[r5]=NullZero\npark[r1]=Live\n\
         {backward}\
         start reached after 1 steps at pc=0\n\
         park[r4]=Live\n\
         display 1: r1\n  1: r1 = 0 (0x00000000)\n\
         branch at pc=1 (top) after 2 steps | machine pc=3 (mid)\n\
         displays:\n  1: r1 = 2 (0x00000002)\n\
         pc: 0 -> 3\nbr: 0 -> 2\nr1: 0 -> 2\n\
         at step 0 | pc=0\n\
         displays:\n  1: r1 = 0 (0x00000000)\n\
         position: step 0 | F pc=0 | ADDI r1, 2\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 2 | pc=3 (mid)\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 1\n\
         marks: 0\n\
         executed: 24 (12 forward, 12 backward)\n"
    );
    assert_eq!(out, expected);
    let flags = emu_ok(&["--debug", "--commands", "c; flags"], TAKEN);
    let parked = all_flags(&[(4, "Peak"), (5, "NullZero")]);
    assert!(flags.ends_with(&parked), "{flags}");
}

#[test]
fn cli_commands_report_branch_and_flags_errors() {
    for (commands, message) in [
        ("branch 1", invalid("branch")),
        ("rbranch x", invalid("rbranch")),
        ("branch/x", invalid("branch/x")),
        ("BRANCH", invalid("BRANCH")),
        ("flags r32", bad_flags("r32")),
        ("flags foo", bad_flags("foo")),
        ("flags r1 r2", invalid("flags")),
        ("flags/x", invalid("flags/x")),
        ("FLAGS", invalid("FLAGS")),
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("flags r4; {commands}")],
            TAKEN,
        );
        assert!(!output.status.success(), "{commands}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "park[r4]=Live\n",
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
fn cli_interactive_session_runs_branch_and_flags_from_stdin() {
    let dir =
        TempDir(std::env::temp_dir().join(format!("recant-debug-v14-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, TAKEN).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"branch\n\nbranch\nrbranch\nflags r4\nflags r32\nbranch\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        "branch at pc=1 (top) after 2 steps | machine pc=3 (mid)\n\
         branch at pc=3 (mid) after 1 steps | machine pc=4 (pos)\n\
         branch at pc=3 (mid) after 1 steps | machine pc=3 (mid)\n\
         park[r4]=Live\n"
    );
    assert!(stderr.ends_with(&format!(":6: {}\n", bad_flags("r32"))));
}
