#![doc = "Debugger v17 tests: the swap and rswap navigation and the swaps static SWAP and CSWAP audit."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

const SWP: &str = "\
.reg r1, 5
.reg r2, 7
        ADDI r6, 1
sw:     SWAP r1, r2
        ADDI r3, 1
        CSWAP r3, r1, r2
cs:     CSWAP r4, r1, r2
        ADDI r6, 1
last:   HALT
";

const HORIZON: &str = "\
        ADDI r1, 1
        SWAP r1, r2
        BURN r3
        CSWAP r1, r4, r5
        HALT
";

const ZERO: &str = "\
        ADDI r1, 1
        SWAP r1, r0
        HALT
";

const UNREACHED: &str = "\
        ADDI r1, 1
        HALT
dead:   SWAP r2, r1
        CSWAP r3, r4, r5
";

const PLAIN: &str = "\
        ADDI r1, 1
        HALT
";

const JUMP: &str = "\
        SWAPBR r1
        HALT
";

const SITES: &str = "\
pc=1 (sw) | SWAP r1, r2
pc=3 | CSWAP r3, r1, r2
pc=4 (cs) | CSWAP r4, r1, r2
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

fn swap(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Swap(pc),
    }
}

fn trapped(steps: u64, pc: u32, trap: Trap) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Trap { pc, trap },
    }
}

fn pair(session: &Session) -> (u32, u32) {
    (session.machine().regs[1], session.machine().regs[2])
}

#[test]
fn run_to_swap_stops_after_a_swap_and_each_cswap_taken_or_not_then_halts() {
    let mut s = inline(SWP, 100);
    assert_eq!(pair(&s), (5, 7));
    assert_eq!(s.run_to_swap(), swap(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(pair(&s), (7, 5));
    assert_eq!(s.run_to_swap(), swap(2, 3));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!((s.machine().regs[3], pair(&s)), (1, (5, 7)));
    assert_eq!(s.run_to_swap(), swap(1, 4));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!((s.machine().regs[4], pair(&s)), (0, (5, 7)));
    assert_eq!(s.run_to_swap(), trapped(1, 6, Trap::THalt));
    assert_eq!(s.run_to_swap(), trapped(0, 6, Trap::THalt));
    assert_eq!((s.position(), s.machine().regs[6]), (6, 2));
    let mut text = inline(SWP, 100);
    assert_eq!(
        ok(&mut text, "swap; swap; swap; swap; swap"),
        "swap at pc=1 (sw) after 2 steps | machine pc=2\n\
         swap at pc=3 after 2 steps | machine pc=4 (cs)\n\
         swap at pc=4 (cs) after 1 steps | machine pc=5\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         stopped: THalt at pc=6 (last) after 0 steps | machine pc=6 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_swap(), trapped(1, 1, Trap::THalt));
    let mut jump = inline(JUMP, 100);
    assert_eq!(jump.run_to_swap(), trapped(1, 1, Trap::THalt));
}

#[test]
fn run_to_rswap_undoes_each_cswap_and_the_swap_back_to_the_start() {
    let mut s = inline(SWP, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(6, 6, Trap::THalt));
    assert_eq!(s.run_to_rswap(), swap(2, 4));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(pair(&s), (5, 7));
    assert_eq!(s.run_to_rswap(), swap(1, 3));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!((s.machine().regs[3], pair(&s)), (1, (7, 5)));
    assert_eq!(s.run_to_rswap(), swap(2, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!((s.machine().regs[3], pair(&s)), (0, (5, 7)));
    let back = s.run_to_rswap();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_rswap(), inline(SWP, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(SWP, 100);
    assert_eq!(
        ok(&mut text, "c; rswap; rswap; rswap; rswap"),
        "stopped: THalt at pc=6 (last) after 6 steps | machine pc=6 (last)\n\
         swap at pc=4 (cs) after 2 steps | machine pc=4 (cs)\n\
         swap at pc=3 after 1 steps | machine pc=3\n\
         swap at pc=1 (sw) after 2 steps | machine pc=1 (sw)\n\
         start reached after 1 steps at pc=0\n"
    );
    let mut plain = inline(PLAIN, 100);
    plain.cont();
    assert_eq!(plain.run_to_rswap().stop, Stop::Start);
}

#[test]
fn rswap_stops_at_the_burn_horizon() {
    let mut s = inline(HORIZON, 100);
    assert_eq!(s.run_to_swap(), swap(2, 1));
    assert_eq!(pair(&s), (0, 1));
    assert_eq!(s.run_to_swap(), swap(2, 3));
    assert_eq!(s.run_to_swap(), trapped(0, 4, Trap::THalt));
    assert_eq!(s.run_to_rswap(), swap(1, 3));
    let held = snapshot(&s);
    assert_eq!(s.run_to_rswap(), trapped(0, 2, Trap::THorizon));
    assert_eq!(snapshot(&s), held);
    assert_eq!(s.position(), 3);
    let mut text = inline(HORIZON, 100);
    assert_eq!(
        ok(&mut text, "c; rswap; rswap; rswap"),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         swap at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
}

#[test]
fn a_watchpoint_or_breakpoint_wins_over_a_swap_stop() {
    let mut pairs = inline(SWP, 100);
    pairs.add_watch(Watch::Reg(1)).unwrap();
    let hit = pairs.run_to_swap();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, pairs.position()), (2, 2));
    let hit = pairs.run_to_swap();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, pairs.position()), (2, 4));
    assert_eq!(pairs.run_to_swap(), swap(1, 4));
    pairs.cont();
    assert_eq!(pairs.run_to_rswap(), swap(2, 4));
    let hit = pairs.run_to_rswap();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, pairs.position()), (1, 3));
    let hit = pairs.run_to_rswap();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, pairs.position()), (2, 1));
    let mut reg = inline(SWP, 100);
    reg.add_watch(Watch::Reg(3)).unwrap();
    assert_eq!(reg.run_to_swap(), swap(2, 1));
    let hit = reg.run_to_swap();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, reg.position()), (1, 3));
    assert_eq!(reg.run_to_swap(), swap(1, 3));
    assert_eq!(reg.run_to_rswap(), swap(1, 3));
    let hit = reg.run_to_rswap();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!(reg.position(), 2);
    let mut brk = inline(SWP, 100);
    brk.add_break(2).unwrap();
    brk.add_break(4).unwrap();
    let hit = brk.run_to_swap();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(2)));
    let hit = brk.run_to_swap();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(4)));
    assert_eq!(brk.run_to_swap(), swap(1, 4));
    brk.cont();
    let hit = brk.run_to_rswap();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(4)));
    assert_eq!(brk.run_to_rswap(), swap(1, 3));
    let hit = brk.run_to_rswap();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(2)));
    assert_eq!(brk.run_to_rswap(), swap(1, 1));
    let mut untaken = inline(SWP, 100);
    untaken.add_break(5).unwrap();
    assert_eq!(untaken.run_to_swap(), swap(2, 1));
    assert_eq!(untaken.run_to_swap(), swap(2, 3));
    let hit = untaken.run_to_swap();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(5)));
    assert_eq!(untaken.position(), 5);
    let mut text = inline(SWP, 100);
    assert_eq!(
        ok(
            &mut text,
            "w r1; w r3; b 5; swap; swap; swap; swap; swap; \
             rswap; rswap; rswap; rswap; rswap; rswap"
        ),
        "watchpoint 0: r1\n\
         watchpoint 1: r3\n\
         breakpoint at pc=5\n\
         watchpoint 0 at pc=2 after 2 steps | r1: 5 -> 7\n\
         watchpoint 1 at pc=3 after 1 steps | r3: 0 -> 1\n\
         watchpoint 0 at pc=4 (cs) after 1 steps | r1: 7 -> 5\n\
         breakpoint at pc=5 after 1 steps\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         breakpoint at pc=5 after 1 steps\n\
         swap at pc=4 (cs) after 1 steps | machine pc=4 (cs)\n\
         watchpoint 0 at pc=3 after 1 steps | r1: 5 -> 7\n\
         watchpoint 1 at pc=2 after 1 steps | r3: 1 -> 0\n\
         watchpoint 0 at pc=1 (sw) after 1 steps | r1: 7 -> 5\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn swap_stops_at_the_step_limit_and_on_a_swap_trap() {
    let mut limited = inline(SWP, 1);
    let report = limited.run_to_swap();
    assert_eq!((report.steps, report.stop), (1, Stop::Limit));
    assert_eq!(limited.position(), 1);
    assert_eq!(limited.run_to_swap(), swap(1, 1));
    let mut back = inline(SWP, 100);
    assert_eq!(
        ok(&mut back, "c; steps 1; rswap; rswap"),
        "stopped: THalt at pc=6 (last) after 6 steps | machine pc=6 (last)\n\
         step limit: 1\n\
         step limit reached after 1 steps at pc=5\n\
         swap at pc=4 (cs) after 1 steps | machine pc=4 (cs)\n"
    );
    let mut s = inline(ZERO, 100);
    let start = snapshot(&s);
    assert_eq!(s.run_to_swap(), trapped(1, 1, Trap::TZero));
    assert_eq!(s.run_to_swap(), trapped(0, 1, Trap::TZero));
    assert_eq!((s.position(), s.machine().regs[1]), (1, 1));
    let report = s.run_to_rswap();
    assert_eq!((report.steps, report.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    let mut text = inline(ZERO, 100);
    assert_eq!(
        ok(&mut text, "swap; swap; steps 1; reset; swap"),
        "stopped: TZero at pc=1 after 1 steps | machine pc=1\n\
         stopped: TZero at pc=1 after 0 steps | machine pc=1\n\
         step limit: 1\n\
         reset to pc=0\n\
         step limit reached after 1 steps at pc=1\n"
    );
}

#[test]
fn swap_and_rswap_are_stops_that_set_the_previous_state_and_show_displays() {
    let mut s = inline(SWP, 100);
    assert_eq!(
        ok(&mut s, "swap; diff prev"),
        "swap at pc=1 (sw) after 2 steps | machine pc=2\n\
         pc: 0 -> 2\nr1: 5 -> 7\nr2: 7 -> 5\nr6: 0 -> 1\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 0 | pc=0\n"));
    assert_eq!(
        ok(&mut s, "swap; diff prev"),
        "swap at pc=3 after 2 steps | machine pc=4 (cs)\n\
         pc: 2 -> 4\nr1: 7 -> 5\nr2: 5 -> 7\nr3: 0 -> 1\n"
    );
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2\n");
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(
        ok(&mut s, "c; rswap; diff prev"),
        "stopped: THalt at pc=6 (last) after 4 steps | machine pc=6 (last)\n\
         swap at pc=4 (cs) after 2 steps | machine pc=4 (cs)\n\
         pc: 6 -> 4\nr6: 2 -> 1\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 6 | pc=6 (last)\n"));
    assert_eq!(ok(&mut s, "goto prev"), "at step 6 | pc=6 (last)\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 4 | pc=4 (cs)\n");
    let mut shown = inline(SWP, 100);
    assert_eq!(
        ok(&mut shown, "display r1; display/x r2; swap; rswap"),
        "display 1: r1\n  1: r1 = 5 (0x00000005)\n\
         display 2: /x r2\n  2: r2 = 0x00000007\n\
         swap at pc=1 (sw) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 7 (0x00000007)\n  2: r2 = 0x00000005\n\
         swap at pc=1 (sw) after 1 steps | machine pc=1 (sw)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n  2: r2 = 0x00000007\n"
    );
}

#[test]
fn an_empty_terminal_line_repeats_swap_and_rswap() {
    let mut s = inline(SWP, 100);
    let text = interactive(&mut s, "swap\n\n\n\nrswap\n\n");
    assert_eq!(
        text,
        prompted(&[
            "swap at pc=1 (sw) after 2 steps | machine pc=2\n",
            "swap at pc=3 after 2 steps | machine pc=4 (cs)\n",
            "swap at pc=4 (cs) after 1 steps | machine pc=5\n",
            "stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n",
            "swap at pc=4 (cs) after 2 steps | machine pc=4 (cs)\n",
            "swap at pc=3 after 1 steps | machine pc=3\n",
            "",
        ])
    );
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    let mut scripted = inline(SWP, 100);
    let mut out = Vec::new();
    run_commands(
        &mut scripted,
        Cursor::new("swap\n\n\n"),
        &mut out,
        "script",
        false,
    )
    .unwrap();
    assert_eq!(scripted.position(), 2);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "swap at pc=1 (sw) after 2 steps | machine pc=2\n"
    );
}

#[test]
fn swaps_lists_every_swap_and_cswap_by_pc_with_its_labels() {
    let mut s = inline(SWP, 100);
    assert_eq!(ok(&mut s, "swaps"), SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "swaps"), SITES);
    let mut unreached = inline(UNREACHED, 100);
    let dead = "pc=2 (dead) | SWAP r2, r1\npc=3 | CSWAP r3, r4, r5\n";
    assert_eq!(ok(&mut unreached, "swaps"), dead);
    assert_eq!(unreached.run_to_swap(), trapped(1, 1, Trap::THalt));
    assert_eq!(ok(&mut unreached, "swaps"), dead);
    assert_eq!(ok(&mut inline(PLAIN, 100), "swaps"), "no swaps\n");
    assert_eq!(ok(&mut inline(JUMP, 100), "swaps"), "no swaps\n");
    assert_eq!(
        ok(&mut inline(HORIZON, 100), "swaps"),
        "pc=1 | SWAP r1, r2\npc=3 | CSWAP r1, r4, r5\n"
    );
    assert_eq!(ok(&mut inline(SWP, 100), "find SWAP; find CSWAP"), SITES);
}

#[test]
fn swaps_only_inspects() {
    let mut s = inline(SWP, 100);
    ok(&mut s, "display r2; b 5; w r3; swap; swap");
    let before = observed(&mut s);
    for _ in 0..3 {
        let shown = ok(&mut s, "swaps");
        assert_eq!(shown, SITES);
        assert_eq!(observed(&mut s), before);
    }
    assert!(
        before.1.contains("previous: step 2 | pc=2\n"),
        "{}",
        before.1
    );
    assert_eq!(s.position(), 3);
    let mut alone = inline(SWP, 100);
    let text = interactive(&mut alone, "swaps\n\n\n");
    assert_eq!(text, prompted(&[SITES, "", "", ""]));
    assert_eq!(alone.position(), 0);
    let mut after = inline(SWP, 100);
    let text = interactive(&mut after, "display r2\nswap\nswaps\n\n");
    assert_eq!(after.position(), 4);
    assert_eq!(text.matches(SITES).count(), 1, "{text}");
    assert_eq!(text.matches("displays:\n").count(), 2, "{text}");
    assert_eq!(text.matches("swap at ").count(), 2, "{text}");
}

#[test]
fn bad_forms_fail_and_keep_the_session_state() {
    let mut s = inline(SWP, 100);
    ok(&mut s, "display r2; swap; swap");
    let before = observed(&mut s);
    for command in [
        "swap 1", "rswap 1", "swap sw", "swap/x", "rswap/x", "swaps 1", "swaps sw", "swaps/x",
        "swaps/d", "SWAP", "RSWAP", "SWAPS", "Swap", "Swaps",
    ] {
        let name = command.split(' ').next().unwrap();
        assert_eq!(err(&mut s, command), invalid(name), "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(SWP, 100);
    let text = interactive(&mut failing, "swap\nswap 1\n\nSWAPS\n\nswaps/x\n");
    assert_eq!(failing.position(), 5);
    for name in ["swap", "SWAPS", "swaps/x"] {
        let line = format!("error: {}\n", invalid(name));
        assert_eq!(text.matches(&line).count(), 1, "{name}: {text}");
    }
    assert!(!text.contains("pc=1 (sw) | SWAP"), "{text}");
}

#[test]
fn help_documents_v17_commands_in_aligned_columns() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    let column = rows[0].find("step forward").unwrap();
    for (name, text) in [
        ("swap", "continue forward until a SWAP or CSWAP completes"),
        ("rswap", "continue backward until a SWAP or CSWAP is undone"),
        (
            "swaps",
            "list every SWAP and CSWAP in the program by PC with its labels",
        ),
        (
            "mems",
            "list every EXCH and MXOR in the program by PC with its labels",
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
    assert_eq!(at("swap"), at("rmemory") + 1);
    assert_eq!(at("rswap"), at("swap") + 1);
    assert_eq!(names[at("rswap") + 1], "until PC|LABEL | if COND");
    assert_eq!(at("swaps"), at("mems") + 1);
    assert_eq!(names[at("swaps") + 1], "find MNEMONIC|rN");
    assert!(rows.len() >= 62);
    for sentence in [
        "swap and rswap stop after a SWAP or CSWAP word, taken or not. Each is a stop, repeats on an empty",
        "line in a terminal and sets the state that diff prev and goto prev use. A watchpoint or breakpoint",
        "hit wins over a swap stop on the same step.",
        "swaps lists every SWAP and CSWAP in the program by PC, reached or not, and only inspects.",
        "mems lists every EXCH and MXOR in the program by PC, reached or not, and only inspects.",
        "over a memory stop on the same step.",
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
fn cli_commands_run_swap_rswap_and_swaps_on_a_stdin_program() {
    let commands = "swaps; display r1; swap; diff prev; swap; swap; swap; \
                    rswap; rswap; rswap; rswap; status; help";
    let out = emu_ok(&["--debug", "--commands", commands], SWP);
    let expected = format!(
        "{SITES}\
         display 1: r1\n  1: r1 = 5 (0x00000005)\n\
         swap at pc=1 (sw) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 7 (0x00000007)\n\
         pc: 0 -> 2\nr1: 5 -> 7\nr2: 7 -> 5\nr6: 0 -> 1\n\
         swap at pc=3 after 2 steps | machine pc=4 (cs)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n\
         swap at pc=4 (cs) after 1 steps | machine pc=5\n\
         displays:\n  1: r1 = 5 (0x00000005)\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n\
         swap at pc=4 (cs) after 2 steps | machine pc=4 (cs)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n\
         swap at pc=3 after 1 steps | machine pc=3\n\
         displays:\n  1: r1 = 7 (0x00000007)\n\
         swap at pc=1 (sw) after 2 steps | machine pc=1 (sw)\n\
         displays:\n  1: r1 = 5 (0x00000005)\n\
         start reached after 1 steps at pc=0\n\
         displays:\n  1: r1 = 5 (0x00000005)\n\
         position: step 0 | F pc=0 | ADDI r6, 1\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 1 | pc=1 (sw)\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 1\n\
         marks: 0\n\
         executed: 12 (6 forward, 6 backward)\n\
         {HELP}"
    );
    assert_eq!(out, expected);
    assert_eq!(
        emu_ok(&["--debug", "--commands", "swaps; swap; rswap"], PLAIN),
        "no swaps\n\
         stopped: THalt at pc=1 after 1 steps | machine pc=1\n\
         start reached after 1 steps at pc=0\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "c; rswap; rswap"], HORIZON),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         swap at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "swap"], ZERO),
        "stopped: TZero at pc=1 after 1 steps | machine pc=1\n"
    );
}

#[test]
fn cli_commands_report_swap_and_swaps_errors() {
    for command in [
        "swap 1", "rswap 1", "swap/x", "rswap/x", "swaps 1", "swaps/x", "SWAP", "RSWAP", "SWAPS",
    ] {
        let output = emu(&["--debug", "--commands", &format!("swap; {command}")], SWP);
        assert!(!output.status.success(), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "swap at pc=1 (sw) after 2 steps | machine pc=2\n",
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
fn cli_piped_session_runs_swap_rswap_and_swaps() {
    let scratch = || std::env::temp_dir().join(format!("recant-debug-v17-{}", std::process::id()));
    let dir = TempDir(scratch());
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, SWP).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"swap\n\nswaps\nswap\nrswap\nSWAPS\nswap\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        format!(
            "swap at pc=1 (sw) after 2 steps | machine pc=2\n\
             {SITES}\
             swap at pc=3 after 2 steps | machine pc=4 (cs)\n\
             swap at pc=3 after 1 steps | machine pc=3\n"
        )
    );
    assert!(stderr.ends_with(&format!(":6: {}\n", invalid("SWAPS"))));
    drop(dir);
    assert!(!scratch().exists());
}
