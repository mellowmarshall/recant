#![doc = "Debugger v19 tests: the alu and ralu navigation and the alus static ALU instruction audit."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

const MAIN: &str = "\
.reg r1, 3
        SWAP r6, r7
first:  ADDI r1, 4
        SLLX r2, r1, 1
        XORI r3, 5
mid:    ROTL r1, 1
        SUB r1, r3
        SWAP r6, r7
last:   HALT
";

const ALL: &str = "\
.reg r1, 3
.reg r2, 5
        SWAP r6, r7
first:  ADD r1, r2
        SUB r1, r2
        XOR r3, r1
        SLLX r4, r1, 1
mid:    NEG r3
        ADDI r5, 7
        XORI r5, 2
        ANDX r6, r1, r2
        ORX r7, r1, r2
        MAC r8, r1, r2
        SLTUX r9, r1, r2
last:   HALT
";

const HORIZON: &str = "\
        ADDI r1, 1
        XORI r1, 2
        BURN r3
        ADD r4, r1
        HALT
";

const ZERO: &str = "\
        ADDI r1, 1
        ADD r0, r1
        HALT
";

const UNREACHED: &str = "\
        ADDI r1, 1
jump:   BRA end
skip:   XOR r2, r1
end:    CBRA jump
        HALT
dead:   MAC r3, r1, r1
        SLTUX r4, r1, r2
";

const OTHERS: &str = "\
.reg r1, 3
        SLLX r2, r1, 1
        SWAP r1, r2
        EXCH r3, [r4]
        PARK r5
jump:   BRA end
        HALT
end:    CBRA jump
        HALT
";

const PLAIN: &str = "\
.reg r1, 3
        SLLX r2, r1, 1
        SWAP r1, r2
        HALT
";

const SITES: &str = "\
pc=1 (first) | ADDI r1, 4
pc=3 | XORI r3, 5
pc=5 | SUB r1, r3
";

const ALL_SITES: &str = "\
pc=1 (first) | ADD r1, r2
pc=2 | SUB r1, r2
pc=3 | XOR r3, r1
pc=5 (mid) | NEG r3
pc=6 | ADDI r5, 7
pc=7 | XORI r5, 2
pc=8 | ANDX r6, r1, r2
pc=9 | ORX r7, r1, r2
pc=10 | MAC r8, r1, r2
pc=11 | SLTUX r9, r1, r2
";

const DEAD_SITES: &str = "\
pc=0 | ADDI r1, 1
pc=2 (skip) | XOR r2, r1
pc=5 (dead) | MAC r3, r1, r1
pc=6 | SLTUX r4, r1, r2
";

const ALL_STOPS: [(u64, u32); 10] = [
    (2, 1),
    (1, 2),
    (1, 3),
    (2, 5),
    (1, 6),
    (1, 7),
    (1, 8),
    (1, 9),
    (1, 10),
    (1, 11),
];

const PROMPT: &str = "recant-emu> ";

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

fn observed(session: &mut Session) -> ((Machine, i128), String, String, u64) {
    (
        snapshot(session),
        ok(session, "status"),
        ok(session, "diff prev"),
        session.totals().executed(),
    )
}

fn interactive(session: &mut Session, script: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(script), &mut out, "stdin", true).unwrap();
    String::from_utf8(out).unwrap()
}

fn prompted(parts: &[&str]) -> String {
    parts.iter().map(|part| format!("{PROMPT}{part}")).collect()
}

fn invalid(command: &str) -> String {
    format!("invalid command or arguments for '{command}' (see help)")
}

fn alu(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Alu(pc),
    }
}

fn trapped(steps: u64, pc: u32, trap: Trap) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Trap { pc, trap },
    }
}

fn regs(session: &Session) -> (u32, u32, u32) {
    let regs = &session.machine().regs;
    (regs[1], regs[2], regs[3])
}

#[test]
fn run_to_alu_stops_after_each_alu_word_then_halts() {
    let mut s = inline(MAIN, 100);
    assert_eq!(regs(&s), (3, 0, 0));
    assert_eq!(s.run_to_alu(), alu(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(regs(&s), (7, 0, 0));
    assert_eq!(s.run_to_alu(), alu(2, 3));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(regs(&s), (7, 14, 5));
    assert_eq!(s.run_to_alu(), alu(2, 5));
    assert_eq!((s.position(), s.machine().pc), (6, 6));
    assert_eq!(regs(&s), (9, 14, 5));
    assert_eq!(s.run_to_alu(), trapped(1, 7, Trap::THalt));
    assert_eq!(s.run_to_alu(), trapped(0, 7, Trap::THalt));
    assert_eq!(s.position(), 7);
    let mut text = inline(MAIN, 100);
    assert_eq!(
        ok(&mut text, "alu; alu; alu; alu; alu"),
        "alu at pc=1 (first) after 2 steps | machine pc=2\n\
         alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
         alu at pc=5 after 2 steps | machine pc=6\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         stopped: THalt at pc=7 (last) after 0 steps | machine pc=7 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
}

#[test]
fn run_to_ralu_undoes_each_alu_word_back_to_the_start() {
    let mut s = inline(MAIN, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(7, 7, Trap::THalt));
    assert_eq!(s.run_to_ralu(), alu(2, 5));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(regs(&s), (14, 14, 5));
    assert_eq!(s.run_to_ralu(), alu(2, 3));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!(regs(&s), (7, 14, 0));
    assert_eq!(s.run_to_ralu(), alu(2, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!(regs(&s), (3, 0, 0));
    let back = s.run_to_ralu();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_ralu(), inline(MAIN, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(MAIN, 100);
    assert_eq!(
        ok(&mut text, "c; ralu; ralu; ralu; ralu"),
        "stopped: THalt at pc=7 (last) after 7 steps | machine pc=7 (last)\n\
         alu at pc=5 after 2 steps | machine pc=5\n\
         alu at pc=3 after 2 steps | machine pc=3\n\
         alu at pc=1 (first) after 2 steps | machine pc=1 (first)\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn all_ten_alu_opcodes_stop_in_both_directions_and_match_the_stats_count() {
    let mut s = inline(ALL, 100);
    let start = snapshot(&s);
    for (steps, pc) in ALL_STOPS {
        assert_eq!(s.run_to_alu(), alu(steps, pc), "pc={pc}");
    }
    assert_eq!(s.run_to_alu(), trapped(0, 12, Trap::THalt));
    let regs = &s.machine().regs;
    assert_eq!(regs[1..10], [3, 5, 3u32.wrapping_neg(), 6, 5, 1, 7, 15, 1]);
    assert!(
        ok(&mut s, "stats").contains("ops: alu=10 shift=1 branch=0 memory=0 swap=1 "),
        "{}",
        ok(&mut s, "stats")
    );
    let mut undone = Vec::new();
    loop {
        let report = s.run_to_ralu();
        match report.stop {
            Stop::Alu(pc) => undone.push((report.steps, pc)),
            stop => {
                assert_eq!((report.steps, stop), (1, Stop::Start));
                break;
            }
        }
    }
    assert_eq!(
        undone,
        [
            (1, 11),
            (1, 10),
            (1, 9),
            (1, 8),
            (1, 7),
            (1, 6),
            (1, 5),
            (2, 3),
            (1, 2),
            (1, 1)
        ]
    );
    assert_eq!(snapshot(&s), start);
    let mut text = inline(ALL, 100);
    let shown = ok(&mut text, &["alu"; 11].join("; "));
    let lines: Vec<_> = shown.lines().collect();
    assert_eq!(lines.len(), 11);
    for (line, site) in lines.iter().zip(ALL_SITES.lines()) {
        let (at, word) = site.split_once(" | ").unwrap();
        assert!(line.starts_with(&format!("alu at {at} after ")), "{line}");
        let mnemonic = word.split(' ').next().unwrap();
        assert!(ok(&mut text, &format!("find {mnemonic}")).contains(site));
    }
    assert_eq!(
        lines[10],
        "stopped: THalt at pc=12 (last) after 0 steps | machine pc=12 (last)"
    );
}

#[test]
fn each_alu_opcode_alone_is_an_alu_stop_in_both_directions() {
    for (word, reg, value) in [
        ("ADD r3, r1", 3, 6),
        ("SUB r3, r1", 3, 6u32.wrapping_neg()),
        ("XOR r3, r1", 3, 6),
        ("NEG r1", 1, 6u32.wrapping_neg()),
        ("ADDI r3, 7", 3, 7),
        ("XORI r3, 7", 3, 7),
        ("ANDX r3, r1, r2", 3, 2),
        ("ORX r3, r1, r2", 3, 7),
        ("MAC r3, r1, r2", 3, 18),
        ("SLTUX r3, r2, r1", 3, 1),
    ] {
        let source =
            format!(".reg r1, 6\n.reg r2, 3\n        SWAP r6, r7\nop:     {word}\n        HALT\n");
        let mut s = inline(&source, 100);
        let before = s.machine().regs[reg];
        assert_eq!(s.run_to_alu(), alu(2, 1), "{word}");
        assert_eq!(s.machine().regs[reg], value, "{word}");
        assert_ne!(value, before, "{word}");
        assert_eq!(s.run_to_alu(), trapped(0, 2, Trap::THalt), "{word}");
        assert_eq!(s.run_to_ralu(), alu(1, 1), "{word}");
        assert_eq!((s.machine().regs[reg], s.position()), (before, 1), "{word}");
        assert_eq!(s.run_to_ralu().stop, Stop::Start, "{word}");
        let mut text = inline(&source, 100);
        assert_eq!(
            ok(&mut text, "alus; alu; alu; ralu; ralu; stats"),
            format!(
                "pc=1 (op) | {word}\n\
                 alu at pc=1 (op) after 2 steps | machine pc=2\n\
                 stopped: THalt at pc=2 after 0 steps | machine pc=2\n\
                 alu at pc=1 (op) after 1 steps | machine pc=1 (op)\n\
                 start reached after 1 steps at pc=0\n\
                 forward steps: 2\n\
                 backward steps: 2\n\
                 executed steps: 4\n\
                 ops: alu=2 shift=0 branch=0 memory=0 swap=2 park=0 io=0 burn=0 control=0\n"
            ),
            "{word}"
        );
    }
}

#[test]
fn words_outside_the_alu_family_are_not_alu_stops() {
    for (word, family) in [
        ("SLLX r2, r1, 1", "shift"),
        ("SRLX r2, r1, 1", "shift"),
        ("ROTL r1, 1", "shift"),
        ("ROTR r1, 1", "shift"),
        ("SWAP r1, r2", "swap"),
        ("CSWAP r1, r2, r3", "swap"),
        ("EXCH r3, [r4]", "memory"),
        ("MXOR r3, [r4]", "memory"),
        ("PARK r5", "park"),
        ("BURN r5", "burn"),
    ] {
        let source = format!(".reg r1, 6\nop:     {word}\n        HALT\n");
        let mut s = inline(&source, 100);
        assert_eq!(s.run_to_alu(), trapped(1, 1, Trap::THalt), "{word}");
        let stats = ok(&mut s, "stats");
        assert!(stats.contains("ops: alu=0 "), "{word}: {stats}");
        assert!(stats.contains(&format!(" {family}=1")), "{word}: {stats}");
        assert_eq!(ok(&mut s, "alus"), "no alu ops\n", "{word}");
        if family != "burn" {
            let back = s.run_to_ralu();
            assert_eq!((back.steps, back.stop), (1, Stop::Start), "{word}");
        }
    }
    let mut others = inline(OTHERS, 100);
    assert_eq!(others.run_to_alu(), trapped(6, 7, Trap::THalt));
    let stats = ok(&mut others, "stats");
    assert!(
        stats.contains("ops: alu=0 shift=1 branch=2 memory=1 swap=1 park=1 "),
        "{stats}"
    );
    let back = others.run_to_ralu();
    assert_eq!((back.steps, back.stop), (6, Stop::Start));
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_alu(), trapped(2, 2, Trap::THalt));
    assert_eq!(plain.run_to_ralu().stop, Stop::Start);
}

#[test]
fn ralu_stops_at_the_burn_horizon() {
    let mut s = inline(HORIZON, 100);
    assert_eq!(s.run_to_alu(), alu(1, 0));
    assert_eq!(s.run_to_alu(), alu(1, 1));
    assert_eq!(s.machine().regs[1], 3);
    assert_eq!(s.run_to_alu(), alu(2, 3));
    assert_eq!(s.machine().regs[4], 3);
    assert_eq!(s.run_to_alu(), trapped(0, 4, Trap::THalt));
    assert_eq!(s.run_to_ralu(), alu(1, 3));
    let held = snapshot(&s);
    assert_eq!(s.run_to_ralu(), trapped(0, 2, Trap::THorizon));
    assert_eq!(snapshot(&s), held);
    assert_eq!(s.position(), 3);
    let mut text = inline(HORIZON, 100);
    assert_eq!(
        ok(&mut text, "c; ralu; ralu; ralu"),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         alu at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
}

#[test]
fn a_watchpoint_or_breakpoint_wins_over_an_alu_stop() {
    let mut watch = inline(MAIN, 100);
    watch.add_watch(Watch::Reg(1)).unwrap();
    let hit = watch.run_to_alu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, watch.position()), (2, 2));
    assert_eq!(watch.run_to_alu(), alu(2, 3));
    let hit = watch.run_to_alu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, watch.position()), (1, 5));
    let hit = watch.run_to_alu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, watch.position()), (1, 6));
    assert_eq!(watch.run_to_alu(), trapped(1, 7, Trap::THalt));
    let hit = watch.run_to_ralu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, watch.position()), (2, 5));
    let hit = watch.run_to_ralu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, watch.position()), (1, 4));
    assert_eq!(watch.run_to_ralu(), alu(1, 3));
    let hit = watch.run_to_ralu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, watch.position()), (2, 1));
    let mut brk = inline(MAIN, 100);
    brk.add_break(3).unwrap();
    brk.add_break(5).unwrap();
    assert_eq!(brk.run_to_alu(), alu(2, 1));
    let hit = brk.run_to_alu();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(3)));
    assert_eq!(brk.run_to_alu(), alu(1, 3));
    let hit = brk.run_to_alu();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(5)));
    assert_eq!(brk.run_to_alu(), alu(1, 5));
    brk.cont();
    let hit = brk.run_to_ralu();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(5)));
    let hit = brk.run_to_ralu();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(3)));
    assert_eq!(brk.run_to_ralu(), alu(2, 1));
    let mut text = inline(MAIN, 100);
    assert_eq!(
        ok(
            &mut text,
            "w r1; b 6; alu; alu; alu; alu; alu; alu; ralu; ralu; ralu; ralu; ralu; ralu"
        ),
        "watchpoint 0: r1\n\
         breakpoint at pc=6\n\
         watchpoint 0 at pc=2 after 2 steps | r1: 3 -> 7\n\
         alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
         watchpoint 0 at pc=5 after 1 steps | r1: 7 -> 14\n\
         watchpoint 0 at pc=6 after 1 steps | r1: 14 -> 9\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         stopped: THalt at pc=7 (last) after 0 steps | machine pc=7 (last)\n\
         breakpoint at pc=6 after 1 steps\n\
         watchpoint 0 at pc=5 after 1 steps | r1: 9 -> 14\n\
         watchpoint 0 at pc=4 (mid) after 1 steps | r1: 14 -> 7\n\
         alu at pc=3 after 1 steps | machine pc=3\n\
         watchpoint 0 at pc=1 (first) after 2 steps | r1: 7 -> 3\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn a_disabled_breakpoint_or_watchpoint_lets_the_alu_stop_win() {
    let mut s = inline(MAIN, 100);
    assert_eq!(
        ok(&mut s, "b 2; w r1; disable b 2; disable w 0; alu; ralu"),
        "breakpoint at pc=2\n\
         watchpoint 0: r1\n\
         disabled breakpoint at pc=2\n\
         disabled watchpoint 0: r1\n\
         alu at pc=1 (first) after 2 steps | machine pc=2\n\
         alu at pc=1 (first) after 1 steps | machine pc=1 (first)\n"
    );
    assert_eq!(s.run_to_alu(), alu(1, 1));
    assert_eq!(s.run_to_ralu(), alu(1, 1));
    ok(&mut s, "enable b 2");
    let hit = s.run_to_alu();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(2)));
    assert_eq!(s.run_to_ralu(), alu(1, 1));
    ok(&mut s, "enable w 0");
    let hit = s.run_to_alu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    let hit = s.run_to_ralu();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!(s.position(), 1);
}

#[test]
fn alu_stops_at_the_step_limit_and_on_an_alu_trap() {
    let mut limited = inline(MAIN, 1);
    let report = limited.run_to_alu();
    assert_eq!((report.steps, report.stop), (1, Stop::Limit));
    assert_eq!(limited.position(), 1);
    assert_eq!(limited.run_to_alu(), alu(1, 1));
    let mut back = inline(MAIN, 100);
    assert_eq!(
        ok(&mut back, "c; steps 1; ralu; ralu"),
        "stopped: THalt at pc=7 (last) after 7 steps | machine pc=7 (last)\n\
         step limit: 1\n\
         step limit reached after 1 steps at pc=6\n\
         alu at pc=5 after 1 steps | machine pc=5\n"
    );
    let mut s = inline(ZERO, 100);
    let start = snapshot(&s);
    assert_eq!(s.run_to_alu(), alu(1, 0));
    assert_eq!(s.run_to_alu(), trapped(0, 1, Trap::TZero));
    assert_eq!(s.run_to_alu(), trapped(0, 1, Trap::TZero));
    assert_eq!((s.position(), s.machine().regs[1]), (1, 1));
    assert_eq!(s.run_to_ralu(), alu(1, 0));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_ralu(), inline(ZERO, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(ZERO, 100);
    assert_eq!(
        ok(&mut text, "alu; alu; ralu; steps 1; reset; alu; alu"),
        "alu at pc=0 after 1 steps | machine pc=1\n\
         stopped: TZero at pc=1 after 0 steps | machine pc=1\n\
         alu at pc=0 after 1 steps | machine pc=0\n\
         step limit: 1\n\
         reset to pc=0\n\
         alu at pc=0 after 1 steps | machine pc=1\n\
         stopped: TZero at pc=1 after 0 steps | machine pc=1\n"
    );
}

#[test]
fn alu_and_ralu_are_stops_that_set_the_previous_state_and_show_displays() {
    let mut s = inline(MAIN, 100);
    assert_eq!(
        ok(&mut s, "alu; diff prev"),
        "alu at pc=1 (first) after 2 steps | machine pc=2\n\
         pc: 0 -> 2\nr1: 3 -> 7\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 0 | pc=0\n"));
    assert_eq!(
        ok(&mut s, "alu; diff prev"),
        "alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
         pc: 2 -> 4\nr2: 0 -> 14\nr3: 0 -> 5\n"
    );
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2\n");
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(
        ok(&mut s, "c; ralu; diff prev"),
        "stopped: THalt at pc=7 (last) after 5 steps | machine pc=7 (last)\n\
         alu at pc=5 after 2 steps | machine pc=5\n\
         pc: 7 -> 5\nr1: 9 -> 14\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 7 | pc=7 (last)\n"));
    assert_eq!(ok(&mut s, "goto prev"), "at step 7 | pc=7 (last)\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 5 | pc=5\n");
    let mut shown = inline(MAIN, 100);
    assert_eq!(
        ok(&mut shown, "display r1; display/x r3; alu; alu; ralu"),
        "display 1: r1\n  1: r1 = 3 (0x00000003)\n\
         display 2: /x r3\n  2: r3 = 0x00000000\n\
         alu at pc=1 (first) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 7 (0x00000007)\n  2: r3 = 0x00000000\n\
         alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
         displays:\n  1: r1 = 7 (0x00000007)\n  2: r3 = 0x00000005\n\
         alu at pc=3 after 1 steps | machine pc=3\n\
         displays:\n  1: r1 = 7 (0x00000007)\n  2: r3 = 0x00000000\n"
    );
}

#[test]
fn an_empty_terminal_line_repeats_alu_and_ralu() {
    let mut s = inline(MAIN, 100);
    let text = interactive(&mut s, "alu\n\n\n\nralu\n\n");
    assert_eq!(
        text,
        prompted(&[
            "alu at pc=1 (first) after 2 steps | machine pc=2\n",
            "alu at pc=3 after 2 steps | machine pc=4 (mid)\n",
            "alu at pc=5 after 2 steps | machine pc=6\n",
            "stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n",
            "alu at pc=5 after 2 steps | machine pc=5\n",
            "alu at pc=3 after 2 steps | machine pc=3\n",
            "",
        ])
    );
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    let mut scripted = inline(MAIN, 100);
    let mut out = Vec::new();
    run_commands(
        &mut scripted,
        Cursor::new("alu\n\n\n"),
        &mut out,
        "script",
        false,
    )
    .unwrap();
    assert_eq!(scripted.position(), 2);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "alu at pc=1 (first) after 2 steps | machine pc=2\n"
    );
}

#[test]
fn alus_lists_every_alu_word_by_pc_with_its_labels() {
    let mut s = inline(MAIN, 100);
    assert_eq!(ok(&mut s, "alus"), SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "alus"), SITES);
    assert_eq!(ok(&mut inline(ALL, 100), "alus"), ALL_SITES);
    let mut unreached = inline(UNREACHED, 100);
    assert_eq!(ok(&mut unreached, "alus"), DEAD_SITES);
    assert_eq!(unreached.run_to_alu(), alu(1, 0));
    assert_eq!(unreached.run_to_alu(), trapped(2, 4, Trap::THalt));
    assert_eq!(unreached.machine().regs[1..5], [1, 0, 0, 0]);
    assert!(ok(&mut unreached, "stats").contains("ops: alu=1 shift=0 branch=2 "));
    assert_eq!(ok(&mut unreached, "alus"), DEAD_SITES);
    assert_eq!(unreached.run_to_ralu(), alu(3, 0));
    assert_eq!(unreached.run_to_ralu(), inline(UNREACHED, 100).rcont());
    assert_eq!(ok(&mut inline(PLAIN, 100), "alus"), "no alu ops\n");
    assert_eq!(ok(&mut inline(OTHERS, 100), "alus"), "no alu ops\n");
    assert_eq!(
        ok(&mut inline(HORIZON, 100), "alus"),
        "pc=0 | ADDI r1, 1\npc=1 | XORI r1, 2\npc=3 | ADD r4, r1\n"
    );
    assert_eq!(
        ok(
            &mut inline(ALL, 100),
            "find ADD; find SUB; find XOR; find NEG; find ADDI; find XORI; \
             find ANDX; find ORX; find MAC; find SLTUX"
        ),
        ALL_SITES
    );
}

#[test]
fn alus_only_inspects() {
    let mut s = inline(MAIN, 100);
    ok(&mut s, "display r2; b 6; w r3; alu; alu");
    let before = observed(&mut s);
    for _ in 0..3 {
        let shown = ok(&mut s, "alus");
        assert_eq!(shown, SITES);
        assert_eq!(observed(&mut s), before);
    }
    assert!(
        before.1.contains("previous: step 2 | pc=2\n"),
        "{}",
        before.1
    );
    assert_eq!(s.position(), 4);
    let mut alone = inline(MAIN, 100);
    let text = interactive(&mut alone, "alus\n\n\n");
    assert_eq!(text, prompted(&[SITES, "", "", ""]));
    assert_eq!(alone.position(), 0);
    let mut after = inline(MAIN, 100);
    let text = interactive(&mut after, "display r2\nalu\nalus\n\n");
    assert_eq!(after.position(), 4);
    assert_eq!(text.matches(SITES).count(), 1, "{text}");
    assert_eq!(text.matches("displays:\n").count(), 2, "{text}");
    assert_eq!(text.matches("alu at ").count(), 2, "{text}");
}

#[test]
fn bad_forms_fail_and_keep_the_session_state() {
    let mut s = inline(MAIN, 100);
    ok(&mut s, "display r2; alu; alu");
    let before = observed(&mut s);
    for command in [
        "alu 1",
        "ralu 1",
        "alus 1",
        "alu/x",
        "ralu/x",
        "alus/x",
        "ALU",
        "RALU",
        "ALUS",
        "alu first",
        "alus first",
        "alus/d",
        "Alu",
        "Ralu",
        "Alus",
    ] {
        let name = command.split(' ').next().unwrap();
        assert_eq!(err(&mut s, command), invalid(name), "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(MAIN, 100);
    let text = interactive(&mut failing, "alu\nalu 1\n\nALUS\n\nalus/x\n");
    assert_eq!(failing.position(), 6);
    for name in ["alu", "ALUS", "alus/x"] {
        let line = format!("error: {}\n", invalid(name));
        assert_eq!(text.matches(&line).count(), 1, "{name}: {text}");
    }
    assert_eq!(text.matches("alu at ").count(), 3, "{text}");
    assert!(!text.contains("pc=1 (first) | ADDI"), "{text}");
}

#[test]
fn help_documents_v19_commands_in_aligned_columns() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    assert_eq!(rows.len(), 68);
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for (name, text) in [
        (
            "alu",
            "continue forward until an ALU word (ADD..SLTUX) completes",
        ),
        (
            "ralu",
            "continue backward until an ALU word (ADD..SLTUX) is undone",
        ),
        (
            "alus",
            "list every ALU word (ADD, SUB, XOR, NEG, ADDI, XORI, ANDX, ORX, MAC, SLTUX) in the program by PC with its labels",
        ),
        (
            "shifts",
            "list every SLLX, SRLX, ROTL and ROTR in the program by PC with its labels",
        ),
    ] {
        let mut found = rows
            .iter()
            .filter(|row| row.starts_with(&format!("{name} ")));
        let row = found.next().unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.count(), 0, "{name}");
        assert_eq!(row[..column].trim_end(), name);
        assert_eq!(&row[column..], text, "{row}");
    }
    for row in &rows {
        assert!(row.len() > column, "{row}");
        assert!(row[..column].ends_with(' '), "{row}");
        assert!(!row[column..].starts_with(' '), "{row}");
    }
    let names: Vec<_> = rows.iter().map(|row| row[..column].trim_end()).collect();
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    assert_eq!(at("alu"), at("rshift") + 1);
    assert_eq!(at("ralu"), at("alu") + 1);
    assert_eq!(names[at("ralu") + 1], "until PC|LABEL | if COND");
    assert_eq!(at("alus"), at("shifts") + 1);
    assert_eq!(names[at("alus") + 1], "find MNEMONIC|rN");
    for sentence in [
        "alu and ralu stop after an ADD, SUB, XOR, NEG, ADDI, XORI, ANDX, ORX, MAC or SLTUX word.\n",
        "Each is a stop, repeats on an empty line in a terminal and sets the state that diff prev and\n",
        "goto prev use. A watchpoint or breakpoint hit wins over an alu stop on the same step.\n",
        "alus lists every ADD, SUB, XOR, NEG, ADDI, XORI, ANDX, ORX, MAC and SLTUX in the program by PC, reached or not, and only inspects.",
        "shifts lists every SLLX, SRLX, ROTL and ROTR in the program by PC, reached or not, and only inspects.\n",
        "hit wins over a shift stop on the same step.\n",
    ] {
        assert!(paragraphs[1].contains(sentence), "{sentence}");
    }
    assert!(paragraphs[1].ends_with("reached or not, and only inspects."));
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
fn cli_commands_run_alu_ralu_and_alus_on_a_stdin_program() {
    let commands = "alus; display r1; alu; diff prev; alu; alu; alu; \
                    ralu; ralu; ralu; ralu; status; help";
    let out = emu_ok(&["--debug", "--commands", commands], MAIN);
    let expected = format!(
        "{SITES}\
         display 1: r1\n  1: r1 = 3 (0x00000003)\n\
         alu at pc=1 (first) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 7 (0x00000007)\n\
         pc: 0 -> 2\nr1: 3 -> 7\n\
         alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
         displays:\n  1: r1 = 7 (0x00000007)\n\
         alu at pc=5 after 2 steps | machine pc=6\n\
         displays:\n  1: r1 = 9 (0x00000009)\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         displays:\n  1: r1 = 9 (0x00000009)\n\
         alu at pc=5 after 2 steps | machine pc=5\n\
         displays:\n  1: r1 = 14 (0x0000000e)\n\
         alu at pc=3 after 2 steps | machine pc=3\n\
         displays:\n  1: r1 = 7 (0x00000007)\n\
         alu at pc=1 (first) after 2 steps | machine pc=1 (first)\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         start reached after 1 steps at pc=0\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         position: step 0 | F pc=0 | SWAP r6, r7\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 1 | pc=1 (first)\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 1\n\
         marks: 0\n\
         executed: 14 (7 forward, 7 backward)\n\
         {HELP}"
    );
    assert_eq!(out, expected);
    let every = ["alu"; 10].join("; ");
    let out = emu_ok(
        &["--debug", "--commands", &format!("alus; {every}; stats")],
        ALL,
    );
    let stops: String = ALL_STOPS
        .iter()
        .zip(ALL_SITES.lines())
        .map(|(&(steps, pc), site)| {
            let at = site.split_once(" | ").unwrap().0;
            let landed = if pc == 11 { " (last)" } else { "" };
            let next = pc + 1;
            format!("alu at {at} after {steps} steps | machine pc={next}{landed}\n")
        })
        .collect();
    assert_eq!(
        out,
        format!(
            "{ALL_SITES}{stops}\
             forward steps: 12\n\
             backward steps: 0\n\
             executed steps: 12\n\
             ops: alu=10 shift=1 branch=0 memory=0 swap=1 park=0 io=0 burn=0 control=0\n"
        )
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "alus; alu; ralu"], PLAIN),
        "no alu ops\n\
         stopped: THalt at pc=2 after 2 steps | machine pc=2\n\
         start reached after 2 steps at pc=0\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "c; ralu; ralu"], HORIZON),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         alu at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "alu; alu"], ZERO),
        "alu at pc=0 after 1 steps | machine pc=1\n\
         stopped: TZero at pc=1 after 0 steps | machine pc=1\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "alus; alu; alu"], UNREACHED),
        format!(
            "{DEAD_SITES}\
             alu at pc=0 after 1 steps | machine pc=1 (jump)\n\
             stopped: THalt at pc=4 after 2 steps | machine pc=4\n"
        )
    );
}

#[test]
fn cli_commands_report_alu_and_alus_errors() {
    for command in [
        "alu 1", "ralu 1", "alus 1", "alu/x", "ralu/x", "alus/x", "ALU", "RALU", "ALUS",
    ] {
        let output = emu(&["--debug", "--commands", &format!("alu; {command}")], MAIN);
        assert!(!output.status.success(), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "alu at pc=1 (first) after 2 steps | machine pc=2\n",
            "{command}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let name = command.split(' ').next().unwrap();
        let expected = format!("--commands:2: {}\n", invalid(name));
        assert!(stderr.ends_with(&expected), "{command}: {stderr}");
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
fn cli_piped_session_runs_alu_ralu_and_alus() {
    let scratch = || std::env::temp_dir().join(format!("recant-debug-v19-{}", std::process::id()));
    let dir = TempDir(scratch());
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, MAIN).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"alu\n\nalus\nalu\nralu\nALUS\nalu\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        format!(
            "alu at pc=1 (first) after 2 steps | machine pc=2\n\
             {SITES}\
             alu at pc=3 after 2 steps | machine pc=4 (mid)\n\
             alu at pc=3 after 1 steps | machine pc=3\n"
        )
    );
    assert!(stderr.ends_with(&format!(":6: {}\n", invalid("ALUS"))));
    drop(dir);
    assert!(!scratch().exists());
}
