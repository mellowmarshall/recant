#![doc = "Canonical finite traces and differential witnesses for the bridge example."]

use super::onnx_suite::{Inference, run_onnx_suite};
use super::{BridgeRunReport, SpatialBridgeError, execute_and_verify_mir_parity};
use recant_mir::spatial::{
    ChannelId, ChannelOp::*, ChannelSpec, LinkKind, RegionId, RegionProgram, RegionSpec,
    SpatialProgram, SpatialState,
};
use recant_mir::target::TargetArch;

/// A checked trace with its timed execution evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeCase {
    /// Stable workload name.
    pub name: String,
    /// Declarations and issued traces in original MIR order.
    pub program: SpatialProgram,
    /// Forward and reverse results.
    pub run: BridgeRunReport,
    /// Separate parked-model arithmetic and retention estimates for ONNX cases.
    pub inference: Option<Inference>,
}

fn topology(
    periods: &[u64],
    words: usize,
    edges: &[(u32, u32, LinkKind)],
    depth: usize,
) -> SpatialProgram {
    let mut p = SpatialProgram::default();
    for (i, &clock_period_ps) in periods.iter().enumerate() {
        let id = RegionId(i as u32);
        p.topology.regions.push(RegionSpec {
            id,
            name: format!("r{i}"),
            arch: TargetArch::Adiabatic2Lal,
            clock_period_ps,
            local_words: words,
        });
        p.regions.push(RegionProgram {
            region: id,
            allows_horizon: false,
            ops: vec![],
        });
    }
    for (i, &(src, dst, link)) in edges.iter().enumerate() {
        p.topology.channels.push(ChannelSpec {
            id: ChannelId(i as u32),
            name: format!("c{i}"),
            src: RegionId(src),
            dst: RegionId(dst),
            capacity: depth,
            word_bits: 32,
            link,
        });
    }
    p
}

/// Eight distinct payloads, with enough traffic to exhaust depths one to four.
pub fn linear(
    link: LinkKind,
    depth: usize,
    commit: bool,
) -> Result<(SpatialProgram, SpatialState), SpatialBridgeError> {
    let mut p = topology(&[20, 140], 8, &[(0, 1, link)], depth);
    let mut initial = SpatialState::zeroed(&p.topology)?;
    p.regions[1].allows_horizon = commit;
    let channel = ChannelId(0);
    for reg in 0..8 {
        initial.registers.get_mut(&RegionId(0)).unwrap()[reg] = 3 * reg as u32 + 1;
        p.regions[0].ops.push(Send { channel, reg });
        p.regions[1].ops.push(if commit {
            Commit { channel }
        } else {
            Recv { channel, reg }
        });
    }
    Ok((p, initial))
}

/// Three stages with two concurrent branches, a fan-in and wrapping arithmetic.
pub fn diamond(
    a: u64,
    b: u64,
    link: LinkKind,
) -> Result<(SpatialProgram, SpatialState), SpatialBridgeError> {
    let mut p = topology(
        &[a, b, b, a],
        2,
        &[(0, 1, link), (0, 2, link), (1, 3, link), (2, 3, link)],
        1,
    );
    let [left, right, x, y] = [0, 1, 2, 3].map(ChannelId);
    p.regions[0].ops = vec![
        XorReg { dst: 1, src: 0 },
        Send {
            channel: left,
            reg: 0,
        },
        Send {
            channel: right,
            reg: 1,
        },
    ];
    p.regions[1].ops = vec![
        Recv {
            channel: left,
            reg: 0,
        },
        AddImm { reg: 0, imm: 17 },
        Send { channel: x, reg: 0 },
    ];
    p.regions[2].ops = vec![
        Recv {
            channel: right,
            reg: 1,
        },
        RotlImm { reg: 1, bits: 37 },
        Send { channel: y, reg: 1 },
    ];
    p.regions[3].ops = vec![
        Recv { channel: y, reg: 1 },
        Recv { channel: x, reg: 0 },
        SwapReg { a: 0, b: 1 },
        XorReg { dst: 0, src: 1 },
    ];
    let mut state = SpatialState::zeroed(&p.topology)?;
    state
        .registers
        .insert(RegionId(0), vec![u32::MAX - 3, 0x8102_0304]);
    Ok((p, state))
}

/// A four-stage pipeline with a direct skip path and four target architectures.
pub fn heterogeneous() -> Result<(SpatialProgram, SpatialState), SpatialBridgeError> {
    use LinkKind::*;
    let mut p = topology(
        &[70, 110, 50, 130],
        2,
        &[
            (0, 1, SyncWire),
            (1, 2, OpticalWdm),
            (2, 3, SerDes),
            (0, 3, HybridBond),
        ],
        2,
    );
    for (r, arch) in p.topology.regions.iter_mut().zip(TargetArch::ALL) {
        r.arch = arch;
    }
    let [a, b, c, skip] = [0, 1, 2, 3].map(ChannelId);
    p.regions[0].ops = vec![
        Send { channel: a, reg: 0 },
        Send {
            channel: skip,
            reg: 1,
        },
    ];
    p.regions[1].ops = vec![
        Recv { channel: a, reg: 0 },
        AddImm { reg: 0, imm: 3 },
        Send { channel: b, reg: 0 },
    ];
    p.regions[2].ops = vec![
        Recv { channel: b, reg: 0 },
        RotlImm { reg: 0, bits: 8 },
        Send { channel: c, reg: 0 },
    ];
    p.regions[3].ops = vec![
        Recv {
            channel: skip,
            reg: 1,
        },
        Recv { channel: c, reg: 0 },
        XorReg { dst: 0, src: 1 },
    ];
    let mut state = SpatialState::zeroed(&p.topology)?;
    state
        .registers
        .insert(RegionId(0), vec![0x8000_00ff, 0x1234_5678]);
    Ok((p, state))
}

/// Execute all canonical topologies and both ONNX plans on all four links.
pub fn canonical_suite() -> Result<Vec<BridgeCase>, SpatialBridgeError> {
    use LinkKind::*;
    let mut cases = Vec::new();
    let mut add = |name: &str,
                   (program, state): (SpatialProgram, SpatialState)|
     -> Result<(), SpatialBridgeError> {
        let run = execute_and_verify_mir_parity(&program, &state)?;
        cases.push(BridgeCase {
            name: name.into(),
            program,
            run,
            inference: None,
        });
        Ok(())
    };
    add("Linear", linear(SyncWire, 1, false)?)?;
    for (a, b) in [(1, 1), (3, 5), (7, 11)] {
        add(&format!("Diamond {a}:{b}"), diamond(a, b, SyncWire)?)?;
    }
    add("Heterogeneous", heterogeneous()?)?;
    let (mut narrow, state) = linear(HybridBond, 2, false)?;
    narrow.topology.channels[0].word_bits = 5;
    add("Narrow 5-bit", (narrow, state))?;
    add("Commit", linear(SerDes, 1, true)?)?;
    cases.extend(run_onnx_suite()?);
    Ok(cases)
}
