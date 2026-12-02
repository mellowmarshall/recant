#![doc = "Debugger integration tests using the committed PISA-T assembly programs."]

use std::convert::Infallible;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use recant_emu::asm::{Program, assemble};
use recant_emu::check::Expect;
use recant_emu::debug::{Change, RunReport, Session, StepDiff, Stop, Watch};
use recant_emu::machine::{Dir, LIVE, NULL_ZERO, PEAK, Trap};

fn programs() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/programs"))
}

fn load(name: &str) -> Program {
    let path = programs().join(name);
    let source = fs::read_to_string(&path).unwrap();
    assemble(&source).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn session(name: &str) -> Session {
    Session::from_program(load(name), 100)
}

fn steps(session: &mut Session, direction: Dir, count: u64) -> (RunReport, Vec<StepDiff>) {
    let mut diffs = Vec::new();
    let each = |diff| {
        diffs.push(diff);
        Ok::<_, Infallible>(())
    };
    let report = match direction {
        Dir::Forward => session.step(count, each),
        Dir::Backward => session.step_back(count, each),
    }
    .unwrap();
    (report, diffs)
}

fn reversible_programs() -> impl Iterator<Item = String> {
    fs::read_dir(programs())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| {
            name.ends_with(".s")
                && (name.starts_with("op_") || name.starts_with("ex_"))
                && !matches!(
                    name.as_str(),
                    "op_burn.s" | "op_in_exch.s" | "op_out_commit.s"
                )
        })
}

#[test]
fn reversible_programs_continue_to_halt_and_back_to_the_full_initial_machine() {
    assert!(reversible_programs().count() >= 33);
    for name in reversible_programs() {
        let program = load(&name);
        let expected = program
            .expects
            .iter()
            .find_map(|expect| match *expect {
                Expect::Run(Trap::THalt, count) => Some(count),
                _ => None,
            })
            .unwrap();
        let initial = program.machine.clone();
        assert_eq!(initial.regs.len(), 32, "{name}");
        let mut session = Session::from_program(program, 100);
        let forward = session.cont();
        let halted = session.machine().clone();
        let stop = Stop::Trap {
            pc: halted.pc,
            trap: Trap::THalt,
        };
        assert_eq!(
            forward,
            RunReport {
                steps: expected,
                stop
            },
            "{name}"
        );
        assert_eq!(session.cont().steps, 0, "{name}");
        assert_eq!(session.machine(), &halted, "{name}");
        let backward = session.rcont();
        assert_eq!(backward.steps, expected, "{name}");
        if expected > 0 {
            assert_eq!(backward.stop, Stop::Start, "{name}");
        }
        assert_eq!(session.machine(), &initial, "{name}");
    }
}

#[test]
fn individual_and_batched_steps_undo_every_reversible_opcode_fixture() {
    for name in reversible_programs() {
        let mut session = session(&name);
        let initial = session.machine().clone();
        let mut ran = 0_u64;
        loop {
            let before = session.machine().clone();
            let (report, forward) = steps(&mut session, Dir::Forward, 1);
            let [forward] = forward.as_slice() else {
                panic!("{name}: missing step diff")
            };
            assert_eq!(forward.pc, before.pc, "{name}");
            assert_eq!(forward.next_pc, session.machine().pc, "{name}");
            if report.steps == 0 {
                assert_eq!(forward.trap, Some(Trap::THalt), "{name}");
                assert_eq!(session.machine(), &before, "{name}");
                break;
            }
            let after = session.machine().clone();
            let (report, backward) = steps(&mut session, Dir::Backward, 1);
            assert_eq!(report.stop, Stop::Completed, "{name}");
            assert_eq!(session.machine(), &before, "{name}");
            let [backward] = backward.as_slice() else {
                panic!("{name}: missing undo diff")
            };
            assert_eq!(backward.pc, forward.pc, "{name}");
            assert_eq!(backward.next_pc, before.pc, "{name}");
            assert_eq!(backward.instruction, forward.instruction, "{name}");
            assert_eq!(
                backward.br,
                forward.br.map(|(old, new)| (new, old)),
                "{name}"
            );
            assert_eq!(
                backward.changes,
                forward
                    .changes
                    .iter()
                    .map(|c| change(c.target, c.after, c.before))
                    .collect::<Vec<_>>(),
                "{name}"
            );
            assert_eq!(
                steps(&mut session, Dir::Forward, 1).0.stop,
                Stop::Completed,
                "{name}"
            );
            assert_eq!(session.machine(), &after, "{name}");
            ran += 1;
            assert!(ran < 100, "{name} did not reach HALT");
        }
        let halted = session.machine().clone();
        session.reset();
        let (forward, _) = steps(&mut session, Dir::Forward, ran);
        assert_eq!(forward.steps, ran, "{name}");
        assert_eq!(session.machine(), &halted, "{name}");
        let (backward, _) = steps(&mut session, Dir::Backward, ran);
        assert_eq!(backward.steps, ran, "{name}");
        assert_eq!(session.machine(), &initial, "{name}");
    }
}

fn change(target: Watch, before: u32, after: u32) -> Change {
    Change {
        target,
        before,
        after,
    }
}

#[test]
fn diffs_report_branch_register_memory_and_park_changes() {
    let (_, branch) = steps(&mut session("op_bra.s"), Dir::Forward, 2);
    assert_eq!(
        (branch[0].pc, branch[0].next_pc, branch[0].br),
        (0, 3, Some((0, 3)))
    );
    assert_eq!(
        (branch[1].pc, branch[1].next_pc, branch[1].br),
        (3, 4, Some((3, 0)))
    );

    let (_, exchange) = steps(&mut session("op_exch.s"), Dir::Forward, 1);
    assert_eq!(exchange[0].instruction.as_deref(), Some("EXCH r2, [r1]"));
    assert_eq!(
        exchange[0].changes,
        [change(Watch::Reg(2), 5, 99), change(Watch::Mem(2), 99, 5)]
    );

    let (_, mxor) = steps(&mut session("op_mxor.s"), Dir::Forward, 1);
    assert_eq!(mxor[0].changes, [change(Watch::Reg(2), 0, 0x1234)]);

    for (name, count, reg, before, after) in [
        ("op_park.s", 2, 1, LIVE, PEAK),
        ("op_parkz.s", 2, 3, LIVE, NULL_ZERO),
        ("op_wake.s", 1, 1, PEAK, LIVE),
        ("op_wakez.s", 1, 3, NULL_ZERO, LIVE),
    ] {
        let (_, diffs) = steps(&mut session(name), Dir::Forward, count);
        assert_eq!(
            diffs.last().unwrap().changes,
            [change(Watch::Park(reg), before, after)],
            "{name}"
        );
    }
}

#[test]
fn watchpoints_stop_both_ways_in_continue_and_step_commands() {
    for (name, hits) in [
        (
            "op_exch.s",
            vec![change(Watch::Reg(2), 5, 99), change(Watch::Mem(2), 99, 5)],
        ),
        ("op_parkz.s", vec![change(Watch::Park(3), LIVE, NULL_ZERO)]),
    ] {
        let mut session = session(name);
        let forward = hits.iter().copied().enumerate().collect::<Vec<_>>();
        let backward = hits
            .iter()
            .enumerate()
            .map(|(i, hit)| (i, change(hit.target, hit.after, hit.before)))
            .collect::<Vec<_>>();
        for hit in hits {
            session.add_watch(hit.target).unwrap();
        }
        assert_eq!(
            session.cont().stop,
            Stop::Watchpoint(forward.clone()),
            "{name}"
        );
        assert_eq!(
            session.rcont().stop,
            Stop::Watchpoint(backward.clone()),
            "{name}"
        );
        session.reset();
        assert_eq!(
            steps(&mut session, Dir::Forward, 10).0.stop,
            Stop::Watchpoint(forward),
            "{name}"
        );
        assert_eq!(
            steps(&mut session, Dir::Backward, 10).0.stop,
            Stop::Watchpoint(backward),
            "{name}"
        );
    }
}

#[test]
fn horizons_stop_at_the_instruction_without_mutating_the_machine() {
    for (name, pc, input, output) in [
        ("op_out_commit.s", 3, None, Some(7)),
        ("op_in_exch.s", 2, Some(6), None),
        ("op_burn.s", 1, None, None),
    ] {
        let mut session = session(name);
        let (report, forward) = steps(&mut session, Dir::Forward, u64::from(pc) + 1);
        assert_eq!(report.stop, Stop::Completed, "{name}");
        assert_eq!(forward.last().unwrap().input, input, "{name}");
        assert_eq!(forward.last().unwrap().output, output, "{name}");
        let horizon = session.machine().clone();
        assert!(
            matches!(
                session.cont().stop,
                Stop::Trap {
                    trap: Trap::THalt,
                    ..
                }
            ),
            "{name}"
        );
        assert_eq!(
            session.rcont(),
            RunReport {
                steps: 1,
                stop: Stop::Trap {
                    pc,
                    trap: Trap::THorizon
                },
            },
            "{name}"
        );
        assert_eq!(session.machine(), &horizon, "{name}");
        let (report, diffs) = steps(&mut session, Dir::Backward, 1);
        assert_eq!(
            report.stop,
            Stop::Trap {
                pc,
                trap: Trap::THorizon
            },
            "{name}"
        );
        assert_eq!(report.steps, 0, "{name}");
        assert_eq!(diffs[0].pc, pc, "{name}");
        assert_eq!(diffs[0].next_pc, pc + 1, "{name}");
        assert_eq!(diffs[0].trap, Some(Trap::THorizon), "{name}");
        assert!(diffs[0].changes.is_empty(), "{name}");
        assert_eq!(session.machine(), &horizon, "{name}");
    }
}

#[test]
fn ordinary_traps_are_atomic_and_backward_traps_report_the_fetch_pc() {
    for (name, direction, count, pc, trap) in [
        ("trap_mem_exch.s", Dir::Forward, 0, 0, Trap::TMem),
        ("trap_park.s", Dir::Forward, 2, 2, Trap::TPark),
        ("trap_decode.s", Dir::Forward, 1, 1, Trap::TDecode),
        ("trap_pc.s", Dir::Forward, 2, 101, Trap::TPc),
        ("trap_park_bwd.s", Dir::Backward, 0, 0, Trap::TPark),
        ("trap_come_bwd.s", Dir::Backward, 0, 2, Trap::TCome),
        ("trap_halt.s", Dir::Backward, 1, 0, Trap::THalt),
    ] {
        let mut session = session(name);
        let initial = session.machine().clone();
        assert_eq!(
            steps(&mut session, direction, count).0.stop,
            Stop::Completed,
            "{name}"
        );
        let stopped = session.machine().clone();
        let (report, diffs) = steps(&mut session, direction, 1);
        assert_eq!(
            report,
            RunReport {
                steps: 0,
                stop: Stop::Trap { pc, trap }
            },
            "{name}"
        );
        assert_eq!(diffs[0].pc, pc, "{name}");
        assert_eq!(diffs[0].next_pc, stopped.pc, "{name}");
        assert_eq!(diffs[0].trap, Some(trap), "{name}");
        assert!(diffs[0].changes.is_empty(), "{name}");
        assert_eq!(session.machine(), &stopped, "{name}");
        assert_eq!(
            steps(&mut session, direction.flip(), count).0.steps,
            count,
            "{name}"
        );
        assert_eq!(session.machine(), &initial, "{name}");
    }
}

fn cli(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_recant-emu"));
    command.args(args).arg(programs().join(program));
    command
}

fn pipe(program: &str, args: &[&str], input: &str) -> Output {
    let mut child = cli(program, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn stdout(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

fn assert_lines(output: &str, expected: &[&str]) {
    for &line in expected {
        assert!(
            output.lines().any(|actual| actual == line),
            "missing {line:?}:\n{output}"
        );
    }
}

struct Script(PathBuf);

impl Script {
    fn new(text: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "recant-debug-{}-{sequence}.txt",
            std::process::id()
        ));
        let mut file = File::create_new(&path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn cli_script_resolves_breakpoints_both_ways_and_skips_the_starting_breakpoint() {
    let script = Script::new(
        "b 0\nb top\nbl\nstep 21\ndisasm 1\ndb top\ncont\nrc\ndelete 0\nbreaks\nquit\nignored\n",
    );
    let output = stdout(
        cli("ex_loop.s", &["--debug", "--script", script.path()])
            .output()
            .unwrap(),
    );
    assert_lines(
        &output,
        &[
            "breakpoint at pc=1 (top) after 1 steps",
            "  top:",
            "> 1: CBNZ r2, -3",
            "stopped: THalt at pc=5 after 20 steps | machine pc=5",
            "breakpoint at pc=0 after 21 steps",
            "no breakpoints",
        ],
    );

    let output = stdout(pipe(
        "ex_loop.s",
        &["--debug"],
        "s 21\nbreak back\nb 0x1\nrcont\nsb 21\ndb back\ndb 1\nrc\nstate\nq\n",
    ));
    assert_lines(
        &output,
        &[
            "breakpoint at pc=4 (back) after 1 steps",
            "breakpoint at pc=1 (top) after 3 steps",
            "start reached after 17 steps at pc=0",
            "pc=0 br=0 dir=fwd",
        ],
    );
}

#[test]
fn cli_pipe_inspects_watches_step_diffs_and_reset() {
    let output = stdout(pipe(
        "op_exch.s",
        &["--debug"],
        "w r2\nwatch mem[0x2]\nwl\ns\nregs\nmem 2 1\nmem 3\nsb\nstate\ns\nreset\nwatches\ndw 0\nunwatch 0\nwl\nq\n",
    ));
    assert_lines(
        &output,
        &[
            "F pc=0 EXCH r2, [r1] | pc=1 | r2: 5 -> 99 | mem[2]: 99 -> 5",
            "watchpoint 1 at pc=1 after 1 steps | mem[2]: 99 -> 5",
            "B pc=0 EXCH r2, [r1] | pc=0 | r2: 99 -> 5 | mem[2]: 5 -> 99",
            "watchpoint 0 at pc=0 after 1 steps | r2: 99 -> 5",
            "r31=0",
            "mem[2]=5",
            "mem[3]=0",
            "pc=0 br=0 dir=fwd",
            "reset to pc=0",
            "removed watchpoint 0: r2",
            "removed watchpoint 0: mem[2]",
            "no watchpoints",
        ],
    );
    assert_eq!(output.matches("watchpoint 1: mem[2]").count(), 3);
    assert!(!output.contains("recant-emu> "));

    let output = stdout(pipe(
        "op_parkz.s",
        &["--debug"],
        "w park[r3]\nc\nflags\nrc\nhelp\n",
    ));
    assert!(output.contains("park[r3]: Live -> NullZero"));
    assert!(output.contains("park[r3]=NullZero"));
    assert!(output.contains("park[r3]: NullZero -> Live"));
    assert!(output.contains("sb, step-back [N]"));
}

#[test]
fn cli_reports_horizon_limit_and_script_implies_debug() {
    let script = Script::new("step 5\ncont\nrcont\nsb\nstate\nq\n");
    let output = stdout(
        cli(
            "op_out_commit.s",
            &["--script", script.path(), "--steps", "4"],
        )
        .output()
        .unwrap(),
    );
    assert_lines(
        &output,
        &[
            "step limit reached after 4 steps at pc=4",
            "stopped: THalt at pc=5 after 1 steps | machine pc=5",
            "stopped: THorizon at pc=3 after 1 steps | machine pc=4",
            "B pc=3 OUT_COMMIT r1 | THorizon",
            "stopped: THorizon at pc=3 after 0 steps | machine pc=4",
            "output: 3 7",
        ],
    );
}

#[test]
fn cli_rejects_bad_options_and_reports_batch_command_source_and_line() {
    for flag in ["--check", "--disasm", "--trace", "--backward"] {
        let output = cli("ex_loop.s", &["--debug", flag]).output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--debug conflicts"));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_recant-emu"))
        .args(["--debug", "--script"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--script needs a file"));

    let script = Script::new("# line 1\nb absent\nstate\n");
    let output = cli("ex_loop.s", &["--script", script.path()])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains(&format!("{}:2: unknown label", script.path()))
    );

    for (command, message) in [
        ("wake", "invalid command or arguments"),
        ("s -2", "invalid step count"),
        ("mem 0 9", "memory range is out of bounds"),
        ("break 22", "PC 22 is outside program memory"),
        ("watch mem[9]", "mem[9] is outside the machine's state"),
        ("watch park[r32]", "expected a register"),
        ("unwatch 9", "no watchpoint 9"),
    ] {
        let output = pipe("ex_loop.s", &["--debug"], &format!("\n{command}\nstate\n"));
        assert!(!output.status.success(), "{command}");
        assert!(output.stdout.is_empty(), "{command}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains(&format!("stdin:2: {message}")),
            "{command}: {error}"
        );
    }
}
