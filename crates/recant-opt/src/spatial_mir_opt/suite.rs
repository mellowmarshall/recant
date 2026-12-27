#![doc = "Canonical finite spatial MIR workloads and their execution witnesses."]

use super::{
    BufferMode, Objective, SpatialMirOptError, SpatialMirReport, SpatialMirRow, SpatialOptConfig,
    optimize_spatial_program, prove_tight_liveness, verify_rewrite_equivalence,
};
use recant_mir::spatial::{
    ChannelId, ChannelOp::*, ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec,
    SpatialProgram, SpatialState,
};
use recant_mir::target::TargetArch;

/// One reproducible nonzero input and the complete network it drives.
pub struct Case {
    /// Report key.
    pub name: &'static str,
    /// Input to the optimization pass.
    pub program: SpatialProgram,
    /// Concrete register files and FIFO contents.
    pub initial: SpatialState,
}

fn network(
    name: &'static str,
    names: &[&str],
    links: &[(usize, usize)],
    bits: u16,
) -> Result<Case, SpatialMirOptError> {
    let mut p = SpatialProgram::default();
    for (i, &label) in names.iter().enumerate() {
        let id = RegionId(10 + 3 * i as u32);
        p.topology.regions.push(RegionSpec {
            id,
            name: label.into(),
            arch: TargetArch::PisaT,
            clock_period_ps: 400,
            local_words: 10,
        });
        p.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: Vec::new(),
        });
    }
    for (i, &(src, dst)) in links.iter().enumerate() {
        p.topology.channels.push(ChannelSpec {
            id: channel(i),
            name: format!("fifo_{i}"),
            word_bits: bits,
            capacity: 12,
            src: p.regions[src].region,
            dst: p.regions[dst].region,
            link: LinkKind::SerDes,
        });
    }
    let mut initial = SpatialState::zeroed(&p.topology)?;
    let input = initial.registers.get_mut(&p.regions[0].region).unwrap();
    for (i, word) in input.iter_mut().enumerate() {
        *word = if bits < 32 {
            7 + i as u32
        } else {
            0x8000_0301 + 13 * i as u32
        };
    }
    Ok(Case {
        name,
        program: p,
        initial,
    })
}

fn channel(i: usize) -> ChannelId {
    ChannelId(71 - 5 * i as u32)
}

fn send(i: usize, reg: usize) -> recant_mir::spatial::ChannelOp {
    Send {
        channel: channel(i),
        reg,
    }
}

fn recv(i: usize, reg: usize) -> recant_mir::spatial::ChannelOp {
    Recv {
        channel: channel(i),
        reg,
    }
}

fn linear() -> Result<Case, SpatialMirOptError> {
    let mut case = network("linear", &["encode", "decode"], &[(0, 1)], 32)?;
    let r = &mut case.program.regions;
    r[0].ops.extend([
        XorReg { dst: 0, src: 1 },
        RotlImm { reg: 0, bits: 9 },
        send(0, 0),
    ]);
    r[1].ops.extend([recv(0, 0), SwapReg { a: 0, b: 1 }]);
    Ok(case)
}

/// Seven left words precede the right branch. The join drains the
/// right branch first. A blocked relay holds one word in its register,
/// so the two left queues must jointly accommodate six more.
fn diamond() -> Result<Case, SpatialMirOptError> {
    let mut case = network(
        "diamond",
        &["split", "relay", "mix", "join"],
        &[(0, 1), (0, 2), (1, 3), (2, 3)],
        32,
    )?;
    let r = &mut case.program.regions;
    for i in 0..7 {
        r[0].ops.push(send(0, i));
        r[1].ops
            .extend([recv(0, 0), RotlImm { reg: 0, bits: 3 }, send(2, 0)]);
    }
    for i in 7..9 {
        r[0].ops.push(send(1, i));
        r[2].ops
            .extend([recv(1, 0), AddImm { reg: 0, imm: 19 }, send(3, 0)]);
        r[3].ops.push(recv(3, i));
    }
    for i in 0..7 {
        r[3].ops.push(recv(2, i));
    }
    Ok(case)
}

fn heterogeneous() -> Result<Case, SpatialMirOptError> {
    let mut case = network(
        "heterogeneous",
        &["rotate", "add", "mesh", "accumulate"],
        &[(0, 1), (1, 2), (2, 3)],
        32,
    )?;
    for (i, r) in case.program.topology.regions.iter_mut().enumerate() {
        r.arch = if i % 2 == 0 {
            TargetArch::OpticalMzi
        } else {
            TargetArch::Adiabatic2Lal
        };
    }
    for ch in &mut case.program.topology.channels {
        ch.link = LinkKind::OpticalWdm;
    }
    let r = &mut case.program.regions;
    for i in 0..3 {
        for bits in [5, 9, 11, 3] {
            r[0].ops.push(RotlImm { reg: i, bits });
        }
        r[0].ops.push(send(0, i));
        r[1].ops
            .extend([recv(0, 0), AddImm { reg: 0, imm: 42 }, send(1, 0)]);
        r[2].ops.push(recv(1, 0));
        for bits in [1, 7, 4, 2, 13, 3] {
            r[2].ops.push(RotlImm { reg: 0, bits });
        }
        r[2].ops.push(send(2, 0));
        r[3].ops.extend([
            recv(2, i),
            AddImm {
                reg: i,
                imm: u32::MAX,
            },
        ]);
    }
    Ok(case)
}

fn horizon() -> Result<Case, SpatialMirOptError> {
    let mut case = network(
        "commit",
        &["source", "update", "receipt"],
        &[(0, 1), (1, 2)],
        32,
    )?;
    let r = &mut case.program.regions;
    r[2].allows_horizon = true;
    for i in 0..3 {
        r[0].ops.push(send(0, i));
        r[1].ops
            .extend([recv(0, 0), AddImm { reg: 0, imm: 1 }, send(1, 0)]);
        r[2].ops.push(Commit {
            channel: channel(1),
        });
    }
    Ok(case)
}

/// A narrow data stream and a separate end-of-burst tag. The consumer
/// checks the tag before receiving each group of four or three words.
fn narrow() -> Result<Case, SpatialMirOptError> {
    let mut case = network("narrow", &["pack", "unpack"], &[(0, 1), (0, 1)], 5)?;
    let r = &mut case.program.regions;
    for (range, tag) in [(0..4, 7), (4..7, 8)] {
        r[1].ops.push(recv(1, tag));
        for i in range {
            r[0].ops.push(send(0, i));
            r[1].ops.push(recv(0, i));
        }
        r[0].ops.push(send(1, tag));
    }
    Ok(case)
}

/// Five canonical networks in stable report order.
pub fn cases() -> Result<[Case; 5], SpatialMirOptError> {
    Ok([
        linear()?,
        diamond()?,
        heterogeneous()?,
        horizon()?,
        narrow()?,
    ])
}

/// Run every combination and require executable witnesses before reporting.
pub fn run_suite() -> Result<SpatialMirReport, SpatialMirOptError> {
    let mut rows = Vec::new();
    for case in cases()? {
        for objective in [Objective::MinEnergy, Objective::MinEdp] {
            for buffer_mode in [BufferMode::MinLive, BufferMode::ZeroStall] {
                let result = optimize_spatial_program(
                    &case.program,
                    SpatialOptConfig {
                        objective,
                        buffer_mode,
                        ..Default::default()
                    },
                )?;
                let proof =
                    verify_rewrite_equivalence(&case.program, &result.optimized, &case.initial)?;
                let mut tight = Vec::new();
                if buffer_mode == BufferMode::MinLive {
                    for ch in &result.optimized.topology.channels {
                        if ch.capacity > 1 {
                            prove_tight_liveness(&result.optimized, &case.initial, ch.id)?;
                            tight.push(ch.id);
                        }
                    }
                }
                rows.push(SpatialMirRow {
                    workload: case.name,
                    objective,
                    buffer_mode,
                    result,
                    proof,
                    tight,
                });
            }
        }
    }
    Ok(SpatialMirReport { rows })
}
