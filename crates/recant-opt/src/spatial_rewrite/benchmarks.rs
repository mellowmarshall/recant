#![doc = "Five reproducible Edition 2028 workloads with nonzero boundary states."]

use super::{
    BufferMode, Error, Metrics, Objective, Report, Row, SpatialOptConfig, frame,
    rewrite_spatial_program,
};
use recant_mir::spatial::{
    ChannelId,
    ChannelOp::{self, *},
    ChannelSpec,
    LinkKind::{self, *},
    RegionId, RegionProgram, RegionSpec, SpatialProgram, SpatialState,
};
use recant_mir::target::TargetArch::{Adiabatic2Lal, OpticalMzi};

/// A finite batch and its concrete input.
pub struct Case {
    /// Report key.
    pub name: &'static str,
    /// Unoptimized network.
    pub program: SpatialProgram,
    /// Register and FIFO contents before execution.
    pub initial: SpatialState,
}

fn channel(i: usize) -> ChannelId {
    ChannelId(91 - 7 * i as u32)
}

fn send(i: usize, reg: usize) -> ChannelOp {
    Send {
        channel: channel(i),
        reg,
    }
}

fn recv(i: usize, reg: usize) -> ChannelOp {
    Recv {
        channel: channel(i),
        reg,
    }
}

fn network(
    name: &'static str,
    names: &[&str],
    optical: &[usize],
    links: &[(usize, usize, u16, LinkKind)],
) -> Result<Case, Error> {
    let mut p = SpatialProgram::default();
    for (i, &label) in names.iter().enumerate() {
        let region = RegionId(11 + 3 * i as u32);
        let light = optical.contains(&i);
        p.topology.regions.push(RegionSpec {
            id: region,
            name: label.into(),
            arch: if light { OpticalMzi } else { Adiabatic2Lal },
            clock_period_ps: if light { 50 } else { 300 },
            local_words: 10,
        });
        p.regions.push(RegionProgram {
            region,
            allows_horizon: false,
            ops: Vec::new(),
        });
    }
    for (i, &(src, dst, word_bits, link)) in links.iter().enumerate() {
        p.topology.channels.push(ChannelSpec {
            id: channel(i),
            name: format!("{}-{}", names[src], names[dst]),
            word_bits,
            capacity: 8,
            link,
            src: p.regions[src].region,
            dst: p.regions[dst].region,
        });
    }
    let mut initial = SpatialState::zeroed(&p.topology)?;
    let words = initial.registers.get_mut(&p.regions[0].region).unwrap();
    for (i, word) in words.iter_mut().enumerate() {
        *word = 0x8000_00ff + i as u32 * 0x101_0101;
    }
    Ok(Case {
        name,
        program: p,
        initial,
    })
}

fn pipeline() -> Result<Case, Error> {
    let mut case = network(
        "redundant_pipeline",
        &["input", "relay", "result"],
        &[1],
        &[(0, 1, 32, OpticalWdm), (1, 2, 32, OpticalWdm)],
    )?;
    let r = &mut case.program.regions;
    for i in 0..4 {
        r[0].ops.extend([
            AddImm {
                reg: i,
                imm: u32::MAX,
            },
            SwapReg { a: i, b: 8 },
            AddImm { reg: 8, imm: 0 },
            SwapReg { a: 8, b: i },
            AddImm { reg: i, imm: 7 },
            send(0, i),
        ]);
        r[1].ops.extend([
            recv(0, i),
            XorReg { dst: i, src: 9 },
            SwapReg { a: i, b: i },
            XorReg { dst: i, src: 9 },
            send(1, i),
        ]);
        r[2].ops.extend([
            recv(1, i),
            RotlImm { reg: i, bits: 7 },
            RotlImm { reg: i, bits: 25 },
        ]);
    }
    Ok(case)
}

fn chain() -> Result<Case, Error> {
    let mut case = network(
        "four_island_chain",
        &["producer", "mesh", "bridge", "consumer"],
        &[1, 3],
        &[
            (0, 1, 32, OpticalWdm),
            (1, 2, 32, OpticalWdm),
            (2, 3, 32, OpticalWdm),
        ],
    )?;
    let r = &mut case.program.regions;
    for i in 0..6 {
        r[0].ops.push(send(0, i));
        r[1].ops.extend([recv(0, 0), send(1, 0)]);
        r[2].ops.extend([recv(1, i), send(2, i)]);
        r[3].ops.extend([recv(2, i), XorReg { dst: 8, src: i }]);
    }
    Ok(case)
}

/// A sensor emits halfword lanes from a sensor frame for an electrical
/// accumulator and byte lanes for a mesh. Reusing a frame can eliminate
/// redundant serialization or move the split to the consuming side.
fn sensors() -> Result<Case, Error> {
    let mut case = network(
        "sensor_streams",
        &["sensor", "accumulator", "mesh"],
        &[2],
        &[(0, 1, 16, SerDes), (0, 2, 8, OpticalWdm)],
    )?;
    let r = &mut case.program.regions;
    let input = case.initial.registers.get_mut(&r[0].region).unwrap();
    input.fill(0);
    input[0] = 0x8000_ffff;
    input[2] = 0xff01_8000;
    for (i, regs, bits) in [(0, &[0, 1][..], 16), (1, &[2, 3, 4, 5][..], 8)] {
        r[0].ops.extend(frame::unpack(regs, bits));
        for &reg in regs {
            r[0].ops.push(send(i, reg));
            r[i + 1].ops.push(recv(i, reg));
        }
    }
    r[1].ops.extend(frame::pack(&[0, 1], 16));
    r[1].ops.push(AddImm { reg: 0, imm: 17 });
    r[2].ops.push(XorReg { dst: 5, src: 3 });
    Ok(case)
}

fn diamond() -> Result<Case, Error> {
    let mut case = network(
        "heterogeneous_diamond",
        &["fork", "mesh", "offset", "join"],
        &[1],
        &[
            (0, 1, 32, OpticalWdm),
            (0, 2, 32, SerDes),
            (1, 3, 32, OpticalWdm),
            (2, 3, 32, HybridBond),
        ],
    )?;
    let r = &mut case.program.regions;
    for i in 0..6 {
        r[0].ops.push(send(0, i));
        r[1].ops
            .extend([recv(0, 0), RotlImm { reg: 0, bits: 13 }, send(2, 0)]);
    }
    for i in 6..8 {
        r[0].ops.push(send(1, i));
        r[2].ops.extend([
            recv(1, 0),
            AddImm { reg: 0, imm: 1 },
            AddImm { reg: 0, imm: 2 },
            send(3, 0),
        ]);
        r[3].ops.push(recv(3, i));
    }
    for i in 0..6 {
        r[3].ops.extend([recv(2, i), XorReg { dst: i, src: 6 }]);
    }
    Ok(case)
}

fn horizon() -> Result<Case, Error> {
    let mut case = network(
        "commit_horizon",
        &["source", "relay", "receipt"],
        &[1],
        &[(0, 1, 16, OpticalWdm), (1, 2, 16, OpticalWdm)],
    )?;
    let r = &mut case.program.regions;
    let words = case.initial.registers.get_mut(&r[0].region).unwrap();
    words[..4].copy_from_slice(&[0xffff, 0, 0x8000, 0xff]);
    r[2].allows_horizon = true;
    for i in 0..4 {
        r[0].ops.push(send(0, i));
        r[1].ops.extend([recv(0, 0), send(1, 0)]);
        r[2].ops.push(Commit {
            channel: channel(1),
        });
    }
    Ok(case)
}

/// Stable workload order.
pub fn cases() -> Result<[Case; 5], Error> {
    Ok([pipeline()?, chain()?, sensors()?, diamond()?, horizon()?])
}

/// Run both objectives and both sizing modes, retaining only checked rows.
pub fn run_suite() -> Result<Report, Error> {
    let mut rows = Vec::new();
    for case in cases()? {
        let before = Metrics::measure(&case.program)?;
        for objective in [Objective::MinEnergy, Objective::MinEdp] {
            for buffer_mode in [BufferMode::MinLive, BufferMode::ZeroStall] {
                let result = rewrite_spatial_program(
                    &case.program,
                    SpatialOptConfig {
                        objective,
                        buffer_mode,
                        initial: Some(case.initial.clone()),
                        ..Default::default()
                    },
                )?;
                let after = Metrics::measure(&result.placement.optimized)?;
                rows.push(Row {
                    workload: case.name,
                    objective,
                    buffer_mode,
                    before,
                    after,
                    simplified: result.simplified,
                    relays: result.contractions.len(),
                    framed: result.frames.len(),
                    proof: result.proof,
                });
            }
        }
    }
    Ok(Report { rows })
}
