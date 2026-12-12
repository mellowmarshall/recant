#![doc = "Tests for `recant-emu --debug` v20: `horizon` and `rhorizon` navigation and `horizons` static audit."]

use std::convert::Infallible;
use std::io::{Cursor, Write};
use std::process::{Command, Output, Stdio};

use recant_emu::asm::assemble;
use recant_emu::debug::{HELP, RunReport, Session, Stop, Watch, run_command_string, run_commands};
use recant_emu::machine::Trap;

const MAIN: &str = "\
.input 42
.reg r2, 5
        ADDI r2, 1
take:   IN_EXCH r1
        ADDI r1, 3
emit:   OUT_COMMIT r1
        ADDI r2, 2
erase:  BURN r1
        ADDI r2, 4
done:   HALT
";

const SITES: &str = "\
pc=1 (take) | IN_EXCH r1
pc=3 (emit) | OUT_COMMIT r1
pc=5 (erase) | BURN r1
";

const PLAIN: &str = "\
.reg r1, 3
.reg r2, 4
.data 0, 7
        ADDI r1, 1
        SLLX r3, r1, 1
        SWAP r1, r2
        EXCH r1, [r0]
        PARK r2
        WAKE r2
from_b: BRA to_b
to_b:   CBRA from_b
        HALT
";

fn inline(source: &str, max_steps: u64) -> Session {
    let program = assemble(source).unwrap_or_else(|error| panic!("{error}"));
    Session::from_program(program, max_steps)
}

fn ok(session: &mut Session, commands: &str) -> String {
    let mut out = Vec::new();
    run_command_string(session, commands, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn interactive(session: &mut Session, input: &str) -> String {
    let mut out = Vec::new();
    run_commands(session, Cursor::new(input), &mut out, "tty", true).unwrap();
    String::from_utf8(out).unwrap()
}

fn prompted(replies: &[&str]) -> String {
    replies
        .iter()
        .map(|reply| format!("recant-emu> {reply}"))
        .collect()
}

fn invalid(command: &str) -> String {
    format!("invalid command or arguments for '{command}' (see help)")
}

fn horizon(steps: u64, pc: u32) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Horizon(pc),
    }
}

fn trapped(steps: u64, pc: u32, trap: Trap) -> RunReport {
    RunReport {
        steps,
        stop: Stop::Trap { pc, trap },
    }
}

fn step(session: &mut Session, count: u64) -> RunReport {
    session.step(count, |_| Ok::<_, Infallible>(())).unwrap()
}

#[test]
fn run_to_horizon_stops_after_each_in_out_and_burn_then_halts() {
    let mut s = inline(MAIN, 100);
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (2, 2, 42)
    );
    assert!(s.machine().input.is_empty());

    assert_eq!(s.run_to_horizon(), horizon(2, 3));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (4, 4, 45)
    );
    assert_eq!(s.machine().output, vec![45]);

    assert_eq!(s.run_to_horizon(), horizon(2, 5));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (6, 6, 0)
    );

    assert_eq!(s.run_to_horizon(), trapped(1, 7, Trap::THalt));
    assert_eq!(s.run_to_horizon(), trapped(0, 7, Trap::THalt));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[2]),
        (7, 7, 12)
    );
}

#[test]
fn run_to_rhorizon_stops_at_every_horizon_boundary_and_start() {
    let mut s = inline(MAIN, 100);
    assert_eq!(s.cont(), trapped(7, 7, Trap::THalt));
    assert_eq!(s.run_to_rhorizon(), horizon(1, 5));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[2]),
        (6, 6, 8)
    );
    let at_burn = s.machine().clone();
    assert_eq!(s.run_to_rhorizon(), horizon(0, 5));
    assert_eq!(s.machine(), &at_burn);

    s.reset();
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(s.run_to_horizon(), horizon(2, 3));
    assert_eq!(
        step(&mut s, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed
        }
    );
    assert_eq!(s.machine().regs[2], 8);
    assert_eq!(s.run_to_rhorizon(), horizon(1, 3));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[2]),
        (4, 4, 6)
    );
    let at_out = s.machine().clone();
    assert_eq!(s.run_to_rhorizon(), horizon(0, 3));
    assert_eq!(s.machine(), &at_out);

    s.reset();
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(
        step(&mut s, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed
        }
    );
    assert_eq!(s.machine().regs[1], 45);
    assert_eq!(s.run_to_rhorizon(), horizon(1, 1));
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (2, 2, 42)
    );
    let at_in = s.machine().clone();
    assert_eq!(s.run_to_rhorizon(), horizon(0, 1));
    assert_eq!(s.machine(), &at_in);

    s.reset();
    let initial = s.machine().clone();
    assert_eq!(
        step(&mut s, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed
        }
    );
    assert_eq!(
        s.run_to_rhorizon(),
        RunReport {
            steps: 1,
            stop: Stop::Start
        }
    );
    assert_eq!(s.machine(), &initial);
}

#[test]
fn rburn_still_traps_thorizon_on_in_and_out_while_rhorizon_stops_cleanly() {
    let mut s = inline(MAIN, 100);
    assert_eq!(s.run_to_horizon(), horizon(2, 1));
    assert_eq!(
        step(&mut s, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed
        }
    );
    assert_eq!(s.run_to_rburn(), trapped(1, 1, Trap::THorizon));
    assert_eq!(s.run_to_rhorizon(), horizon(0, 1));

    assert_eq!(s.run_to_horizon(), horizon(2, 3));
    assert_eq!(
        step(&mut s, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed
        }
    );
    assert_eq!(s.run_to_rburn(), trapped(1, 3, Trap::THorizon));
    assert_eq!(s.run_to_rhorizon(), horizon(0, 3));
}

#[test]
fn horizon_and_rhorizon_skip_non_horizon_families_and_preserve_non_horizon_traps() {
    let mut plain = inline(PLAIN, 100);
    assert_eq!(plain.run_to_horizon(), trapped(8, 8, Trap::THalt));
    assert_eq!(
        plain.run_to_rhorizon(),
        RunReport {
            steps: 8,
            stop: Stop::Start,
        }
    );

    let mut empty_in = inline("IN_EXCH r1\nHALT\n", 100);
    assert_eq!(empty_in.run_to_horizon(), trapped(0, 0, Trap::TIn));

    let mut nonzero_in = inline(".input 9\n.reg r1, 1\nIN_EXCH r1\nHALT\n", 100);
    assert_eq!(nonzero_in.run_to_horizon(), trapped(0, 0, Trap::TNull));

    let mut zero_dst = inline(".input 9\nIN_EXCH r0\nHALT\n", 100);
    assert_eq!(zero_dst.run_to_horizon(), trapped(0, 0, Trap::TZero));

    let mut parked_fwd = inline(".input 9\nPARK r1\nIN_EXCH r1\nHALT\n", 100);
    assert_eq!(parked_fwd.run_to_horizon(), trapped(1, 1, Trap::TPark));

    let mut parked_bwd = inline(".park r1, 1\n.pc after\nIN_EXCH r1\nafter: HALT\n", 100);
    assert_eq!(parked_bwd.run_to_rhorizon(), trapped(0, 0, Trap::TPark));
}

#[test]
fn watchpoints_breakpoints_and_limits_win_over_horizon_and_rhorizon() {
    let mut watch = inline(MAIN, 100);
    watch.add_watch(Watch::Reg(1)).unwrap();
    let hit = watch.run_to_horizon();
    assert_eq!(hit.steps, 2);
    assert!(
        matches!(&hit.stop, Stop::Watchpoint(hits) if hits[0].1.after == 42),
        "{hit:?}"
    );
    watch.unwatch(0).unwrap();

    let mut brk = inline(MAIN, 100);
    brk.add_break(2).unwrap();
    assert_eq!(
        brk.run_to_horizon(),
        RunReport {
            steps: 2,
            stop: Stop::Breakpoint(2),
        }
    );
    assert!(brk.delete_break(2));
    assert_eq!(brk.run_to_horizon(), horizon(2, 3));
    assert_eq!(
        step(&mut brk, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed
        }
    );
    brk.add_break(4).unwrap();
    assert_eq!(
        brk.run_to_rhorizon(),
        RunReport {
            steps: 1,
            stop: Stop::Breakpoint(4),
        }
    );
    assert_eq!(brk.run_to_rhorizon(), horizon(0, 3));

    let mut limited = inline(MAIN, 1);
    assert_eq!(
        limited.run_to_horizon(),
        RunReport {
            steps: 1,
            stop: Stop::Limit,
        }
    );
    assert_eq!(limited.run_to_horizon(), horizon(1, 1));

    let mut disabled = inline(MAIN, 100);
    disabled.add_break(2).unwrap();
    disabled.add_watch(Watch::Reg(1)).unwrap();
    disabled.set_all_breaks_enabled(false);
    disabled.set_all_watches_enabled(false);
    assert_eq!(disabled.run_to_horizon(), horizon(2, 1));
    assert_eq!(disabled.run_to_horizon(), horizon(2, 3));
    assert_eq!(
        step(&mut disabled, 1),
        RunReport {
            steps: 1,
            stop: Stop::Completed,
        }
    );
    disabled.add_break(4).unwrap();
    disabled.set_all_breaks_enabled(false);
    assert_eq!(disabled.run_to_rhorizon(), horizon(1, 3));
}

#[test]
fn horizon_and_rhorizon_are_stops_that_set_previous_state_and_show_displays() {
    let mut s = inline(MAIN, 100);
    assert_eq!(
        ok(&mut s, "horizon; diff prev"),
        "horizon at pc=1 (take) after 2 steps | machine pc=2\n\
         pc: 0 -> 2\nr1: 0 -> 42\nr2: 5 -> 6\ninput: [42] -> []\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 0 | pc=0\n"));
    assert_eq!(
        ok(&mut s, "horizon; diff prev"),
        "horizon at pc=3 (emit) after 2 steps | machine pc=4\n\
         pc: 2 -> 4\nr1: 42 -> 45\noutput: [] -> [45]\n"
    );
    assert_eq!(ok(&mut s, "goto prev"), "at step 2 | pc=2\n");
    assert_eq!(
        (s.position(), s.machine().pc, s.machine().regs[1]),
        (2, 2, 42)
    );

    assert_eq!(
        ok(&mut s, "c; rhorizon; diff prev"),
        "stopped: THalt at pc=7 (done) after 5 steps | machine pc=7 (done)\n\
         horizon at pc=5 (erase) after 1 steps | machine pc=6\n\
         pc: 7 -> 6\nr2: 12 -> 8\n"
    );
    assert!(ok(&mut s, "status").contains("previous: step 7 | pc=7 (done)\n"));
    assert_eq!(ok(&mut s, "goto prev"), "at step 7 | pc=7 (done)\n");

    let mut shown = inline(MAIN, 100);
    assert_eq!(
        ok(&mut shown, "display r1; display/x r2; horizon; s; rhorizon"),
        "display 1: r1\n  1: r1 = 0 (0x00000000)\n\
         display 2: /x r2\n  2: r2 = 0x00000005\n\
         horizon at pc=1 (take) after 2 steps | machine pc=2\n\
         displays:\n  1: r1 = 42 (0x0000002a)\n  2: r2 = 0x00000006\n\
         F pc=2 ADDI r1, 3 | pc=3 | r1: 42 -> 45\n\
         stepped 1 at pc=3 (emit)\n\
         displays:\n  1: r1 = 45 (0x0000002d)\n  2: r2 = 0x00000006\n\
         horizon at pc=1 (take) after 1 steps | machine pc=2\n\
         displays:\n  1: r1 = 42 (0x0000002a)\n  2: r2 = 0x00000006\n"
    );
}

#[test]
fn an_empty_terminal_line_repeats_horizon_and_rhorizon() {
    let mut s = inline(MAIN, 100);
    let text = interactive(&mut s, "horizon\n\n\n\nrhorizon\n\n");
    assert_eq!(
        text,
        prompted(&[
            "horizon at pc=1 (take) after 2 steps | machine pc=2\n",
            "horizon at pc=3 (emit) after 2 steps | machine pc=4\n",
            "horizon at pc=5 (erase) after 2 steps | machine pc=6\n",
            "stopped: THalt at pc=7 (done) after 1 steps | machine pc=7 (done)\n",
            "horizon at pc=5 (erase) after 1 steps | machine pc=6\n",
            "horizon at pc=5 (erase) after 0 steps | machine pc=6\n",
            "",
        ])
    );
    assert_eq!((s.position(), s.machine().pc), (6, 6));

    let mut scripted = inline(MAIN, 100);
    let mut out = Vec::new();
    run_commands(
        &mut scripted,
        Cursor::new("horizon\n\n\n"),
        &mut out,
        "script",
        false,
    )
    .unwrap();
    assert_eq!(scripted.position(), 2);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "horizon at pc=1 (take) after 2 steps | machine pc=2\n"
    );
}

#[test]
fn horizons_lists_every_horizon_word_by_pc_including_unreached_and_only_inspects() {
    let mut s = inline(MAIN, 100);
    assert_eq!(ok(&mut s, "horizons"), SITES);
    assert_eq!((s.position(), s.machine().pc), (0, 0));
    assert!(ok(&mut s, "status").contains("previous: none\n"));

    let mut plain = inline(PLAIN, 100);
    assert_eq!(ok(&mut plain, "horizons"), "no horizons\n");
    let mut empty = inline("", 100);
    assert_eq!(ok(&mut empty, "horizons"), "no horizons\n");

    let unreached_src = "\
        ADDI r1, 1
        HALT
dead_in: IN_EXCH r2
dead_out: OUT_COMMIT r2
dead_burn: BURN r2
";
    let mut unreached = inline(unreached_src, 100);
    assert_eq!(
        ok(&mut unreached, "horizons"),
        "pc=2 (dead_in) | IN_EXCH r2\n\
         pc=3 (dead_out) | OUT_COMMIT r2\n\
         pc=4 (dead_burn) | BURN r2\n"
    );
    assert_eq!(unreached.run_to_horizon(), trapped(1, 1, Trap::THalt));

    let mut tty = inline(MAIN, 100);
    let text = interactive(&mut tty, "display r1\nhorizon\nhorizons\n\n");
    assert_eq!(
        text,
        prompted(&[
            "display 1: r1\n  1: r1 = 0 (0x00000000)\n",
            "horizon at pc=1 (take) after 2 steps | machine pc=2\n\
             displays:\n  1: r1 = 42 (0x0000002a)\n",
            SITES,
            "horizon at pc=3 (emit) after 2 steps | machine pc=4\n\
             displays:\n  1: r1 = 45 (0x0000002d)\n",
            "",
        ])
    );
    assert!(ok(&mut tty, "status").contains("previous: step 2 | pc=2\n"));

    let mut bad = inline(MAIN, 100);
    assert_eq!(
        ok(&mut bad, "horizon"),
        "horizon at pc=1 (take) after 2 steps | machine pc=2\n"
    );
    let before_machine = bad.machine().clone();
    let before_status = ok(&mut bad, "status");
    for form in [
        "horizon 1",
        "rhorizon 1",
        "horizons 1",
        "horizon/x",
        "rhorizon/x",
        "horizons/x",
        "HORIZON",
        "RHORIZON",
        "HORIZONS",
    ] {
        let mut out = Vec::new();
        let err = run_command_string(&mut bad, form, &mut out).unwrap_err();
        let name = form.split(' ').next().unwrap();
        assert_eq!(err, format!("--commands:1: {}", invalid(name)));
        assert!(out.is_empty(), "{form}");
    }
    assert_eq!(bad.machine(), &before_machine);
    assert_eq!(ok(&mut bad, "status"), before_status);
}

#[test]
fn help_documents_v20_commands_in_aligned_columns() {
    let paragraphs: Vec<_> = HELP.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 3);
    let rows: Vec<_> = paragraphs[0].lines().collect();
    assert!(rows.len() >= 71, "{}", rows.len());
    let column = rows[0].find("step forward").unwrap();
    assert_eq!(column, 31);
    for (name, text) in [
        (
            "horizon",
            "continue forward until a BURN, IN_EXCH or OUT_COMMIT completes",
        ),
        (
            "rhorizon",
            "continue backward to a BURN, IN_EXCH or OUT_COMMIT horizon",
        ),
        (
            "horizons",
            "list every BURN, IN_EXCH and OUT_COMMIT in the program by PC with its labels",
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
    assert_eq!(at("horizon"), at("ralu") + 1);
    assert_eq!(at("rhorizon"), at("horizon") + 1);
    assert!(at("rhorizon") < at("until PC|LABEL | if COND"));
    assert_eq!(at("horizons"), at("alus") + 1);
    assert!(at("horizons") < at("find MNEMONIC|rN"));
    for sentence in [
        "horizon and rhorizon stop at a BURN, IN_EXCH or OUT_COMMIT word (forward after it completes,\n",
        "backward at its THorizon boundary). Each is a stop, repeats on an empty line in a terminal and sets\n",
        "the state that diff prev and goto prev use. A watchpoint or breakpoint hit wins over a horizon stop\n",
        "on the same step.\n",
        "horizons lists every BURN, IN_EXCH and OUT_COMMIT in the program by PC, reached or not, and only inspects.",
    ] {
        assert!(paragraphs[1].contains(sentence), "{sentence}");
    }
    assert!(paragraphs[1].contains("horizons lists every BURN, IN_EXCH and OUT_COMMIT in the program by PC, reached or not, and only inspects."));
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

#[test]
fn cli_commands_report_horizon_rhorizon_and_horizons_errors() {
    for command in [
        "horizon 1",
        "rhorizon 1",
        "horizons 1",
        "horizon/x",
        "rhorizon/x",
        "horizons/x",
        "HORIZON",
        "RHORIZON",
        "HORIZONS",
    ] {
        let output = emu(
            &["--debug", "--commands", &format!("horizon; {command}")],
            MAIN,
        );
        assert!(!output.status.success(), "{command}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "horizon at pc=1 (take) after 2 steps | machine pc=2\n",
            "{command}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let name = command.split(' ').next().unwrap();
        let expected = format!("--commands:2: {}\n", invalid(name));
        assert!(stderr.ends_with(&expected), "{command}: {stderr}");
    }
}

#[doc = "Fresh scratch directory created exclusively for one test and removed on drop."]
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn create(prefix: &str) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for attempt in 0..1024u32 {
            let path = base.join(format!("{prefix}-{pid}-{attempt}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    panic!(
                        "failed to create scratch directory {}: {error}",
                        path.display()
                    )
                }
            }
        }
        panic!("exhausted scratch directory names for {prefix}-{pid}");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_piped_session_runs_horizon_rhorizon_and_horizons() {
    let dir = TempDir::create("recant-debug-v20");
    let created = dir.0.clone();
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
    pipe.write_all(b"horizon\n\nhorizons\nhorizon\nc\nrhorizon\nHORIZONS\nhorizon\n")
        .unwrap();
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}{stderr}");
    assert_eq!(
        stdout,
        format!(
            "horizon at pc=1 (take) after 2 steps | machine pc=2\n\
             {SITES}\
             horizon at pc=3 (emit) after 2 steps | machine pc=4\n\
             stopped: THalt at pc=7 (done) after 3 steps | machine pc=7 (done)\n\
             horizon at pc=5 (erase) after 1 steps | machine pc=6\n"
        )
    );
    assert!(stderr.ends_with(&format!(":7: {}\n", invalid("HORIZONS"))));
    drop(dir);
    assert!(!created.exists());
}
