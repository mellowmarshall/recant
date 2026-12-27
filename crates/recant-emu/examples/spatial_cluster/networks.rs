use recant_emu::asm::assemble;
use recant_emu::spatial_cluster::{ClusterLinkKind::*, IslandAction::*, ProfileArch::*, *};

fn island(
    id: u32,
    name: &str,
    arch: ProfileArch,
    period: u64,
    source: &str,
    actions: Vec<IslandAction>,
) -> IslandSpec {
    IslandSpec::from_program(
        IslandId(id),
        name,
        arch,
        period,
        assemble(source).unwrap(),
        actions,
    )
    .unwrap()
}

fn link(id: u32, name: &str, src: u32, dst: u32, kind: ClusterLinkKind) -> ClusterChannelSpec {
    ClusterChannelSpec {
        id: ChannelId(id),
        name: name.into(),
        src: IslandId(src),
        dst: IslandId(dst),
        link: kind,
        capacity: 2,
        word_bits: 8,
    }
}

fn send(channel: u32, reg: usize) -> IslandAction {
    Send {
        channel: ChannelId(channel),
        reg,
    }
}

fn recv(channel: u32, reg: usize) -> IslandAction {
    Recv {
        channel: ChannelId(channel),
        reg,
    }
}

pub fn linear() -> SpatialClusterSpec {
    SpatialClusterSpec {
        islands: vec![
            island(
                1,
                "source",
                Pisa,
                10,
                ".reg r1, 5\nADDI r1, 4\nHALT",
                vec![RunUntilHalt, send(1, 1)],
            ),
            island(
                2,
                "sink",
                TwoLal,
                15,
                ".data 0, 7
                 test: BNZ r1, taken
                 ADDI r1, 1
                 taken: CBNZ r1, test
                 EXCH r1, [r0]
                 XORI r1, 3
                 HALT",
                vec![recv(1, 1), RunPisa { steps: 1 }, RunUntilHalt],
            ),
        ],
        channels: vec![link(1, "data", 1, 2, SyncWire)],
    }
}

pub fn diamond() -> SpatialClusterSpec {
    SpatialClusterSpec {
        islands: vec![
            island(
                1,
                "split",
                TwoLal,
                25,
                "ADDI r1, 6\nXOR r2, r1\nHALT",
                vec![RunUntilHalt, send(1, 1), send(2, 2)],
            ),
            island(
                2,
                "bias",
                S2Lal,
                35,
                "ADDI r1, 2\nHALT",
                vec![recv(1, 1), RunUntilHalt, send(3, 1)],
            ),
            island(
                3,
                "join",
                Rtwo,
                20,
                "ADD r1, r2\nHALT",
                vec![recv(2, 1), recv(3, 2), RunUntilHalt],
            ),
        ],
        channels: vec![
            link(1, "left", 1, 2, HybridBond),
            link(2, "right", 1, 3, SyncWire),
            link(3, "biased", 2, 3, SerDes),
        ],
    }
}

fn stage(input: u32, steps: u64) -> Vec<IslandAction> {
    (0..4)
        .flat_map(|_| [recv(input, 1), RunPisa { steps }, send(input + 1, 1)])
        .collect()
}

pub fn pipeline() -> SpatialClusterSpec {
    let mut source = island(
        1,
        "source",
        TwoLal,
        40,
        include_str!("../../programs/ex_nest.s"),
        vec![
            RunPisaSegment { max_steps: 3 },
            RunUntilHalt,
            send(1, 1),
            send(1, 2),
            send(1, 3),
            send(1, 4),
            recv(4, 5),
            recv(4, 6),
            recv(4, 7),
            recv(4, 8),
        ],
    );
    source.initial_regs[4] = 9;
    SpatialClusterSpec {
        islands: vec![
            source,
            island(
                2,
                "mix",
                S2Lal,
                50,
                &"ADDI r1, 2\nXORI r1, 3\n".repeat(4),
                stage(1, 2),
            ),
            island(
                3,
                "history",
                Rtwo,
                20,
                &"EXCH r1, [r0]\nMXOR r1, [r0]\n".repeat(4),
                stage(2, 2),
            ),
            island(
                4,
                "rotate",
                Optical,
                15,
                &"ROTL r1, 1\n".repeat(4),
                stage(3, 1),
            ),
        ],
        channels: vec![
            link(1, "samples", 1, 2, SyncWire),
            link(2, "mixed", 2, 3, HybridBond),
            link(3, "deltas", 3, 4, SerDes),
            link(4, "return", 4, 1, OpticalWdm),
        ],
    }
}
