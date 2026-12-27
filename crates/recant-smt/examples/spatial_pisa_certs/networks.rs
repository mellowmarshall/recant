use recant_mir::spatial::{
    ChannelId,
    ChannelOp::{self, *},
    ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec, SchedulePolicy, SpatialProgram,
    SpatialState,
};
use recant_mir::target::TargetArch;
use recant_smt::spatial_pisa::Mutant::{self, *};

pub struct Case {
    pub name: &'static str,
    pub program: SpatialProgram,
    pub initial: SpatialState,
    pub policy: SchedulePolicy,
    pub faults: &'static [Mutant],
}

fn network(stages: Vec<Vec<ChannelOp>>, edges: &[(u32, u32)], words: usize) -> SpatialProgram {
    let mut p = SpatialProgram::default();
    let id = |i| RegionId(20 - 3 * i);
    for (i, ops) in stages.into_iter().enumerate() {
        let region = id(i as u32);
        p.topology.regions.push(RegionSpec {
            id: region,
            name: format!("stage{i}"),
            arch: TargetArch::PisaT,
            clock_period_ps: 100 + i as u64 * 50,
            local_words: words,
        });
        p.regions.push(RegionProgram {
            region,
            allows_horizon: ops.iter().any(|op| matches!(op, Commit { .. })),
            ops,
        });
    }
    for (i, &(src, dst)) in edges.iter().enumerate() {
        p.topology.channels.push(ChannelSpec {
            id: ChannelId(i as u32),
            name: format!("link{i}"),
            src: id(src),
            dst: id(dst),
            link: LinkKind::ALL[i],
            capacity: i + 1,
            word_bits: 32,
        });
    }
    p
}

fn send(channel: u32, reg: usize) -> ChannelOp {
    Send {
        channel: ChannelId(channel),
        reg,
    }
}

fn recv(channel: u32, reg: usize) -> ChannelOp {
    Recv {
        channel: ChannelId(channel),
        reg,
    }
}

pub fn linear() -> SpatialProgram {
    network(
        vec![
            vec![
                AddImm {
                    reg: 0,
                    imm: 0x8123_4567,
                },
                XorReg { dst: 0, src: 1 },
                RotlImm { reg: 0, bits: 37 },
                SwapReg { a: 0, b: 1 },
                send(0, 1),
            ],
            vec![
                recv(0, 0),
                AddImm {
                    reg: 0,
                    imm: u32::MAX,
                },
                XorReg { dst: 1, src: 0 },
            ],
        ],
        &[(0, 1)],
        3,
    )
}

fn diamond() -> SpatialProgram {
    network(
        vec![
            vec![send(0, 0), send(1, 1)],
            vec![recv(0, 0), AddImm { reg: 0, imm: 7 }, send(2, 0)],
            vec![recv(1, 0), recv(2, 1), XorReg { dst: 0, src: 1 }],
        ],
        &[(0, 1), (0, 2), (1, 2)],
        2,
    )
}

fn pipeline() -> SpatialProgram {
    network(
        vec![
            vec![send(0, 0), send(3, 1)],
            vec![recv(0, 0), AddImm { reg: 0, imm: 19 }, send(1, 0)],
            vec![recv(1, 0), RotlImm { reg: 0, bits: 31 }, send(2, 0)],
            vec![recv(2, 0), recv(3, 1), XorReg { dst: 1, src: 0 }],
        ],
        &[(0, 1), (1, 2), (2, 3), (0, 3)],
        2,
    )
}

pub fn burst(capacity: usize, width: u16) -> SpatialProgram {
    let mut p = network(
        vec![
            (0..9).map(|i| send(0, i)).collect(),
            (0..9).map(|i| recv(0, i)).collect(),
        ],
        &[(0, 1)],
        9,
    );
    let ch = &mut p.topology.channels[0];
    ch.capacity = capacity;
    ch.word_bits = width;
    p
}

pub fn commit() -> SpatialProgram {
    let mut p = burst(2, 32);
    p.regions[1].allows_horizon = true;
    p.regions[1].ops[1..].fill(Commit {
        channel: ChannelId(0),
    });
    p
}

pub fn cases() -> Result<Vec<Case>, String> {
    use SchedulePolicy::*;
    let mut cases = Vec::new();
    let mut add = |name, program: SpatialProgram, policy, resident, faults: &'static [Mutant]| {
        let mut initial = SpatialState::zeroed(&program.topology).unwrap();
        initial
            .channels
            .get_mut(&ChannelId(0))
            .unwrap()
            .extend(0..resident);
        cases.push(Case {
            name,
            program,
            initial,
            policy,
            faults,
        });
    };
    add(
        "linear",
        linear(),
        RoundRobin,
        0,
        &[Subtract, RotateRight, DirtyScratch, BackwardSubtract],
    );
    add("diamond", diamond(), ProducerFirst, 0, &[CrossChannels]);
    add("four_fabrics", pipeline(), ClockDriven, 0, &[]);
    add("ring_1", burst(1, 32), ConsumerFirst, 0, &[DirtySlot]);
    add("ring_2", burst(2, 32), ProducerFirst, 0, &[SwapSlots]);
    add("ring_3", burst(3, 32), ProducerFirst, 0, &[SkipWrap]);
    add("ring_4", burst(4, 32), RoundRobin, 0, &[]);
    add("u8", burst(3, 8), ClockDriven, 0, &[DropWidth]);
    add("u16", burst(2, 16), ConsumerFirst, 0, &[DropWidth]);
    add("resident", burst(4, 32), ProducerFirst, 3, &[SwapSlots]);
    add("full_u8", burst(3, 8), RoundRobin, 3, &[DropWidth]);
    add(
        "inverse_u16",
        burst(4, 16).invert().map_err(|e| e.to_string())?,
        ClockDriven,
        2,
        &[],
    );
    add(
        "commit",
        commit(),
        ProducerFirst,
        1,
        &[SwapReceipts, BypassCommit],
    );
    Ok(cases)
}
