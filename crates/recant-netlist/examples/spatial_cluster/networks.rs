use recant_mir::spatial::{ChannelOp::*, LinkKind::*, *};
use recant_mir::target::TargetArch;

pub type Case = (&'static str, SpatialProgram, SpatialState);

fn network(
    name: &'static str,
    capacity: usize,
    links: &[(u32, u32, LinkKind, u16)],
    traces: Vec<Vec<ChannelOp>>,
) -> Case {
    let mut p = SpatialProgram::default();
    for (i, ops) in traces.into_iter().enumerate() {
        let region = RegionId(i as u32);
        p.topology.regions.push(RegionSpec {
            id: region,
            name: format!("island_{i}"),
            arch: TargetArch::Adiabatic2Lal,
            clock_period_ps: 1000 + i as u64 * 250,
            local_words: 3,
        });
        p.regions.push(RegionProgram {
            region,
            allows_horizon: ops.iter().any(|op| matches!(op, Commit { .. })),
            ops,
        });
    }
    for (i, &(src, dst, link, word_bits)) in links.iter().enumerate() {
        p.topology.channels.push(ChannelSpec {
            id: ChannelId(i as u32),
            name: format!("channel_{i}"),
            word_bits,
            capacity,
            src: RegionId(src),
            dst: RegionId(dst),
            link,
        });
    }
    let mut initial = SpatialState::zeroed(&p.topology).unwrap();
    initial.registers.get_mut(&RegionId(0)).unwrap()[..2]
        .copy_from_slice(&[0x8000_00fd, 0xfedc_ba98]);
    (name, p, initial)
}

pub fn cases(capacity: usize) -> Vec<Case> {
    let send = |id, reg| Send {
        channel: ChannelId(id),
        reg,
    };
    let recv = |id, reg| Recv {
        channel: ChannelId(id),
        reg,
    };
    let add = |reg, imm| AddImm { reg, imm };
    let xor = |dst, src| XorReg { dst, src };
    let rot = |reg, bits| RotlImm { reg, bits };
    let mut cases = vec![
        network(
            "linear",
            capacity,
            &[(0, 1, SyncWire, 32)],
            vec![
                vec![
                    add(0, 0x7fff_ff0b),
                    xor(1, 0),
                    rot(1, 39),
                    SwapReg { a: 0, b: 1 },
                    send(0, 0),
                ],
                vec![recv(0, 2), add(2, 0xffff_fffc), rot(2, 31)],
            ],
        ),
        network(
            "diamond",
            capacity,
            &[
                (0, 1, HybridBond, 32),
                (0, 2, SerDes, 32),
                (1, 2, SyncWire, 32),
            ],
            vec![
                vec![send(0, 0), send(1, 1)],
                vec![recv(0, 1), xor(2, 1), send(2, 2)],
                vec![recv(1, 1), recv(2, 0), xor(0, 1)],
            ],
        ),
        network(
            "heterogeneous",
            capacity,
            &[
                (0, 1, SyncWire, 32),
                (0, 2, HybridBond, 32),
                (1, 3, SerDes, 32),
                (2, 3, OpticalWdm, 32),
            ],
            vec![
                vec![send(0, 1), send(1, 0)],
                vec![recv(0, 0), rot(0, 13), send(2, 0)],
                vec![recv(1, 2), add(2, 17), send(3, 2)],
                vec![recv(3, 0), recv(2, 1), xor(0, 1)],
            ],
        ),
        network(
            "commit",
            capacity,
            &[(0, 1, OpticalWdm, 32)],
            vec![
                vec![send(0, 1), send(0, 0)],
                vec![
                    Commit {
                        channel: ChannelId(0),
                    },
                    recv(0, 1),
                    rot(1, 17),
                ],
            ],
        ),
    ];
    for (name, bits) in [("u8", 8), ("u16", 16)] {
        let mut case = network(
            name,
            capacity,
            &[(0, 1, SerDes, bits)],
            vec![
                vec![send(0, 0), send(0, 1), send(0, 2)],
                vec![
                    rot(0, 1),
                    rot(0, 5),
                    recv(0, 2),
                    recv(0, 0),
                    recv(0, 1),
                    add(0, 1),
                ],
            ],
        );
        case.2
            .registers
            .insert(RegionId(0), vec![1, (1 << bits) - 1, 0x55]);
        cases.push(case);
    }
    cases
}
