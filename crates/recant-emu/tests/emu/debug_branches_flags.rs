use recant_emu::debug::{RunReport, Stop};
use recant_emu::machine::Trap;

use crate::debug_harness::{err, inline, interactive, invalid, observed, ok, snapshot, trapped};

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

const PLAIN: &str = "\
        ADDI r1, 1
        ADDI r1, 1
        HALT
";

const SMALL: &str = "\
.regs 8
        ADDI r1, 1
one:    ADDI r1, 1
        PARK r7
last:   HALT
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

fn branch(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Branch(pc),
    }
}

fn bad_flags(target: &str) -> String {
    format!("invalid flags target '{target}': expected rN")
}

fn outside(index: usize) -> String {
    format!("register r{index} is outside the register file (0..8)")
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
    assert_eq!(api.run_to_branch(), trapped(2, 13, Trap::THalt));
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
fn flags_rejects_bad_forms_and_registers_outside_the_register_file() {
    let mut s = inline(TAKEN, 100);
    ok(&mut s, "display r1; s 2");
    let before = observed(&mut s);
    for (command, message) in [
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
    let mut small = inline(SMALL, 100);
    let live: String = (0..8).map(|i| format!("park[r{i}]=Live\n")).collect();
    assert_eq!(ok(&mut small, "flags"), live);
    assert_eq!(
        ok(&mut small, "flags r0; flags r7; flags R7; flags r07"),
        "park[r0]=Live\npark[r7]=Live\npark[r7]=Live\npark[r7]=Live\n"
    );
    ok(&mut small, "display r1; c");
    let parked = live.replace("park[r7]=Live", "park[r7]=Peak");
    assert_eq!(ok(&mut small, "flags"), parked);
    assert_eq!(
        ok(&mut small, "flags r0; flags r7"),
        "park[r0]=Live\npark[r7]=Peak\n"
    );
    let small_before = observed(&mut small);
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
        assert_eq!(err(&mut small, command), message, "{command}");
        assert_eq!(observed(&mut small), small_before, "{command}");
    }
    let text = interactive(&mut inline(SMALL, 100), "s\nflags r8\n\nflags r7\n");
    assert!(text.contains(&format!("error: {}\n", outside(8))), "{text}");
    assert!(text.contains("park[r7]=Live\n"), "{text}");
    let mut full = inline(PLAIN, 100);
    assert_eq!(ok(&mut full, "flags").lines().count(), 32);
    assert_eq!(
        ok(&mut full, "flags r8; flags r20; flags r31"),
        "park[r8]=Live\npark[r20]=Live\npark[r31]=Live\n"
    );
    assert_eq!(err(&mut full, "flags r32"), bad_flags("r32"));
}
