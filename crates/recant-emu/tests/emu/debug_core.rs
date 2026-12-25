use std::convert::Infallible;
use std::fs;

use recant_emu::check::Expect;
use recant_emu::debug::{Change, RunReport, Session, StepDiff, Stop, Watch};
use recant_emu::machine::{Dir, LIVE, NULL_ZERO, PEAK, Trap};

use crate::cli_harness::programs_dir;
use crate::debug_harness::{fixture, load_program};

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
    fs::read_dir(programs_dir())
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

fn change(target: Watch, before: u32, after: u32) -> Change {
    Change {
        target,
        before,
        after,
    }
}

#[test]
fn reversible_programs_continue_to_halt_and_back_to_the_full_initial_machine() {
    assert!(reversible_programs().count() >= 33);
    for name in reversible_programs() {
        let program = load_program(&name);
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
        let mut session = fixture(&name, 100);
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

#[test]
fn diffs_report_branch_register_memory_and_park_changes() {
    let (_, branch) = steps(&mut fixture("op_bra.s", 100), Dir::Forward, 2);
    assert_eq!(
        (branch[0].pc, branch[0].next_pc, branch[0].br),
        (0, 3, Some((0, 3)))
    );
    assert_eq!(
        (branch[1].pc, branch[1].next_pc, branch[1].br),
        (3, 4, Some((3, 0)))
    );

    let (_, exchange) = steps(&mut fixture("op_exch.s", 100), Dir::Forward, 1);
    assert_eq!(exchange[0].instruction.as_deref(), Some("EXCH r2, [r1]"));
    assert_eq!(
        exchange[0].changes,
        [change(Watch::Reg(2), 5, 99), change(Watch::Mem(2), 99, 5)]
    );

    let (_, mxor) = steps(&mut fixture("op_mxor.s", 100), Dir::Forward, 1);
    assert_eq!(mxor[0].changes, [change(Watch::Reg(2), 0, 0x1234)]);

    for (name, count, reg, before, after) in [
        ("op_park.s", 2, 1, LIVE, PEAK),
        ("op_parkz.s", 2, 3, LIVE, NULL_ZERO),
        ("op_wake.s", 1, 1, PEAK, LIVE),
        ("op_wakez.s", 1, 3, NULL_ZERO, LIVE),
    ] {
        let (_, diffs) = steps(&mut fixture(name, 100), Dir::Forward, count);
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
        let mut session = fixture(name, 100);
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
        let mut session = fixture(name, 100);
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
        let mut session = fixture(name, 100);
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
