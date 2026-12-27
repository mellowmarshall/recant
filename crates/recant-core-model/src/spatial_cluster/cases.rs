use recant_emu::isa::{Instr, Reg};
use recant_spice::tank_schema::PHASES;

use super::{
    ArchDomain, BridgeLinkKind, BridgeSpec, ClusterReport, CoreIslandSpec, IslandOp, Report,
    SpatialCoreTopology, SpatialError,
};

fn r(n: u32) -> Reg {
    Reg::new(n).unwrap()
}

fn island(id: u32, n: usize, dual_issue: bool) -> CoreIslandSpec {
    use ArchDomain::*;
    use Instr::*;
    let mut initial_regs = [0; 32];
    initial_regs[3] = 17 + id;
    let mut instructions = vec![
        Addi {
            d: r(1),
            imm: 7 + id as u16,
        },
        Xori { d: r(2), imm: 11 },
        Exch {
            d: r(3),
            a: Reg::ZERO,
        },
        Xor { d: r(4), s: r(2) },
        Bnz { s: r(1), off: 2 },
        Neg { d: r(3) },
        Cbnz { s: r(1), off: 2 },
        Andx {
            d: r(5),
            a: r(3),
            b: r(4),
        },
        Orx {
            d: r(6),
            a: r(1),
            b: r(2),
        },
    ];
    for _ in 0..id {
        instructions.push(Add { d: r(6), s: r(5) });
    }
    CoreIslandSpec {
        id,
        name: format!("core-{id}"),
        arch_domain: [Lal2, S2lal, Rtwo, Optical][id as usize],
        phase_offset_ticks: (id as usize * PHASES / n) as u8,
        dual_issue,
        program: vec![IslandOp::RunPipeline { instructions }],
        initial_regs,
        initial_mem: vec![31 + id],
        allows_horizon: false,
    }
}

fn cluster(
    n: usize,
    dual: bool,
    edges: &[(u32, u32, BridgeLinkKind, usize)],
) -> SpatialCoreTopology {
    use IslandOp::*;
    let mut islands: Vec<_> = (0..n).map(|i| island(i as u32, n, dual)).collect();
    let mut bridges = Vec::new();
    for (i, &(src, dst, link, reg)) in edges.iter().enumerate() {
        let channel = 10 + i as u32;
        bridges.push(BridgeSpec {
            id: channel,
            name: format!("path-{src}-{dst}"),
            capacity: 1,
            word_bits: 16,
            src,
            dst,
            link,
        });
        let target = 8 + i;
        islands[src as usize].program.push(Send { channel, reg });
        let receiver = &mut islands[dst as usize].program;
        receiver.push(Recv {
            channel,
            reg: target,
        });
        receiver.push(RunPipeline {
            instructions: vec![
                Instr::Add {
                    d: r(target as u32),
                    s: r(4),
                },
                Instr::Mxor {
                    d: r(7),
                    a: Reg::ZERO,
                },
            ],
        });
    }
    SpatialCoreTopology { islands, bridges }
}

/// Pipeline pair, three-island diamond with a direct bypass, and a
/// heterogeneous four-island fork/join. Each arm forwards its computed word.
pub fn canonical_clusters(dual_issue: bool) -> [SpatialCoreTopology; 3] {
    use BridgeLinkKind::*;
    [
        cluster(2, dual_issue, &[(0, 1, SyncWire, 1)]),
        cluster(
            3,
            dual_issue,
            &[
                (0, 1, HybridBond, 1),
                (0, 2, SyncWire, 3),
                (1, 2, SerDes, 8),
            ],
        ),
        cluster(
            4,
            dual_issue,
            &[
                (0, 1, SyncWire, 1),
                (0, 2, HybridBond, 3),
                (1, 3, SerDes, 8),
                (2, 3, OpticalWdm, 9),
            ],
        ),
    ]
}

/// Execute both issue modes and check every pair of scheduling policies.
pub fn canonical_report() -> Result<Report, SpatialError> {
    let mut clusters = Vec::new();
    for dual in [false, true] {
        for topology in canonical_clusters(dual) {
            clusters.push(ClusterReport::run(&topology, 100)?);
        }
    }
    Ok(Report { clusters })
}
