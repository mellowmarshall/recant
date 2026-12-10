#![doc = "Debugger v16 tests: the memory and rmemory navigation and the mems static data-memory audit."]

use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::{Machine, Trap};

const MEM: &str = "\
.mem 4
.data 0, 7, 9
        ADDI r1, 1
ex:     EXCH r2, [r1]
        ADDI r3, 1
        MXOR r4, [r0]
mx:     MXOR r5, [r1]
        ADDI r3, 1
last:   HALT
";

const HORIZON: &str = "\
        ADDI r1, 1
        EXCH r2, [r0]
        BURN r3
        MXOR r4, [r0]
        HALT
";

const OUTSIDE: &str = "\
.mem 4
        ADDI r1, 99
        EXCH r2, [r1]
        HALT
";

const UNREACHED: &str = "\
        ADDI r1, 1
        HALT
dead:   EXCH r2, [r1]
        MXOR r3, [r0]
";

const PLAIN: &str = "\
        ADDI r1, 1
        HALT
";

const SITES: &str = "\
pc=1 (ex) | EXCH r2, [r1]
pc=3 | MXOR r4, [r0]
pc=4 (mx) | MXOR r5, [r1]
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

fn memory(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Memory(pc),
    }
}

fn trapped(steps: u64, pc: u32, trap: Trap) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Trap { pc, trap },
    }
}

#[test]
fn run_to_memory_stops_after_each_exch_and_mxor_then_halts() {
    let mut s = inline(MEM, 100);
    assert_eq!(s.machine().mem[..2], [7, 9]);
    assert_eq!(s.run_to_memory(), memory(2, 1));
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!((s.machine().regs[2], s.machine().mem[1]), (9, 0));
    assert_eq!(s.run_to_memory(), memory(2, 3));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!((s.machine().regs[3], s.machine().regs[4]), (1, 7));
    assert_eq!(s.run_to_memory(), memory(1, 4));
    assert_eq!((s.position(), s.machine().pc), (5, 5));
    assert_eq!(s.machine().regs[5], 0);
    assert_eq!(s.run_to_memory(), trapped(1, 6, Trap::THalt));
    assert_eq!(s.run_to_memory(), trapped(0, 6, Trap::THalt));
    assert_eq!((s.position(), s.machine().regs[3]), (6, 2));
    let mut text = inline(MEM, 100);
    assert_eq!(
        ok(&mut text, "memory; memory; memory; memory; memory"),
        "memory at pc=1 (ex) after 2 steps | machine pc=2\n\
         memory at pc=3 after 2 steps | machine pc=4 (mx)\n\
         memory at pc=4 (mx) after 1 steps | machine pc=5\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         stopped: THalt at pc=6 (last) after 0 steps | machine pc=6 (last)\n"
    );
    assert_eq!(snapshot(&text), snapshot(&s));
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_memory(), trapped(1, 1, Trap::THalt));
}

#[test]
fn run_to_rmemory_undoes_each_mxor_and_exch_back_to_the_start() {
    let mut s = inline(MEM, 100);
    let start = snapshot(&s);
    assert_eq!(s.cont(), trapped(6, 6, Trap::THalt));
    assert_eq!(s.run_to_rmemory(), memory(2, 4));
    assert_eq!((s.position(), s.machine().pc), (4, 4));
    assert_eq!(s.run_to_rmemory(), memory(1, 3));
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    assert_eq!((s.machine().regs[4], s.machine().regs[2]), (0, 9));
    assert_eq!(s.run_to_rmemory(), memory(2, 1));
    assert_eq!((s.position(), s.machine().pc), (1, 1));
    assert_eq!((s.machine().regs[2], s.machine().mem[1]), (0, 9));
    let back = s.run_to_rmemory();
    assert_eq!((back.steps, back.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    assert_eq!(s.run_to_rmemory(), inline(MEM, 100).rcont());
    assert_eq!(snapshot(&s), start);
    let mut text = inline(MEM, 100);
    assert_eq!(
        ok(&mut text, "c; rmemory; rmemory; rmemory; rmemory"),
        "stopped: THalt at pc=6 (last) after 6 steps | machine pc=6 (last)\n\
         memory at pc=4 (mx) after 2 steps | machine pc=4 (mx)\n\
         memory at pc=3 after 1 steps | machine pc=3\n\
         memory at pc=1 (ex) after 2 steps | machine pc=1 (ex)\n\
         start reached after 1 steps at pc=0\n"
    );
    let mut plain = inline(PLAIN, 100);
    plain.cont();
    assert_eq!(plain.run_to_rmemory().stop, Stop::Start);
}

#[test]
fn rmemory_stops_at_the_burn_horizon() {
    let mut s = inline(HORIZON, 100);
    assert_eq!(s.run_to_memory(), memory(2, 1));
    assert_eq!(s.run_to_memory(), memory(2, 3));
    assert_eq!(s.run_to_memory(), trapped(0, 4, Trap::THalt));
    assert_eq!(s.run_to_rmemory(), memory(1, 3));
    let held = snapshot(&s);
    assert_eq!(s.run_to_rmemory(), trapped(0, 2, Trap::THorizon));
    assert_eq!(snapshot(&s), held);
    assert_eq!(s.position(), 3);
    let mut text = inline(HORIZON, 100);
    assert_eq!(
        ok(&mut text, "c; rmemory; rmemory; rmemory"),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         memory at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
}

#[test]
fn a_watchpoint_or_breakpoint_wins_over_a_memory_stop() {
    let mut mem = inline(MEM, 100);
    mem.add_watch(Watch::Mem(1)).unwrap();
    let hit = mem.run_to_memory();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, mem.position()), (2, 2));
    assert_eq!(mem.run_to_memory(), memory(2, 3));
    mem.cont();
    assert_eq!(mem.run_to_rmemory(), memory(2, 4));
    assert_eq!(mem.run_to_rmemory(), memory(1, 3));
    let hit = mem.run_to_rmemory();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!((hit.steps, mem.position()), (2, 1));
    let mut reg = inline(MEM, 100);
    reg.add_watch(Watch::Reg(4)).unwrap();
    assert_eq!(reg.run_to_memory(), memory(2, 1));
    let hit = reg.run_to_memory();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!(reg.run_to_memory(), memory(1, 4));
    let hit = reg.run_to_rmemory();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Memory(4)));
    let hit = reg.run_to_rmemory();
    assert!(matches!(hit.stop, Stop::Watchpoint(_)), "{hit:?}");
    assert_eq!(reg.position(), 3);
    let mut brk = inline(MEM, 100);
    brk.add_break(2).unwrap();
    brk.add_break(4).unwrap();
    let hit = brk.run_to_memory();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(2)));
    let hit = brk.run_to_memory();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(4)));
    assert_eq!(brk.run_to_memory(), memory(1, 4));
    brk.cont();
    let hit = brk.run_to_rmemory();
    assert_eq!((hit.steps, hit.stop), (2, Stop::Breakpoint(4)));
    assert_eq!(brk.run_to_rmemory(), memory(1, 3));
    let hit = brk.run_to_rmemory();
    assert_eq!((hit.steps, hit.stop), (1, Stop::Breakpoint(2)));
    assert_eq!(brk.run_to_rmemory(), memory(1, 1));
    let mut text = inline(MEM, 100);
    assert_eq!(
        ok(
            &mut text,
            "w mem[1]; w r4; b mx; memory; memory; memory; memory; \
             rmemory; rmemory; rmemory; rmemory"
        ),
        "watchpoint 0: mem[1]\n\
         watchpoint 1: r4\n\
         breakpoint at pc=4 (mx)\n\
         watchpoint 0 at pc=2 after 2 steps | mem[1]: 9 -> 0\n\
         watchpoint 1 at pc=4 (mx) after 2 steps | r4: 0 -> 7\n\
         memory at pc=4 (mx) after 1 steps | machine pc=5\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         breakpoint at pc=4 (mx) after 2 steps\n\
         watchpoint 1 at pc=3 after 1 steps | r4: 7 -> 0\n\
         watchpoint 0 at pc=1 (ex) after 2 steps | mem[1]: 0 -> 9\n\
         start reached after 1 steps at pc=0\n"
    );
}

#[test]
fn memory_stops_at_the_step_limit_and_on_a_memory_trap() {
    let mut limited = inline(MEM, 1);
    let report = limited.run_to_memory();
    assert_eq!((report.steps, report.stop), (1, Stop::Limit));
    assert_eq!(limited.position(), 1);
    assert_eq!(limited.run_to_memory(), memory(1, 1));
    let mut back = inline(MEM, 100);
    assert_eq!(
        ok(&mut back, "c; steps 1; rmemory; rmemory"),
        "stopped: THalt at pc=6 (last) after 6 steps | machine pc=6 (last)\n\
         step limit: 1\n\
         step limit reached after 1 steps at pc=5\n\
         memory at pc=4 (mx) after 1 steps | machine pc=4 (mx)\n"
    );
    let mut s = inline(OUTSIDE, 100);
    let start = snapshot(&s);
    assert_eq!(s.run_to_memory(), trapped(1, 1, Trap::TMem));
    assert_eq!(s.run_to_memory(), trapped(0, 1, Trap::TMem));
    assert_eq!((s.position(), s.machine().regs[1]), (1, 99));
    let report = s.run_to_rmemory();
    assert_eq!((report.steps, report.stop), (1, Stop::Start));
    assert_eq!(snapshot(&s), start);
    let mut text = inline(OUTSIDE, 100);
    assert_eq!(
        ok(&mut text, "memory; memory; steps 1; reset; memory"),
        "stopped: TMem at pc=1 after 1 steps | machine pc=1\n\
         stopped: TMem at pc=1 after 0 steps | machine pc=1\n\
         step limit: 1\n\
         reset to pc=0\n\
         step limit reached after 1 steps at pc=1\n"
    );
}

#[test]
fn memory_and_rmemory_are_stops_that_set_the_previous_state_and_show_displays() {
    let mut s = inline(MEM, 100);
    assert_eq!(
        ok(&mut s, "memory; diff prev"),
        "memory at pc=1 (ex) after 2 steps | machine pc=2\n\
         pc: 0 -> 2\nr1: 0 -> 1\nr2: 0 -> 9\nmem[1]: 9 -> 0\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 0 | pc=0\n"));
    assert_eq!(
        ok(&mut s, "memory; diff prev"),
        "memory at pc=3 after 2 steps | machine pc=4 (mx)\n\
         pc: 2 -> 4\nr3: 0 -> 1\nr4: 0 -> 7\n"
    );
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2\n");
    assert_eq!((s.position(), s.machine().pc), (2, 2));
    assert_eq!(
        ok(&mut s, "c; rmemory; diff prev"),
        "stopped: THalt at pc=6 (last) after 4 steps | machine pc=6 (last)\n\
         memory at pc=4 (mx) after 2 steps | machine pc=4 (mx)\n\
         pc: 6 -> 4\nr3: 2 -> 1\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 6 | pc=6 (last)\n"));
    assert_eq!(ok(&mut s, "goto prev"), "at step 6 | pc=6 (last)\n");
    assert_eq!(ok(&mut s, "goto prev"), "at step 4 | pc=4 (mx)\n");
    let mut shown = inline(MEM, 100);
    assert_eq!(
        ok(&mut shown, "display r2; display/x mem[1]; memory; rmemory"),
        "display 1: r2\n  1: r2 = 0 (0x00000000)\n\
         display 2: /x mem[1]\n  2: mem[1] = 0x00000009\n\
         memory at pc=1 (ex) after 2 steps | machine pc=2\n\
         displays:\n  1: r2 = 9 (0x00000009)\n  2: mem[1] = 0x00000000\n\
         memory at pc=1 (ex) after 1 steps | machine pc=1 (ex)\n\
         displays:\n  1: r2 = 0 (0x00000000)\n  2: mem[1] = 0x00000009\n"
    );
}

#[test]
fn an_empty_terminal_line_repeats_memory_and_rmemory() {
    let mut s = inline(MEM, 100);
    let text = interactive(&mut s, "memory\n\n\n\nrmemory\n\n");
    assert_eq!(
        text,
        prompted(&[
            "memory at pc=1 (ex) after 2 steps | machine pc=2\n",
            "memory at pc=3 after 2 steps | machine pc=4 (mx)\n",
            "memory at pc=4 (mx) after 1 steps | machine pc=5\n",
            "stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n",
            "memory at pc=4 (mx) after 2 steps | machine pc=4 (mx)\n",
            "memory at pc=3 after 1 steps | machine pc=3\n",
            "",
        ])
    );
    assert_eq!((s.position(), s.machine().pc), (3, 3));
    let mut scripted = inline(MEM, 100);
    let mut out = Vec::new();
    run_commands(
        &mut scripted,
        Cursor::new("memory\n\n\n"),
        &mut out,
        "script",
        false,
    )
    .unwrap();
    assert_eq!(scripted.position(), 2);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "memory at pc=1 (ex) after 2 steps | machine pc=2\n"
    );
}

#[test]
fn mems_lists_every_exch_and_mxor_by_pc_with_its_labels() {
    let mut s = inline(MEM, 100);
    assert_eq!(ok(&mut s, "mems"), SITES);
    ok(&mut s, "c");
    assert_eq!(ok(&mut s, "mems"), SITES);
    let mut unreached = inline(UNREACHED, 100);
    let dead = "pc=2 (dead) | EXCH r2, [r1]\npc=3 | MXOR r3, [r0]\n";
    assert_eq!(ok(&mut unreached, "mems"), dead);
    assert_eq!(unreached.run_to_memory(), trapped(1, 1, Trap::THalt));
    assert_eq!(ok(&mut unreached, "mems"), dead);
    assert_eq!(ok(&mut inline(PLAIN, 100), "mems"), "no memory ops\n");
    assert_eq!(
        ok(&mut inline(HORIZON, 100), "mems"),
        "pc=1 | EXCH r2, [r0]\npc=3 | MXOR r4, [r0]\n"
    );
    assert_eq!(
        ok(&mut inline(MEM, 100), "find EXCH; find MXOR"),
        "pc=1 (ex) | EXCH r2, [r1]\npc=3 | MXOR r4, [r0]\npc=4 (mx) | MXOR r5, [r1]\n"
    );
}

#[test]
fn mems_only_inspects() {
    let mut s = inline(MEM, 100);
    ok(&mut s, "display r2; b mx; w r4; memory; memory");
    let before = observed(&mut s);
    for _ in 0..3 {
        let shown = ok(&mut s, "mems");
        assert_eq!(shown, SITES);
        assert_eq!(observed(&mut s), before);
    }
    assert!(
        before.1.contains("previous: step 2 | pc=2\n"),
        "{}",
        before.1
    );
    assert_eq!(s.position(), 4);
    let mut alone = inline(MEM, 100);
    let text = interactive(&mut alone, "mems\n\n\n");
    assert_eq!(text, prompted(&[SITES, "", "", ""]));
    assert_eq!(alone.position(), 0);
    let mut after = inline(MEM, 100);
    let text = interactive(&mut after, "display r2\nmemory\nmems\n\n");
    assert_eq!(after.position(), 4);
    assert_eq!(text.matches(SITES).count(), 1, "{text}");
    assert_eq!(text.matches("displays:\n").count(), 2, "{text}");
    assert_eq!(text.matches("memory at ").count(), 2, "{text}");
}

#[test]
fn bad_forms_fail_and_keep_the_session_state() {
    let mut s = inline(MEM, 100);
    ok(&mut s, "display r2; memory; memory");
    let before = observed(&mut s);
    for command in [
        "memory 1",
        "rmemory 1",
        "memory ex",
        "memory/x",
        "rmemory/x",
        "mems 1",
        "mems ex",
        "mems/x",
        "mems/d",
        "MEMORY",
        "RMEMORY",
        "MEMS",
        "Memory",
        "Mems",
    ] {
        let name = command.split(' ').next().unwrap();
        assert_eq!(err(&mut s, command), invalid(name), "{command}");
        assert_eq!(observed(&mut s), before, "{command}");
    }
    let mut failing = inline(MEM, 100);
    let text = interactive(&mut failing, "memory\nmemory 1\n\nMEMS\n\nmems/x\n");
    assert_eq!(failing.position(), 5);
    for name in ["memory", "MEMS", "mems/x"] {
        let line = format!("error: {}\n", invalid(name));
        assert_eq!(text.matches(&line).count(), 1, "{name}: {text}");
    }
    assert!(!text.contains("pc=1 (ex) | EXCH"), "{text}");
}

#[test]
fn help_documents_v16_commands_in_aligned_columns() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    let column = rows[0].find("step forward").unwrap();
    for (name, text) in [
        ("memory", "continue forward until an EXCH or MXOR completes"),
        (
            "rmemory",
            "continue backward until an EXCH or MXOR is undone",
        ),
        (
            "mems",
            "list every EXCH and MXOR in the program by PC with its labels",
        ),
        (
            "halts",
            "list every HALT in the program by PC with its labels",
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
    assert_eq!(at("memory"), at("rbranch") + 1);
    assert_eq!(at("rmemory"), at("memory") + 1);
    assert_eq!(names[at("rmemory") + 1], "until PC|LABEL | if COND");
    assert_eq!(at("mems"), at("halts") + 1);
    assert_eq!(names[at("mems") + 1], "find MNEMONIC|rN");
    assert!(rows.len() >= 59);
    for sentence in [
        "memory and rmemory stop after an EXCH or MXOR word. Each is a stop, repeats on an empty line in a",
        "terminal and sets the state that diff prev and goto prev use. A watchpoint or breakpoint hit wins",
        "over a memory stop on the same step.",
        "mems lists every EXCH and MXOR in the program by PC, reached or not, and only inspects.",
        "flags rN fails for a register outside the register file that .regs sets.",
        "breakpoint hit wins over a branch stop on the same step.",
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
fn cli_commands_run_memory_rmemory_and_mems_on_a_stdin_program() {
    let commands = "mems; display r2; memory; diff prev; memory; memory; memory; \
                    rmemory; rmemory; rmemory; rmemory; status; help";
    let out = emu_ok(&["--debug", "--commands", commands], MEM);
    let expected = format!(
        "{SITES}\
         display 1: r2\n  1: r2 = 0 (0x00000000)\n\
         memory at pc=1 (ex) after 2 steps | machine pc=2\n\
         displays:\n  1: r2 = 9 (0x00000009)\n\
         pc: 0 -> 2\nr1: 0 -> 1\nr2: 0 -> 9\nmem[1]: 9 -> 0\n\
         memory at pc=3 after 2 steps | machine pc=4 (mx)\n\
         displays:\n  1: r2 = 9 (0x00000009)\n\
         memory at pc=4 (mx) after 1 steps | machine pc=5\n\
         displays:\n  1: r2 = 9 (0x00000009)\n\
         stopped: THalt at pc=6 (last) after 1 steps | machine pc=6 (last)\n\
         displays:\n  1: r2 = 9 (0x00000009)\n\
         memory at pc=4 (mx) after 2 steps | machine pc=4 (mx)\n\
         displays:\n  1: r2 = 9 (0x00000009)\n\
         memory at pc=3 after 1 steps | machine pc=3\n\
         displays:\n  1: r2 = 9 (0x00000009)\n\
         memory at pc=1 (ex) after 2 steps | machine pc=1 (ex)\n\
         displays:\n  1: r2 = 0 (0x00000000)\n\
         start reached after 1 steps at pc=0\n\
         displays:\n  1: r2 = 0 (0x00000000)\n\
         position: step 0 | F pc=0 | ADDI r1, 1\n\
         step limit: 1000000 (initial 1000000)\n\
         previous: step 1 | pc=1 (ex)\n\
         breakpoints: 0\n\
         watchpoints: 0\n\
         displays: 1\n\
         marks: 0\n\
         executed: 12 (6 forward, 6 backward)\n\
         {HELP}"
    );
    assert_eq!(out, expected);
    assert_eq!(
        emu_ok(&["--debug", "--commands", "mems; memory; rmemory"], PLAIN),
        "no memory ops\n\
         stopped: THalt at pc=1 after 1 steps | machine pc=1\n\
         start reached after 1 steps at pc=0\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "c; rmemory; rmemory"], HORIZON),
        "stopped: THalt at pc=4 after 4 steps | machine pc=4\n\
         memory at pc=3 after 1 steps | machine pc=3\n\
         stopped: THorizon at pc=2 after 0 steps | machine pc=3\n"
    );
    assert_eq!(
        emu_ok(&["--debug", "--commands", "memory"], OUTSIDE),
        "stopped: TMem at pc=1 after 1 steps | machine pc=1\n"
    );
}

#[test]
fn cli_commands_report_memory_and_mems_errors() {
    for command in [
        "memory 1",
        "rmemory 1",
        "memory/x",
        "mems 1",
        "mems/x",
        "MEMORY",
        "RMEMORY",
        "MEMS",
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("memory; {command}")],
            MEM,
        );
        assert!(!output.status.success(), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "memory at pc=1 (ex) after 2 steps | machine pc=2\n",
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
fn cli_piped_session_runs_memory_rmemory_and_mems() {
    let scratch = || std::env::temp_dir().join(format!("recant-debug-v16-{}", std::process::id()));
    let dir = TempDir(scratch());
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("program.s");
    std::fs::write(&path, MEM).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .arg("--debug")
        .arg(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(b"memory\n\nmems\nmemory\nrmemory\nMEMS\nmemory\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        format!(
            "memory at pc=1 (ex) after 2 steps | machine pc=2\n\
             {SITES}\
             memory at pc=3 after 2 steps | machine pc=4 (mx)\n\
             memory at pc=3 after 1 steps | machine pc=3\n"
        )
    );
    assert!(stderr.ends_with(&format!(":6: {}\n", invalid("MEMS"))));
    drop(dir);
    assert!(!scratch().exists());
}
