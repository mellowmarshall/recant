use recant_mir::spatial::{
    ChannelId,
    ChannelOp::{self, *},
    ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec, SpatialProgram,
};
use recant_mir::target::TargetArch;

fn network(
    stages: Vec<(usize, Vec<ChannelOp>)>,
    links: &[(u32, u32)],
    capacity: usize,
    word_bits: u16,
) -> SpatialProgram {
    let mut p = SpatialProgram::default();
    for (i, (local_words, ops)) in stages.into_iter().enumerate() {
        let region = RegionId(i as u32);
        p.topology.regions.push(RegionSpec {
            id: region,
            name: format!("stage{i}"),
            arch: TargetArch::ALL[i],
            clock_period_ps: 100 + i as u64,
            local_words,
        });
        p.regions.push(RegionProgram {
            region,
            allows_horizon: ops.iter().any(|op| matches!(op, Commit { .. })),
            ops,
        });
    }
    for (i, &(src, dst)) in links.iter().enumerate() {
        p.topology.channels.push(ChannelSpec {
            id: ChannelId(i as u32),
            name: format!("link{i}"),
            word_bits,
            capacity,
            src: RegionId(src),
            dst: RegionId(dst),
            link: LinkKind::ALL[i],
        });
    }
    p
}

fn send(id: u32, reg: usize) -> ChannelOp {
    Send {
        channel: ChannelId(id),
        reg,
    }
}

fn recv(id: u32, reg: usize) -> ChannelOp {
    Recv {
        channel: ChannelId(id),
        reg,
    }
}

pub fn linear() -> SpatialProgram {
    let producer = vec![
        AddImm { reg: 0, imm: 9 },
        XorReg { dst: 0, src: 1 },
        RotlImm { reg: 0, bits: 37 },
        SwapReg { a: 0, b: 1 },
        send(0, 1),
    ];
    let consumer = vec![
        RotlImm { reg: 1, bits: 64 },
        recv(0, 0),
        XorReg { dst: 1, src: 0 },
    ];
    network(vec![(2, producer), (2, consumer)], &[(0, 1)], 2, 32)
}

pub fn diamond() -> SpatialProgram {
    let left = vec![recv(0, 0), AddImm { reg: 0, imm: 7 }, send(2, 0)];
    let right = vec![recv(1, 0), RotlImm { reg: 0, bits: 17 }, send(3, 0)];
    let join = vec![recv(2, 0), recv(3, 1), XorReg { dst: 0, src: 1 }];
    network(
        vec![
            (2, vec![send(0, 0), send(1, 1)]),
            (1, left),
            (1, right),
            (2, join),
        ],
        &[(0, 1), (0, 2), (1, 3), (2, 3)],
        1,
        32,
    )
}

/// The fourth link returns the result to the cleared source register.
pub fn pipeline() -> SpatialProgram {
    network(
        vec![
            (1, vec![send(0, 0), recv(3, 0)]),
            (1, vec![recv(0, 0), AddImm { reg: 0, imm: 1 }, send(1, 0)]),
            (2, vec![recv(1, 0), XorReg { dst: 0, src: 1 }, send(2, 0)]),
            (
                1,
                vec![recv(2, 0), RotlImm { reg: 0, bits: 31 }, send(3, 0)],
            ),
        ],
        &[(0, 1), (1, 2), (2, 3), (3, 0)],
        3,
        64,
    )
}

/// Nine distinct inputs cross the wrap point at least twice even at N=4.
pub fn burst(capacity: usize, width: u16) -> SpatialProgram {
    let producer = (0..9).map(|i| send(0, i)).collect();
    let consumer = (0..9).map(|i| recv(0, i)).collect();
    network(
        vec![(9, producer), (9, consumer)],
        &[(0, 1)],
        capacity,
        width,
    )
}

pub fn horizon() -> SpatialProgram {
    let commits = vec![
        Commit {
            channel: ChannelId(0)
        };
        3
    ];
    network(
        vec![(3, vec![send(0, 0), send(0, 1), send(0, 2)]), (1, commits)],
        &[(0, 1), (0, 1)],
        2,
        32,
    )
}

pub fn mutants() -> Vec<(&'static str, SpatialProgram, SpatialProgram)> {
    let mut pairs = Vec::new();
    let mut change = |name, original: SpatialProgram, edit: fn(&mut SpatialProgram)| {
        let mut mutant = original.clone();
        edit(&mut mutant);
        pairs.push((name, original, mutant));
    };
    change("wrong_add", linear(), |p| {
        p.regions[0].ops[0] = AddImm { reg: 0, imm: 10 };
    });
    change("dropped_xor", linear(), |p| {
        p.regions[0].ops.remove(1);
    });
    change("wrong_rotation", linear(), |p| {
        p.regions[0].ops[2] = RotlImm { reg: 0, bits: 36 };
    });
    change("missing_swap", linear(), |p| {
        p.regions[0].ops.remove(3);
    });
    change("crossed_routes", diamond(), |p| {
        p.regions[0].ops = vec![send(1, 0), send(0, 1)];
    });
    change("swapped_join", diamond(), |p| {
        p.regions[3].ops[0] = recv(2, 1);
        p.regions[3].ops[1] = recv(3, 0);
    });
    change("wrap_destination", burst(3, 32), |p| {
        p.regions[1].ops.swap(2, 3);
    });
    change("commit_order", horizon(), |p| {
        p.regions[0].ops.swap(0, 2);
    });
    change("commit_channel", horizon(), |p| {
        p.regions[0].ops = vec![send(1, 0), send(1, 1), send(1, 2)];
        p.regions[1].ops.fill(Commit {
            channel: ChannelId(1),
        });
    });
    change("short_receipt", horizon(), |p| {
        p.regions[1].ops[2] = recv(0, 0);
    });
    change("narrow_payload", burst(2, 16), |p| {
        p.topology.channels[0].word_bits = 8;
    });
    change("dirty_target", linear(), |p| {
        p.regions[1].ops.insert(1, AddImm { reg: 0, imm: 1 });
    });
    pairs
}
