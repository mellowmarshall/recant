use recant_mir::spatial::{ChannelOp::*, LinkKind::*, *};
use recant_mir::target::TargetArch::{self, *};

pub const A: RegionId = RegionId(17);
pub const B: RegionId = RegionId(2);
const C: RegionId = RegionId(93);
const D: RegionId = RegionId(0);
pub const AB: ChannelId = ChannelId(70);

fn region(id: RegionId, label: &str, arch: TargetArch, period: u64, words: usize) -> RegionSpec {
    RegionSpec {
        id,
        name: label.into(),
        arch,
        clock_period_ps: period,
        local_words: words,
    }
}

pub fn channel(id: ChannelId, src: RegionId, dst: RegionId, link: LinkKind) -> ChannelSpec {
    ChannelSpec {
        id,
        name: format!("stream-{}", id.0),
        src,
        dst,
        capacity: 1,
        word_bits: 32,
        link,
    }
}

fn trace(region: RegionId, ops: Vec<ChannelOp>) -> RegionProgram {
    RegionProgram {
        region,
        allows_horizon: false,
        ops,
    }
}

pub fn send(channel: ChannelId, reg: usize) -> ChannelOp {
    Send { channel, reg }
}

pub fn recv(channel: ChannelId, reg: usize) -> ChannelOp {
    Recv { channel, reg }
}

pub fn linear(capacity: usize, count: usize) -> SpatialProgram {
    let mut ch = channel(AB, A, B, SyncWire);
    ch.capacity = capacity;
    SpatialProgram {
        topology: SpatialTopology {
            regions: vec![
                region(B, "sink", NativeHost, 7, count),
                region(A, "source", Adiabatic2Lal, 3, count),
            ],
            channels: vec![ch],
        },
        regions: vec![
            trace(A, (0..count).map(|i| send(AB, i)).collect()),
            trace(B, (0..count).map(|i| recv(AB, i)).collect()),
        ],
    }
}

fn islands(words: usize) -> Vec<RegionSpec> {
    vec![
        region(C, "rtwo", PisaT, 107, words),
        region(B, "s2lal", TargetArch::parse("s2lal").unwrap(), 103, words),
        region(D, "optical", OpticalMzi, 109, words),
        region(A, "2lal", Adiabatic2Lal, 101, words),
    ]
}

pub fn diamond() -> SpatialProgram {
    let (ac, bd, cd) = (ChannelId(97), ChannelId(0), ChannelId(8));
    SpatialProgram {
        topology: SpatialTopology {
            regions: islands(2),
            channels: vec![
                channel(ac, A, C, HybridBond),
                channel(cd, C, D, OpticalWdm),
                channel(AB, A, B, SyncWire),
                channel(bd, B, D, SerDes),
            ],
        },
        regions: vec![
            trace(A, vec![send(AB, 0), send(ac, 1)]),
            trace(
                B,
                vec![recv(AB, 0), AddImm { reg: 0, imm: 19 }, send(bd, 0)],
            ),
            trace(
                C,
                vec![recv(ac, 1), RotlImm { reg: 1, bits: 31 }, send(cd, 1)],
            ),
            trace(D, vec![recv(cd, 1), recv(bd, 0), XorReg { dst: 0, src: 1 }]),
        ],
    }
}

pub fn pipeline() -> SpatialProgram {
    let (bc, cd, side) = (ChannelId(u32::MAX), ChannelId(0), ChannelId(9));
    let mut p = SpatialProgram {
        topology: SpatialTopology {
            regions: islands(4),
            channels: vec![
                channel(side, A, B, HybridBond),
                channel(bc, B, C, SerDes),
                channel(AB, A, B, SyncWire),
                channel(cd, C, D, OpticalWdm),
            ],
        },
        regions: [A, B, C, D].map(|id| trace(id, vec![])).into(),
    };
    for (i, ch) in p.topology.channels.iter_mut().enumerate() {
        ch.capacity = i + 1;
    }
    p.topology.channels[1].word_bits = 64;
    for (i, bits) in [0, 32, 1, 31].into_iter().enumerate() {
        let first = if i % 2 == 0 { AB } else { side };
        p.regions[0]
            .ops
            .extend([AddImm { reg: i, imm: 2 }, send(first, i)]);
        p.regions[1]
            .ops
            .extend([recv(first, 0), RotlImm { reg: 0, bits }, send(bc, 0)]);
        p.regions[2]
            .ops
            .extend([recv(bc, 0), SwapReg { a: 0, b: 1 }, send(cd, 1)]);
        p.regions[3].ops.push(recv(cd, i));
    }
    p
}

pub fn horizon() -> SpatialProgram {
    let mut p = linear(2, 4);
    let sink = &mut p.regions[1];
    sink.allows_horizon = true;
    sink.ops[0] = Commit { channel: AB };
    sink.ops[2] = Commit { channel: AB };
    p
}

pub fn initial(p: &SpatialProgram) -> SpatialState {
    let mut state = SpatialState::zeroed(&p.topology).unwrap();
    let values = [u32::MAX, 0xc002_0003, 0x8000_0001, 0x7654_3210, 0];
    for (i, reg) in state.registers.get_mut(&A).unwrap().iter_mut().enumerate() {
        *reg = values.get(i).copied().unwrap_or(0x1020_3040 + i as u32);
    }
    state
}

pub fn suite() -> [(&'static str, SpatialProgram); 4] {
    [
        ("linear", linear(3, 13)),
        ("diamond", diamond()),
        ("pipeline", pipeline()),
        ("horizon", horizon()),
    ]
}
