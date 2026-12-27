#![doc = "Live spatial differential, inverse and fault tests."]

#[path = "../examples/spatial_verify_report/cases.rs"]
mod cases;
#[path = "spatial_verify/faults.rs"]
mod faults;
#[path = "spatial_verify/reports.rs"]
mod reports;

use recant_emu::asm::assemble;
use recant_emu::isa::Instr;
use recant_emu::spatial_cluster::{
    ChannelId, ClusterError, ClusterState, IslandAction::*, IslandId, IslandSpec, ProfileArch,
    SchedulePolicy as Native, SpatialClusterSpec, exec_backward, exec_forward,
};
use recant_emu::spatial_debug::Session;
use recant_emu::spatial_verify::{SchedulePolicy::*, *};

const A: IslandId = IslandId(1);
const B: IslandId = IslandId(2);
const LINK: ChannelId = ChannelId(1);

fn image(source: &str) -> SpatialClusterSpec {
    let island = IslandSpec::from_program(
        A,
        "compute",
        ProfileArch::Pisa,
        10,
        assemble(source).unwrap(),
        vec![RunUntilHalt],
    )
    .unwrap();
    SpatialClusterSpec {
        islands: vec![island],
        channels: vec![],
    }
}

#[test]
fn all_pairs_match_native_endpoints_and_clocks() {
    for (name, spec) in cases::canonical() {
        let oracle = exec_forward(&spec, Native::RoundRobin).unwrap();
        let end = oracle
            .profile()
            .islands
            .values()
            .map(|i| i.finish_ps)
            .max()
            .unwrap();
        let traces = SchedulePolicy::ALL.map(|policy| record(&spec, policy).unwrap());
        for left in &traces {
            assert_eq!(left.terminal, *oracle.state(), "{name}");
            assert_eq!(left.metrics.makespan_ps, end);
            assert_eq!(left.metrics.forward, left.cycles.len());
            assert!(left.residual.is_empty());
            if name == "commit horizon" {
                assert_eq!(
                    exec_backward(&oracle, Native::RoundRobin),
                    Err(ClusterError::IrreversibleCommit(LINK))
                );
                assert_eq!(left.metrics.horizon, Some((B, LINK)));
                assert_eq!(left.metrics.receipts[&LINK], [9]);
                assert_eq!((left.metrics.forward, left.metrics.backward), (9, 5));
                assert_eq!(left.cycles[3].word, Some(9));
                let mut session = Session::new(&spec, Native::RoundRobin).unwrap();
                session.step_forward(4).unwrap();
                assert_eq!(&left.reversed, session.state());
            } else {
                assert_eq!(left.metrics.forward, left.metrics.backward);
                assert_eq!(left.metrics.horizon, None);
                assert_eq!(left.reversed, ClusterState::initial(&spec).unwrap());
                assert_eq!(
                    left.reversed,
                    exec_backward(&oracle, Native::ConsumerFirst).unwrap()
                );
            }
            for right in &traces {
                let result = compare_traces(left, right);
                assert!(result.backward_equivalent);
                assert!(result.equivalent(), "{result:?}");
                if left.policy == right.policy {
                    assert_eq!(result.first, None);
                }
            }
        }
    }
}

#[test]
fn each_round_robin_tick_agrees_with_the_debugger() {
    for (_, spec) in cases::canonical() {
        let trace = record(&spec, RoundRobin).unwrap();
        let mut session = Session::new(&spec, Native::RoundRobin).unwrap();
        let mut peaks = std::collections::BTreeMap::<ChannelId, usize>::new();
        for tick in trace.cycles {
            let stop = session.step_forward(1).unwrap();
            assert_eq!(tick.cycle, stop.tick);
            assert_eq!(Some(tick.island), stop.island);
            let snapshot = session.snapshot();
            for (id, sample) in tick.islands {
                let m = &snapshot.islands[&id].machine;
                assert_eq!(sample.pc, m.pc);
                assert_eq!(sample.registers, m.regs);
            }
            for (id, sample) in tick.channels {
                let ch = &snapshot.channels[&id];
                let peak = peaks.entry(id).or_default();
                *peak = (*peak).max(ch.fifo.len);
                assert_eq!(
                    sample,
                    FifoSample {
                        occupancy: ch.fifo.len,
                        peak: *peak,
                        stalls: ch.stalls
                    }
                );
            }
        }
    }
}

#[test]
fn exact_issue_order_and_earliest_changed_coordinates() {
    let spec = cases::burst();
    let trace = record(&spec, ClockDriven).unwrap();
    assert_eq!(
        trace.cycles.iter().map(|t| t.island).collect::<Vec<_>>(),
        [A, A, B, A, A, B, B, B]
    );
    assert_eq!(
        trace
            .cycles
            .iter()
            .map(|t| t.word.unwrap())
            .collect::<Vec<_>>(),
        [11, 0, 11, 13, 17, 0, 13, 17]
    );
    assert_eq!(trace.metrics.makespan_ps, 75);
    assert_eq!(trace.metrics.stalls(), 1);
    for (policy, cycle, stalls, peak) in [(RoundRobin, 2, 3, -2), (Adversarial, 3, 1, 0)] {
        let result = compare_schedules(&spec, ClockDriven, policy).unwrap();
        assert!(result.equivalent());
        let first = result.first.unwrap();
        assert_eq!(first.cycle, cycle);
        assert_eq!(first.locations.islands, [A, B].into());
        assert_eq!(first.locations.channels, [LINK].into());
        assert_eq!(
            first.locations.registers,
            if cycle == 2 {
                [(B, 1)].into()
            } else {
                [(A, 3), (B, 1)].into()
            }
        );
        assert_eq!(result.stall_delta, stalls);
        assert_eq!(result.peak_delta[&LINK], peak);
        assert_eq!(result.makespan_delta_ps, 0);
    }
}

#[test]
fn op_only_and_prefix_changes_are_visible() {
    let a = image("XORI r1, 0\nHALT");
    let mut b = image("ADDI r1, 0\nHALT");
    let result = compare_images(&a, &b, Priority).unwrap();
    assert!(result.equivalent());
    assert_eq!(result.first.unwrap().cycle, 1);
    assert_eq!(
        record(&a, Priority).unwrap().cycles[1].instruction,
        Some(Instr::Halt)
    );
    b.islands[0].actions.push(RunPisa { steps: 0 });
    let short = image("ADDI r1, 0\nHALT");
    let diff = compare_images(&short, &b, ClockDriven).unwrap();
    assert_eq!(diff.first.unwrap().cycle, 3);
    assert_eq!(diff.makespan_delta_ps, 0);
    assert_eq!(record(&b, Priority).unwrap().cycles[2].instruction, None);
}

#[test]
fn different_outputs_inputs_and_receipts_fail_equivalence() {
    let a = image("ADDI r1, 3\nHALT");
    let b = image("ADDI r1, 4\nHALT");
    let changed = compare_images(&a, &b, ClockDriven).unwrap();
    assert!(!changed.equivalent());
    assert!(changed.backward_equivalent);
    assert_eq!(changed.terminal.registers, [(A, 1)].into());
    let mut changed = cases::horizon();
    changed.islands[0].initial_regs[1] += 1;
    let result = compare_images(&cases::horizon(), &changed, RoundRobin).unwrap();
    assert_eq!(result.first.unwrap().cycle, 0);
    assert!(!result.backward_equivalent);
    assert_eq!(result.terminal.channels, [LINK].into());
}

#[test]
#[doc = "Assembly emitted by spatial and spatial_opt for the MIR pair(1, 32, &[9]) under RoundRobin."]
fn direct_and_optimized_mir_images_restore_every_word() {
    let mut direct = image(
        r#"
.mem 3
XORI r3, 1
EXCH r1, [r3]
XORI r3, 1
XORI r3, 2
MXOR r2, [r3]
PARKZ r2
WAKEZ r2
EXCH r1, [r3]
XORI r3, 2
XORI r3, 2
EXCH r1, [r3]
XORI r3, 2
MXOR r2, [r0]
PARKZ r2
WAKEZ r2
EXCH r1, [r0]
HALT"#,
    );
    let mut optimized = image(
        r#"
.mem 3
XORI r4, 2
XORI r3, 1
EXCH r1, [r3]
XORI r3, 1
MXOR r2, [r4]
PARKZ r2
WAKEZ r2
EXCH r1, [r4]
EXCH r1, [r4]
MXOR r2, [r0]
PARKZ r2
WAKEZ r2
EXCH r1, [r0]
XORI r4, 2
HALT"#,
    );
    for input in [0, 9, u32::MAX] {
        direct.islands[0].initial_mem[1] = input;
        optimized.islands[0].initial_mem[1] = input;
        for policy in SchedulePolicy::ALL {
            let result = compare_images(&direct, &optimized, policy).unwrap();
            assert!(result.equivalent());
            assert_eq!(result.first.unwrap().cycle, 1);
            assert_eq!(result.makespan_delta_ps, -20);
            assert_eq!(result.baseline.forward, 17);
            assert_eq!(result.candidate.backward, 15);
            let run = record(&optimized, policy).unwrap();
            assert_eq!(run.terminal.machines[&A].mem, [input, 0, 0]);
            assert_eq!(run.reversed, run.initial);
        }
    }
}

#[test]
fn bounded_execution_accepts_the_limit_and_refuses_another_tick() {
    let mut spec = image(".br -1\nagain: CBRA back\nback: BRA again");
    assert_eq!(record(&spec, ClockDriven), Err(VerifyError::CycleLimit));
    spec.islands[0].actions = vec![RunPisa {
        steps: MAX_TRACE_CYCLES as u64,
    }];
    let run = record(&spec, RoundRobin).unwrap();
    assert_eq!(run.metrics.backward, MAX_TRACE_CYCLES);
    assert_eq!(run.reversed, run.initial);
}

#[test]
fn initial_pc_and_physical_ring_changes_are_not_timing_deltas() {
    let mut first = image("ADDI r1, 0\nHALT");
    let other = image("HALT");
    first.islands[0].initial_pc = 1;
    assert_eq!(
        compare_images(&first, &other, RoundRobin)
            .unwrap()
            .first
            .unwrap()
            .cycle,
        0
    );
    let mut spec = cases::burst();
    spec.islands[1].actions.pop();
    let run = record(&spec, Priority).unwrap();
    assert_eq!(
        run.terminal.channels[&LINK].words().collect::<Vec<_>>(),
        [17]
    );
    assert_eq!(run.reversed, run.initial);
    let diff = compare_images(&spec, &cases::burst(), Priority).unwrap();
    assert_eq!(diff.terminal.channels, [LINK].into());
    assert_eq!(diff.terminal.registers, [(B, 4)].into());
    assert!(!diff.equivalent());
}
