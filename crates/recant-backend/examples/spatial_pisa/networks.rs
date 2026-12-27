use recant_mir::spatial::ChannelOp::*;
use recant_mir::spatial::*;
use recant_mir::target::TargetArch::*;

pub const A: RegionId = RegionId(41);
pub const B: RegionId = RegionId(7);
pub const C: RegionId = RegionId(23);
pub const D: RegionId = RegionId(99);
pub const AB: ChannelId = ChannelId(81);
pub const AC: ChannelId = ChannelId(13);
pub const BD: ChannelId = ChannelId(59);
pub const CD: ChannelId = ChannelId(28);

pub struct Case {
    pub name: String,
    pub program: SpatialProgram,
    pub initial: SpatialState,
}

fn network(stages: usize, words: usize) -> SpatialProgram {
    let mut p = SpatialProgram::default();
    for (id, name, arch, clock_period_ps) in [
        (A, "2lal", Adiabatic2Lal, 101),
        (B, "s2lal", Adiabatic2Lal, 307),
        (C, "rtwo", PisaT, 109),
        (D, "optical", OpticalMzi, 53),
    ]
    .into_iter()
    .take(stages)
    {
        p.topology.regions.push(RegionSpec {
            id,
            name: name.into(),
            arch,
            clock_period_ps,
            local_words: words,
        });
        p.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: vec![],
        });
    }
    p
}

pub fn link(id: ChannelId, src: RegionId, dst: RegionId, link: LinkKind) -> ChannelSpec {
    ChannelSpec {
        id,
        name: format!("fifo{}", id.0),
        word_bits: 32,
        capacity: 2,
        src,
        dst,
        link,
    }
}

fn case(name: &str, program: SpatialProgram, input: &[u32]) -> Case {
    let mut initial = SpatialState::zeroed(&program.topology).unwrap();
    initial
        .registers
        .get_mut(&A)
        .unwrap()
        .copy_from_slice(input);
    Case {
        name: name.into(),
        program,
        initial,
    }
}

pub fn pair(capacity: usize, bits: u16, input: &[u32]) -> Case {
    let mut p = network(2, input.len());
    let mut ch = link(AB, A, B, LinkKind::SyncWire);
    ch.capacity = capacity;
    ch.word_bits = bits;
    p.topology.channels.push(ch);
    for reg in 0..input.len() {
        p.regions[0].ops.push(Send { channel: AB, reg });
        p.regions[1].ops.push(Recv { channel: AB, reg });
    }
    case("linear", p, input)
}

fn diamond() -> Case {
    let mut p = network(4, 2);
    p.topology.channels = vec![
        link(AB, A, B, LinkKind::SyncWire),
        link(AC, A, C, LinkKind::HybridBond),
        link(BD, B, D, LinkKind::SerDes),
        link(CD, C, D, LinkKind::OpticalWdm),
    ];
    p.regions[0].ops = vec![
        Send {
            channel: AB,
            reg: 0,
        },
        Send {
            channel: AC,
            reg: 1,
        },
    ];
    p.regions[1].ops = vec![
        Recv {
            channel: AB,
            reg: 0,
        },
        AddImm {
            reg: 0,
            imm: 0x8000_0001,
        },
        Send {
            channel: BD,
            reg: 0,
        },
    ];
    p.regions[2].ops = vec![
        Recv {
            channel: AC,
            reg: 0,
        },
        RotlImm { reg: 0, bits: 31 },
        Send {
            channel: CD,
            reg: 0,
        },
    ];
    p.regions[3].ops = vec![
        Recv {
            channel: CD,
            reg: 0,
        },
        Recv {
            channel: BD,
            reg: 1,
        },
        XorReg { dst: 0, src: 1 },
    ];
    case("diamond", p, &[u32::MAX, 0xdead_beef])
}

fn pipeline(kind: LinkKind) -> Case {
    let mut p = network(4, 5);
    let bc = ChannelId(51);
    p.topology.channels = vec![
        link(AB, A, B, kind),
        link(bc, B, C, kind),
        link(CD, C, D, kind),
    ];
    for reg in 0..5 {
        p.regions[0]
            .ops
            .extend([AddImm { reg, imm: 1 }, Send { channel: AB, reg }]);
        p.regions[1].ops.extend([
            Recv {
                channel: AB,
                reg: 0,
            },
            RotlImm { reg: 0, bits: 3 },
            Send {
                channel: bc,
                reg: 0,
            },
        ]);
        p.regions[2].ops.extend([
            Recv {
                channel: bc,
                reg: 1,
            },
            SwapReg { a: 0, b: 1 },
            Send {
                channel: CD,
                reg: 0,
            },
        ]);
        p.regions[3].ops.push(Recv { channel: CD, reg });
    }
    case(
        &format!("pipeline-{}", kind.name()),
        p,
        &[u32::MAX, 4, 1 << 31, 7, 9],
    )
}

pub fn suite() -> Vec<Case> {
    let mut cases = vec![pair(2, 32, &[1 << 31, 0]), diamond()];
    cases.extend(LinkKind::ALL.map(pipeline));
    for capacity in 1..=4 {
        let mut wrap = pair(capacity, 32, &[8, 0, 9, 2, 3, 11, 1, 7, 6, 4, 5]);
        wrap.name = format!("wrap-{capacity}");
        cases.push(wrap);
    }
    let mut narrow = pair(2, 7, &[0, 127, 1]);
    narrow.name = "narrow".into();
    cases.push(narrow);
    let mut resident = pair(4, 8, &[55, 89]);
    resident.name = "resident".into();
    resident
        .initial
        .channels
        .get_mut(&AB)
        .unwrap()
        .extend([3, 0, 21]);
    cases.push(resident);
    let mut commit = pair(2, 32, &[47, 59, 0, u32::MAX]);
    commit.name = "commit".into();
    commit.program.regions[1].allows_horizon = true;
    commit.program.regions[1].ops = vec![
        Commit { channel: AB },
        Recv {
            channel: AB,
            reg: 1,
        },
        Commit { channel: AB },
        Commit { channel: AB },
    ];
    cases.push(commit);
    cases
}
