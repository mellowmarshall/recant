use recant_emu::asm::assemble;
use recant_emu::profile::ProcSpan;
use recant_emu::spatial_cluster as emu;
use recant_mir::spatial::*;
use recant_mir::target::TargetArch;

fn program(
    names: [&str; 4],
    channels: Vec<ChannelSpec>,
    traces: [Vec<ChannelOp>; 4],
) -> SpatialProgram {
    let ids = [RegionId(41), RegionId(7), RegionId(19), RegionId(83)];
    let regions = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| RegionSpec {
            id: ids[i],
            name: name.into(),
            arch: TargetArch::ALL[i],
            clock_period_ps: [40, 65, 20, 80][i],
            local_words: 4,
        })
        .collect();
    let traces = ids
        .into_iter()
        .zip(traces)
        .map(|(region, ops)| RegionProgram {
            region,
            allows_horizon: ops.iter().any(|op| matches!(op, ChannelOp::Commit { .. })),
            ops,
        })
        .collect();
    SpatialProgram {
        topology: SpatialTopology { regions, channels },
        regions: traces,
    }
}

fn link(id: u32, name: &str, src: u32, dst: u32, link: LinkKind) -> ChannelSpec {
    ChannelSpec {
        id: ChannelId(id),
        name: name.into(),
        src: RegionId(src),
        dst: RegionId(dst),
        word_bits: 32,
        capacity: 1,
        link,
    }
}

fn send(id: u32, reg: usize) -> ChannelOp {
    ChannelOp::Send {
        channel: ChannelId(id),
        reg,
    }
}

fn recv(id: u32, reg: usize) -> ChannelOp {
    ChannelOp::Recv {
        channel: ChannelId(id),
        reg,
    }
}

pub fn pipeline(commit: bool) -> SpatialProgram {
    use ChannelOp::*;
    let sink = |reg| {
        if commit {
            Commit {
                channel: ChannelId(17),
            }
        } else {
            recv(17, reg)
        }
    };
    program(
        ["Source", "Bias", "Rotate", "Sink"],
        vec![
            link(91, "samples", 41, 7, LinkKind::HybridBond),
            link(2, "biased", 7, 19, LinkKind::OpticalWdm),
            link(17, "result", 19, 83, LinkKind::SerDes),
        ],
        [
            vec![AddImm { reg: 0, imm: 13 }, send(91, 0), send(91, 1)],
            vec![
                recv(91, 0),
                AddImm { reg: 0, imm: 3 },
                send(2, 0),
                recv(91, 0),
                AddImm { reg: 0, imm: 3 },
                send(2, 0),
            ],
            vec![
                recv(2, 0),
                RotlImm { reg: 0, bits: 2 },
                send(17, 0),
                recv(2, 0),
                RotlImm { reg: 0, bits: 2 },
                send(17, 0),
            ],
            vec![sink(0), sink(1)],
        ],
    )
}

pub fn diamond() -> SpatialProgram {
    use ChannelOp::*;
    program(
        ["Split", "Bias", "Rotate", "Merge"],
        vec![
            link(91, "left", 41, 7, LinkKind::HybridBond),
            link(2, "right", 41, 19, LinkKind::OpticalWdm),
            link(17, "biased", 7, 83, LinkKind::SerDes),
            link(63, "rotated", 19, 83, LinkKind::SyncWire),
        ],
        [
            vec![
                AddImm { reg: 0, imm: 9 },
                XorReg { dst: 1, src: 0 },
                send(91, 0),
                send(2, 1),
            ],
            vec![recv(91, 0), AddImm { reg: 0, imm: 1 }, send(17, 0)],
            vec![recv(2, 0), RotlImm { reg: 0, bits: 2 }, send(63, 0)],
            vec![recv(17, 0), recv(63, 1), SwapReg { a: 0, b: 1 }],
        ],
    )
}

pub fn cluster() -> emu::SpatialClusterSpec {
    use emu::IslandAction::*;
    use emu::{ClusterLinkKind::*, ProfileArch::*};
    let send = |id, reg| Send {
        channel: emu::ChannelId(id),
        reg,
    };
    let recv = |id, reg| Recv {
        channel: emu::ChannelId(id),
        reg,
    };
    let island = |id, name: &str, arch, period, code, actions| {
        let mut s = emu::IslandSpec::from_program(
            emu::IslandId(id),
            name,
            arch,
            period,
            assemble(code).unwrap(),
            actions,
        )
        .unwrap();
        s.procedures = vec![ProcSpan::new(
            name.to_lowercase(),
            0,
            s.program.len() as u32,
        )];
        s
    };
    let link = |id, name: &str, src, dst, link| emu::ClusterChannelSpec {
        id: emu::ChannelId(id),
        name: name.into(),
        src: emu::IslandId(src),
        dst: emu::IslandId(dst),
        link,
        word_bits: 8,
        capacity: 1,
    };
    emu::SpatialClusterSpec {
        islands: vec![
            island(
                41,
                "Split",
                TwoLal,
                40,
                "ADDI r1, 7\nXOR r2, r1\nHALT",
                vec![
                    RunPisaSegment { max_steps: 1 },
                    RunUntilHalt,
                    send(91, 1),
                    send(2, 2),
                ],
            ),
            island(
                7,
                "Bias",
                S2Lal,
                65,
                "ADDI r1, 3\nXORI r1, 1\nHALT",
                vec![recv(91, 1), RunPisa { steps: 2 }, send(17, 1)],
            ),
            island(
                19,
                "Rotate",
                Optical,
                20,
                "ROTL r1, 2\nHALT",
                vec![recv(2, 1), RunPisaSegment { max_steps: 9 }, send(63, 1)],
            ),
            island(
                83,
                "Merge",
                Rtwo,
                80,
                "ADD r1, r2\nEXCH r1, [r0]\nHALT",
                vec![recv(17, 1), recv(63, 2), RunUntilHalt],
            ),
        ],
        channels: vec![
            link(91, "left", 41, 7, HybridBond),
            link(2, "right", 41, 19, OpticalWdm),
            link(17, "biased", 7, 83, SerDes),
            link(63, "rotated", 19, 83, SyncWire),
        ],
    }
}
