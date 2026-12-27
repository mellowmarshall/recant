use recant_core_model::spatial_cluster::*;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Trap;

use IslandOp::*;
use SchedulePolicy::*;
use SpatialError::*;

fn pair() -> SpatialCoreTopology {
    let [mut t, ..] = canonical_clusters(false);
    t.islands[0].program = vec![Send {
        channel: 10,
        reg: 1,
    }];
    t.islands[0].initial_regs[1] = 255;
    t.islands[1].program = vec![Recv {
        channel: 10,
        reg: 2,
    }];
    t.bridges[0].word_bits = 8;
    t
}

fn invalid(change: impl FnOnce(&mut SpatialCoreTopology), expected: SpatialError) {
    let mut t = pair();
    change(&mut t);
    assert_eq!(t.validate().unwrap_err(), expected);
    assert_eq!(exec_forward(&t, RoundRobin, 100).unwrap_err(), expected);
}

#[test]
fn malformed_declarations_and_foreign_actions_fail_closed() {
    invalid(|t| t.islands.clear(), EmptyTopology);
    invalid(|t| t.islands[1].id = 0, DuplicateIsland(0));
    invalid(
        |t| t.islands[1].name = "core-0".into(),
        InvalidName("core-0".into()),
    );
    invalid(
        |t| t.bridges.push(t.bridges[0].clone()),
        DuplicateBridge(10),
    );
    invalid(
        |t| {
            t.bridges.push(t.bridges[0].clone());
            t.bridges[1].id = 11;
        },
        InvalidName("path-0-1".into()),
    );
    invalid(|t| t.bridges[0].src = 2, UnknownIsland(2));
    invalid(|t| t.bridges[0].dst = 2, UnknownIsland(2));
    invalid(|t| t.bridges[0].src = 1, SelfLoop(10));
    invalid(|t| t.bridges[0].capacity = 0, ZeroCapacity(10));
    invalid(|t| t.islands[1].phase_offset_ticks = 8, InvalidPhase(1));
    invalid(|t| t.bridges[0].id = 42, UnknownChannel(10));
    for w in [0, 33] {
        invalid(|t| t.bridges[0].word_bits = w, InvalidWidth(10));
    }
    for reg in [0, 32, usize::MAX] {
        invalid(
            |t| t.islands[0].program[0] = Send { channel: 10, reg },
            InvalidRegister(0, reg),
        );
        invalid(
            |t| t.islands[1].program[0] = Recv { channel: 10, reg },
            InvalidRegister(1, reg),
        );
    }
    invalid(|t| t.islands[0].initial_regs[0] = 1, InvalidRegister(0, 0));
    invalid(
        |t| {
            t.islands[1].program[0] = Send {
                channel: 10,
                reg: 1,
            }
        },
        WrongEndpoint(1, 10),
    );
    invalid(
        |t| {
            t.islands[0].program[0] = Recv {
                channel: 10,
                reg: 1,
            }
        },
        WrongEndpoint(0, 10),
    );
    invalid(
        |t| t.islands[0].program[0] = Commit { channel: 10 },
        WrongEndpoint(0, 10),
    );
    invalid(
        |t| t.islands[1].program[0] = Commit { channel: 10 },
        HorizonRequired(10),
    );
    let d = Reg::new(1).unwrap();
    for instructions in [
        vec![],
        vec![Instr::Halt, Instr::Neg { d }],
        vec![Instr::Burn { d }],
        vec![Instr::Illegal],
    ] {
        invalid(
            |t| t.islands[0].program.push(RunPipeline { instructions }),
            InvalidSegment(0),
        );
    }
}

#[test]
fn commitment_consumes_once_and_refuses_every_inverse() {
    let mut t = pair();
    t.islands[1].allows_horizon = true;
    t.islands[1].program[0] = Commit { channel: 10 };
    for policy in SchedulePolicy::ALL {
        let f = exec_forward(&t, policy, 100).unwrap();
        assert_eq!(f.bridges()[&10].committed, [255]);
        assert_eq!(f.bridges()[&10].remaining(), 0);
        assert_eq!(f.islands()[0].machine().regs[1], 0);
        for b in SchedulePolicy::ALL {
            assert_eq!(exec_backward(&f, b).unwrap_err(), IrreversibleCommit(10));
        }
    }
    assert_eq!(
        ClusterReport::for_leg(&t, 100, true).unwrap_err(),
        IrreversibleCommit(10)
    );
}

#[test]
fn data_and_segment_errors_are_typed() {
    let fail = |t: &SpatialCoreTopology| exec_forward(t, RoundRobin, 100).unwrap_err();
    let mut t = pair();
    t.islands[1].initial_regs[2] = 5;
    assert_eq!(fail(&t), NonZeroTarget(1, 2));
    t.islands[1].initial_regs[2] = 0;
    t.islands[0].initial_regs[1] = 256;
    assert_eq!(fail(&t), WordTooWide(10, 256));
    t.islands[0].initial_regs[1] = u32::MAX;
    t.bridges[0].word_bits = 32;
    t.islands[0].phase_offset_ticks = 7;
    assert_eq!(
        verify_schedule_invariance(&t, 100)
            .unwrap()
            .forward
            .bridges()[&10]
            .received,
        [u32::MAX]
    );
    let d = Reg::new(1).unwrap();
    t.islands[0].program.insert(
        0,
        RunPipeline {
            instructions: vec![Instr::Park { d }],
        },
    );
    assert_eq!(fail(&t), ParkedRegister(0, 1));
    t.islands[0].program[0] = RunPipeline {
        instructions: vec![Instr::Exch { d, a: d }],
    };
    assert_eq!(fail(&t), SpatialError::Trap(0, Trap::TAlias));
    t.islands[0].program[0] = RunPipeline {
        instructions: vec![Instr::Bnz { s: d, off: 1 }],
    };
    assert_eq!(fail(&t), InvalidSegment(0));
    t.islands[0].program.clear();
    assert_eq!(fail(&t), Deadlock);
    let mut t = pair();
    t.islands[1].program.clear();
    assert_eq!(fail(&t), ResidualWords(10));
}

#[test]
fn multiple_live_words_reverse_at_the_opposite_ends() {
    for capacity in [1, 2, usize::MAX] {
        let mut t = pair();
        t.bridges[0].capacity = capacity;
        for reg in [3, 4] {
            t.islands[0].program.push(Send { channel: 10, reg });
            t.islands[1].program.push(Recv { channel: 10, reg });
            t.islands[1].initial_regs[reg] = 0;
        }
        let result = verify_schedule_invariance(&t, 100).unwrap();
        let f = &result.forward;
        let b = &result.backward;
        assert_eq!(f.bridges()[&10].received, [255, 17, 0]);
        assert_eq!(b.bridges()[&10].received, [0, 17, 255]);
        assert_eq!(f.islands()[0].waits(), if capacity == 1 { 2 } else { 0 });
        assert_eq!(f.islands()[1].waits(), if capacity == 1 { 3 } else { 1 });
        assert_eq!(f.cycles(), if capacity == 1 { 10 } else { 5 });
        t.islands.reverse();
        let f = exec_forward(&t, RoundRobin, 100).unwrap();
        let b = exec_backward(&f, HighestChannelFirst).unwrap();
        if capacity > 1 {
            assert_eq!(&b.order()[..2], [(1, 2), (1, 1)]);
        }
        assert_eq!(b.bridges()[&10].received, [0, 17, 255]);
    }
}

#[test]
fn balanced_credit_and_token_cycles_deadlock() {
    let mut t = pair();
    t.bridges.push(BridgeSpec {
        id: 71,
        name: "return".into(),
        src: 1,
        dst: 0,
        ..t.bridges[0].clone()
    });
    t.islands[0].program.insert(
        0,
        Recv {
            channel: 71,
            reg: 4,
        },
    );
    t.islands[1].program.push(Send {
        channel: 71,
        reg: 2,
    });
    for p in SchedulePolicy::ALL {
        assert_eq!(exec_forward(&t, p, 10).unwrap_err(), Deadlock);
    }
    t.islands[0].program.reverse();
    verify_schedule_invariance(&t, 10).unwrap();
    t.islands[1].program.reverse();
    let high = exec_forward(&t, HighestChannelFirst, 10).unwrap();
    assert_eq!(high.order()[0], (1, 0));
    for i in &mut t.islands {
        i.program.insert(1, i.program[0].clone());
        i.program.push(i.program[2].clone());
    }
    for p in SchedulePolicy::ALL {
        assert_eq!(exec_forward(&t, p, 10).unwrap_err(), Deadlock);
    }
}

#[test]
fn ready_set_priorities_are_observable() {
    let mut t = pair();
    t.bridges[0].capacity = 2;
    t.islands[0].program.push(Send {
        channel: 10,
        reg: 3,
    });
    t.islands[1].program.push(Recv {
        channel: 10,
        reg: 4,
    });
    let order = |p| exec_forward(&t, p, 10).unwrap().order().to_vec();
    assert_eq!(order(ConsumerFirst), [(0, 0), (1, 0), (0, 1), (1, 1)]);
    assert_eq!(order(HighestChannelFirst), [(0, 0), (0, 1), (1, 0), (1, 1)]);
    let [_, _, t] = canonical_clusters(false);
    let order = |p| {
        exec_forward(&t, p, 100)
            .unwrap()
            .order()
            .iter()
            .map(|x| x.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(&order(RoundRobin)[..4], [0, 1, 2, 3]);
    assert_eq!(&order(ReverseRoundRobin)[..4], [3, 2, 1, 0]);
    assert_eq!(&order(HighestChannelFirst)[..3], [0, 0, 0]);
    assert_eq!(&order(ConsumerFirst)[..4], [0, 1, 2, 3]);
}
