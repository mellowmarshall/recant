#![doc = "Debugger v18 tests: the shift and rshift navigation and the shifts static SLLX, SRLX, ROTL and ROTR audit."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

const SHF: &str = "\
.reg r1, 3
        ADDI r6, 1
sl:     SLLX r2, r1, 2
        SRLX r3, r2, 1
        ADDI r6, 1
rl:     ROTL r1, 4
        ROTR r1, 1
        ADDI r6, 1
last:   HALT
";

const HORIZON: &str = "\
        ADDI r1, 1
        ROTL r1, 1
        BURN r3
        SRLX r4, r1, 1
        HALT
";

const ZERO: &str = "\
        ADDI r1, 1
        SLLX r0, r1, 1
        HALT
";

const UNREACHED: &str = "\
        ADDI r1, 1
        HALT
dead:   SLLX r2, r1, 3
        SRLX r3, r4, 1
        ROTL r5, 2
        ROTR r6, 7
";

const PLAIN: &str = "\
        ADDI r1, 1
        HALT
";

const OTHERS: &str = "\
        ADDI r1, 1
        SWAP r1, r2
        XOR r3, r2
        HALT
";

const SITES: &str = "\
pc=1 (sl) | SLLX r2, r1, 2
pc=2 | SRLX r3, r2, 1
pc=4 (rl) | ROTL r1, 4
pc=5 | ROTR r1, 1
";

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

fn shift(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Shift(pc),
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
fn run_to_shift_stops_after_each_of_the_four_shift_words_then_halts() {
    let mut s = inline(SHF, 100);
    assert_eq!(regs(&s), (3, 0, 0));
    assert_eq!(s.run_to_shift(), shift(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(regs(&s), (3, 12, 0));
    assert_eq!(s.run_to_shift(), shift(1, 2));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!(regs(&s), (3, 12, 6));
    assert_eq!(s.run_to_shift(), shift(2, 4));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(regs(&s), (48, 12, 6));
    assert_eq!(s.run_to_shift(), shift(1, 5));
    assert_eq!((s.position(), s.machine().pc), (6, 6));
    assert_eq!(regs(&s), (24, 12, 6));
    assert_eq!(s.run_to_shift(), trapped(1, 7, Trap::THalt));
    assert_eq!(s.run_to_shift(), trapped(0, 7, Trap::THalt));
    assert_eq!((s.position(), s.machine().regs[6]), (7, 3));
    let mut text = inline(SHF, 100);
    assert_eq!(
        ok(&mut text, "shift; shift; shift; shift; shift; shift"),
        "shift at pc=1 (sl) after 2 steps | machine pc=2\n\
         shift at pc=2 after 1 steps | machine pc=3\n\
         shift at pc=4 (rl) after 2 steps | machine pc=5\n\
         shift at pc=5 after 1 steps | machine pc=6\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         stopped: THalt at pc=7 (last) after 0 steps | machine pc=7 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_shift(), trapped(1, 1, Trap::THalt));
    let mut others = inline(OTHERS, 100);
    assert_eq!(others.run_to_shift(), trapped(3, 3, Trap::THalt));
}

#[test]
fn run_to_rshift_undoes_each_shift_word_back_to_the_start() {
    let mut s = inline(SHF, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(7, 7, Trap::THalt));
    assert_eq!(s.run_to_rshift(), shift(2, 5));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(regs(&s), (48, 12, 6));
    assert_eq!(s.run_to_rshift(), shift(1, 4));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(regs(&s), (3, 12, 6));
    assert_eq!(s.run_to_rshift(), shift(2, 2));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(regs(&s), (3, 12, 0));
    assert_eq!(s.run_to_rshift(), shift(1, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!(regs(&s), (3, 0, 0));
    let back = s.run_to_rshift();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_rshift(), inline(SHF, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(SHF, 100);
    assert_eq!(
        ok(&mut text, "c; rshift; rshift; rshift; rshift; rshift"),
        "stopped: THalt at pc=7 (last) after 7 steps | machine pc=7 (last)\n\
         shift at pc=5 after 2 steps | machine pc=5\n\
         shift at pc=4 (rl) after 1 steps | machine pc=4 (rl)\n\
         shift at pc=2 after 2 steps | machine pc=2\n\
         shift at pc=1 (sl) after 1 steps | machine pc=1 (sl)\n\
         start reached after 1 steps at pc=0\n"
    );
    let mut plain = inline(PLAIN, 100);
    plain.cont();
    assert_eq!(plain.run_to_rshift().stop, Stop::Start);
}

#[test]
fn each_shift_opcode_alone_is_a_shift_stop_in_both_directions() {
    for (word, reg, value) in [
        ("SLLX r2, r1, 1", 2, 12),
        ("SRLX r2, r1, 1", 2, 3),
        ("ROTL r1, 1", 1, 12),
        ("ROTR r1, 1", 1, 3),
    ] {
        let source = format!(".reg r1, 6\n        ADDI r6, 1\nop:     {word}\n        HALT\n");
        let mut s = inline(&source, 100);
        let before = s.machine().regs[reg];
        assert_eq!(s.run_to_shift(), shift(2, 1), "{word}");
        assert_eq!(s.machine().regs[reg], value, "{word}");
        assert_eq!(s.run_to_shift(), trapped(0, 2, Trap::THalt), "{word}");
        assert_eq!(s.run_to_rshift(), shift(1, 1), "{word}");
        assert_eq!((s.machine().regs[reg], s.position()), (before, 1), "{word}");
        assert_eq!(s.run_to_rshift().stop, Stop::Start, "{word}");
        let mut text = inline(&source, 100);
        assert_eq!(
            ok(&mut text, "shifts; shift; shift; rshift; rshift"),
            format!(
                "pc=1 (op) | {word}\n\
                 shift at pc=1 (op) after 2 steps | machine pc=2\n\
                 stopped: THalt at pc=2 after 0 steps | machine pc=2\n\
                 shift at pc=1 (op) after 1 steps | machine pc=1 (op)\n\
                 start reached after 1 steps at pc=0\n"
            ),
            "{word}"
        );
    }
}

#[test]
fn rshift_stops_at_the_burn_horizon() {
    let mut s = inline(HORIZON, 100);
    assert_eq!(s.run_to_shift(), shift(2, 1));
    assert_eq!(s.machine().regs[1], 2);
    assert_eq!(s.run_to_shift(), shift(2, 3));
    assert_eq!(s.machine().regs[4], 1);
    assert_eq!(s.run_to_shift(), trapped(0, 4, Trap::THalt));
    assert_eq!(s.run_to_rshift(), shift(1, 3));
    let held = snapshot(&s);
    assert_eq!(s.run_to_rshift(), trapped(0, 2, Trap::THorizon));
    assert_eq!(snapshot(&s), held);
    assert_eq!(s.position(), 3);
    let mut text = inline(HORIZON, 100);
    assert_eq!(
        ok(&mut text, "c; rshift; rshift; rshift"),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         shift at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
}

#[test]
fn a_watchpoint_or_breakpoint_wins_over_a_shift_stop() {
    let mut rot = inline(SHF, 100);
    rot.add_watch(Watch::Reg(1)).unwrap();
    assert_eq!(rot.run_to_shift(), shift(2, 1));
    assert_eq!(rot.run_to_shift(), shift(1, 2));
    let hit = rot.run_to_shift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, rot.position()), (2, 5));
    let hit = rot.run_to_shift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, rot.position()), (1, 6));
    assert_eq!(rot.run_to_shift(), trapped(1, 7, Trap::THalt));
    let hit = rot.run_to_rshift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, rot.position()), (2, 5));
    let hit = rot.run_to_rshift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, rot.position()), (1, 4));
    assert_eq!(rot.run_to_rshift(), shift(2, 2));
    let mut xor = inline(SHF, 100);
    xor.add_watch(Watch::Reg(2)).unwrap();
    let hit = xor.run_to_shift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, xor.position()), (2, 2));
    assert_eq!(xor.run_to_shift(), shift(1, 2));
    assert_eq!(xor.run_to_rshift(), shift(1, 2));
    let hit = xor.run_to_rshift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!(xor.position(), 1);
    let mut brk = inline(SHF, 100);
    brk.add_break(2).unwrap();
    brk.add_break(5).unwrap();
    let hit = brk.run_to_shift();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(2)));
    assert_eq!(brk.run_to_shift(), shift(1, 2));
    let hit = brk.run_to_shift();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(5)));
    assert_eq!(brk.run_to_shift(), shift(1, 5));
    brk.cont();
    let hit = brk.run_to_rshift();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(5)));
    assert_eq!(brk.run_to_rshift(), shift(1, 4));
    let hit = brk.run_to_rshift();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(2)));
    assert_eq!(brk.run_to_rshift(), shift(1, 1));
    let mut text = inline(SHF, 100);
    assert_eq!(
        ok(
            &mut text,
            "w r1; b 2; shift; shift; shift; shift; shift; \
             rshift; rshift; rshift; rshift; rshift"
        ),
        "watchpoint 0: r1\n\
         breakpoint at pc=2\n\
         breakpoint at pc=2 after 2 steps\n\
         shift at pc=2 after 1 steps | machine pc=3\n\
         watchpoint 0 at pc=5 after 2 steps | r1: 3 -> 48\n\
         watchpoint 0 at pc=6 after 1 steps | r1: 48 -> 24\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         watchpoint 0 at pc=5 after 2 steps | r1: 24 -> 48\n\
         watchpoint 0 at pc=4 (rl) after 1 steps | r1: 48 -> 3\n\
         breakpoint at pc=2 after 2 steps\n\
         shift at pc=1 (sl) after 1 steps | machine pc=1 (sl)\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn a_disabled_breakpoint_or_watchpoint_lets_the_shift_stop_win() {
    let mut s = inline(SHF, 100);
    assert_eq!(
        ok(&mut s, "b 2; w r2; disable b 2; disable w 0; shift; rshift"),
        "breakpoint at pc=2\n\
         watchpoint 0: r2\n\
         disabled breakpoint at pc=2\n\
         disabled watchpoint 0: r2\n\
         shift at pc=1 (sl) after 2 steps | machine pc=2\n\
         shift at pc=1 (sl) after 1 steps | machine pc=1 (sl)\n"
    );
    assert_eq!(s.run_to_shift(), shift(1, 1));
    assert_eq!(s.run_to_rshift(), shift(1, 1));
    ok(&mut s, "enable b 2");
    let hit = s.run_to_shift();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(2)));
    assert_eq!(s.run_to_rshift(), shift(1, 1));
    ok(&mut s, "enable w 0");
    let hit = s.run_to_shift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    let hit = s.run_to_rshift();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!(s.position(), 1);
}

#[test]
fn shift_stops_at_the_step_limit_and_on_a_shift_trap() {
    let mut limited = inline(SHF, 1);
    let report = limited.run_to_shift();
    assert_eq!((report.steps, report.stop), (1, Stop::Limit));
    assert_eq!(limited.position(), 1);
    assert_eq!(limited.run_to_shift(), shift(1, 1));
    let mut back = inline(SHF, 100);
    assert_eq!(
        ok(&mut back, "c; steps 1; rshift; rshift"),
        "stopped: THalt at pc=7 (last) after 7 steps | machine pc=7 (last)\n\
         step limit: 1\n\
         step limit reached after 1 steps at pc=6\n\
         shift at pc=5 after 1 steps | machine pc=5\n"
    );
    let mut s = inline(ZERO, 100);
    let start = snapshot(&s);
    assert_eq!(s.run_to_shift(), trapped(1, 1, Trap::TZero));
    assert_eq!(s.run_to_shift(), trapped(0, 1, Trap::TZero));
    assert_eq!((s.position(), s.machine().regs[1]), (1, 1));
    let report = s.run_to_rshift();
    assert_eq!((report.steps, report.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    let mut text = inline(ZERO, 100);
    assert_eq!(
        ok(&mut text, "shift; shift; steps 1; reset; shift"),
        "stopped: TZero at pc=1 after 1 steps | machine pc=1\n\
         stopped: TZero at pc=1 after 0 steps | machine pc=1\n\
         step limit: 1\n\
         reset to pc=0\n\
         step limit reached after 1 steps at pc=1\n"
    );
}

#[test]
fn shift_and_rshift_are_stops_that_set_the_previous_state_and_show_displays() {
    let mut s = inline(SHF, 100);
    assert_eq!(
        ok(&mut s, "shift; diff prev"),
        "shift at pc=1 (sl) after 2 steps | machine pc=2\n\
         pc: 0 -> 2\nr2: 0 -> 12\nr6: 0 -> 1\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 0 | pc=0\n"));
    assert_eq!(
        ok(&mut s, "shift; diff prev"),
        "shift at pc=2 after 1 steps | machine pc=3\n\
         pc: 2 -> 3\nr3: 0 -> 6\n"
    );
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2\n");
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(
        ok(&mut s, "c; rshift; diff prev"),
        "stopped: THalt at pc=7 (last) after 5 steps | machine pc=7 (last)\n\
         shift at pc=5 after 2 steps | machine pc=5\n\
         pc: 7 -> 5\nr1: 24 -> 48\nr6: 3 -> 2\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 7 | pc=7 (last)\n"));
    assert_eq!(ok(&mut s, "goto prev"), "at step 7 | pc=7 (last)\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 5 | pc=5\n");
    let mut shown = inline(SHF, 100);
    assert_eq!(
        ok(&mut shown, "display r1; display/x r2; shift; rshift"),
        "display 1: r1\n  1: r1 = 3 (0x00000003)\n\
         display 2: /x r2\n  2: r2 = 0x00000000\n\
         shift at pc=1 (sl) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 3 (0x00000003)\n  2: r2 = 0x0000000c\n\
         shift at pc=1 (sl) after 1 steps | machine pc=1 (sl)\n\
         displays:\n  1: r1 = 3 (0x00000003)\n  2: r2 = 0x00000000\n"
    );
}

#[test]
fn an_empty_terminal_line_repeats_shift_and_rshift() {
    let mut s = inline(SHF, 100);
    let text = interactive(&mut s, "shift\n\n\n\n\nrshift\n\n");
    assert_eq!(
        text,
        prompted(&[
            "shift at pc=1 (sl) after 2 steps | machine pc=2\n",
            "shift at pc=2 after 1 steps | machine pc=3\n",
            "shift at pc=4 (rl) after 2 steps | machine pc=5\n",
            "shift at pc=5 after 1 steps | machine pc=6\n",
            "stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n",
            "shift at pc=5 after 2 steps | machine pc=5\n",
            "shift at pc=4 (rl) after 1 steps | machine pc=4 (rl)\n",
            "",
        ])
    );
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    let mut scripted = inline(SHF, 100);
    let mut out = Vec::new();
    run_commands(
        &mut scripted,
        Cursor::new("shift\n\n\n"),
        &mut out,
        "script",
        false,
    )
    .unwrap();
    assert_eq!(scripted.position(), 2);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "shift at pc=1 (sl) after 2 steps | machine pc=2\n"
    );
}

#[test]
fn shifts_lists_every_shift_word_by_pc_with_its_labels() {
    let mut s = inline(SHF, 100);
    assert_eq!(ok(&mut s, "shifts"), SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "shifts"), SITES);
    let mut unreached = inline(UNREACHED, 100);
    let dead = "pc=2 (dead) | SLLX r2, r1, 3\npc=3 | SRLX r3, r4, 1\n\
                pc=4 | ROTL r5, 2\npc=5 | ROTR r6, 7\n";
    assert_eq!(ok(&mut unreached, "shifts"), dead);
    assert_eq!(unreached.run_to_shift(), trapped(1, 1, Trap::THalt));
    assert_eq!(ok(&mut unreached, "shifts"), dead);
    assert_eq!(unreached.run_to_rshift().stop, Stop::Start);
    assert_eq!(ok(&mut inline(PLAIN, 100), "shifts"), "no shifts\n");
    assert_eq!(ok(&mut inline(OTHERS, 100), "shifts"), "no shifts\n");
    assert_eq!(
        ok(&mut inline(HORIZON, 100), "shifts"),
        "pc=1 | ROTL r1, 1\npc=3 | SRLX r4, r1, 1\n"
    );
    assert_eq!(
        ok(
            &mut inline(SHF, 100),
            "find SLLX; find SRLX; find ROTL; find ROTR"
        ),
        SITES
    );
}

#[test]
fn shifts_only_inspects() {
    let mut s = inline(SHF, 100);
    ok(&mut s, "display r2; b 6; w r3; shift; shift");
    let before = observed(&mut s);
    for _ in 0..3 {
        let shown = ok(&mut s, "shifts");
        assert_eq!(shown, SITES);
        assert_eq!(observed(&mut s), before);
    }
    assert!(
        before.1.contains("previous: step 2 | pc=2\n"),
        "{}",
        before.1
    );
    assert_eq!(s.position(), 3);
    let mut alone = inline(SHF, 100);
    let text = interactive(&mut alone, "shifts\n\n\n");
    assert_eq!(text, prompted(&[SITES, "", "", ""]));
    assert_eq!(alone.position(), 0);
    let mut after = inline(SHF, 100);
    let text = interactive(&mut after, "display r2\nshift\nshifts\n\n");
    assert_eq!(after.position(), 3);
    assert_eq!(text.matches(SITES).count(), 1, "{text}");
    assert_eq!(text.matches("displays:\n").count(), 2, "{text}");
    assert_eq!(text.matches("shift at ").count(), 2, "{text}");
}

#[test]
fn bad_forms_fail_and_keep_the_session_state() {
    let mut s = inline(SHF, 100);
    ok(&mut s, "display r2; shift; shift");
    let before = observed(&mut s);
    for command in [
        "shift 1",
        "rshift 1",
        "shift sl",
        "shift/x",
        "rshift/x",
        "shifts 1",
        "shifts sl",
        "shifts/x",
        "shifts/d",
        "SHIFT",
        "RSHIFT",
        "SHIFTS",
        "Shift",
        "Shifts",
    ] {
        let name = command.split(' ').next().unwrap();
        assert_eq!(err(&mut s, command), invalid(name), "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(SHF, 100);
    let text = interactive(&mut failing, "shift\nshift 1\n\nSHIFTS\n\nshifts/x\n");
    assert_eq!(failing.position(), 5);
    for name in ["shift", "SHIFTS", "shifts/x"] {
        let line = format!("error: {}\n", invalid(name));
        assert_eq!(text.matches(&line).count(), 1, "{name}: {text}");
    }
    assert!(!text.contains("pc=1 (sl) | SLLX"), "{text}");
}

#[test]
fn help_documents_v18_commands_in_aligned_columns() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    assert_eq!(rows.len(), 65);
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for (name, text) in [
        (
            "shift",
            "continue forward until a SLLX, SRLX, ROTL or ROTR completes",
        ),
        (
            "rshift",
            "continue backward until a SLLX, SRLX, ROTL or ROTR is undone",
        ),
        (
            "shifts",
            "list every SLLX, SRLX, ROTL and ROTR in the program by PC with its labels",
        ),
        (
            "swaps",
            "list every SWAP and CSWAP in the program by PC with its labels",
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
    assert_eq!(at("shift"), at("rswap") + 1);
    assert_eq!(at("rshift"), at("shift") + 1);
    assert_eq!(names[at("rshift") + 1], "until PC|LABEL | if COND");
    assert_eq!(at("shifts"), at("swaps") + 1);
    assert_eq!(names[at("shifts") + 1], "find MNEMONIC|rN");
    for sentence in [
        "shift and rshift stop after a SLLX, SRLX, ROTL or ROTR word. Each is a stop, repeats on an empty",
        "line in a terminal and sets the state that diff prev and goto prev use. A watchpoint or breakpoint",
        "hit wins over a shift stop on the same step.",
        "shifts lists every SLLX, SRLX, ROTL and ROTR in the program by PC, reached or not, and only inspects.",
        "swaps lists every SWAP and CSWAP in the program by PC, reached or not, and only inspects.",
        "hit wins over a swap stop on the same step.",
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
fn cli_commands_run_shift_rshift_and_shifts_on_a_stdin_program() {
    let commands = "shifts; display r1; shift; diff prev; shift; shift; shift; shift; \
                    rshift; rshift; rshift; rshift; rshift; status; help";
    let out = emu_ok(&["--debug", "--commands", commands], SHF);
    let expected = format!(
        "{SITES}\
         display 1: r1\n  1: r1 = 3 (0x00000003)\n\
         shift at pc=1 (sl) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         pc: 0 -> 2\nr2: 0 -> 12\nr6: 0 -> 1\n\
         shift at pc=2 after 1 steps | machine pc=3\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         shift at pc=4 (rl) after 2 steps | machine pc=5\n\
         displays:\n  1: r1 = 48 (0x00000030)\n\
         shift at pc=5 after 1 steps | machine pc=6\n\
         displays:\n  1: r1 = 24 (0x00000018)\n\
         stopped: THalt at pc=7 (last) after 1 steps | machine pc=7 (last)\n\
         displays:\n  1: r1 = 24 (0x00000018)\n\
         shift at pc=5 after 2 steps | machine pc=5\n\
         displays:\n  1: r1 = 48 (0x00000030)\n\
         shift at pc=4 (rl) after 1 steps | machine pc=4 (rl)\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         shift at pc=2 after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         shift at pc=1 (sl) after 1 steps | machine pc=1 (sl)\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         start reached after 1 steps at pc=0\n\
         displays:\n  1: r1 = 3 (0x00000003)\n\
         position: step 0 | F pc=0 | ADDI r6, 1\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 1 | pc=1 (sl)\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 1\n\
         marks: 0\n\
         executed: 14 (7 forward, 7 backward)\n\
         {HELP}"
    );
    assert_eq!(out, expected);
    assert_eq!(
        emu_ok(&["--debug", "--commands", "shifts; shift; rshift"], PLAIN),
        "no shifts\n\
         stopped: THalt at pc=1 after 1 steps | machine pc=1\n\
         start reached after 1 steps at pc=0\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "c; rshift; rshift"], HORIZON),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         shift at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "shift"], ZERO),
        "stopped: TZero at pc=1 after 1 steps | machine pc=1\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "shifts; shift"], UNREACHED),
        "pc=2 (dead) | SLLX r2, r1, 3\npc=3 | SRLX r3, r4, 1\n\
         pc=4 | ROTL r5, 2\npc=5 | ROTR r6, 7\n\
         stopped: THalt at pc=1 after 1 steps | machine pc=1\n"
    );
}

#[test]
fn cli_commands_report_shift_and_shifts_errors() {
    for command in [
        "shift 1", "rshift 1", "shift/x", "rshift/x", "shifts 1", "shifts/x", "SHIFT", "RSHIFT",
        "SHIFTS",
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("shift; {command}")],
            SHF,
        );
        assert!(!output.status.success(), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "shift at pc=1 (sl) after 2 steps | machine pc=2\n",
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
fn cli_piped_session_runs_shift_rshift_and_shifts() {
    let scratch = || std::env::temp_dir().join(format!("recant-debug-v18-{}", std::process::id()));
    let dir = TempDir(scratch());
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, SHF).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"shift\n\nshifts\nshift\nrshift\nSHIFTS\nshift\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        format!(
            "shift at pc=1 (sl) after 2 steps | machine pc=2\n\
             {SITES}\
             shift at pc=2 after 1 steps | machine pc=3\n\
             shift at pc=2 after 1 steps | machine pc=2\n"
        )
    );
    assert!(stderr.ends_with(&format!(":6: {}\n", invalid("SHIFTS"))));
    drop(dir);
    assert!(!scratch().exists());
}
