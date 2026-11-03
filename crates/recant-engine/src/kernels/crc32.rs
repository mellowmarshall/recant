//! CRC-32 (`recant_workloads::crc32`), bitwise and table-free, one stream
//! per edge PE.
//!
//! Each bit step is `recant_workloads::crc32::step`, in place and with no
//! garbage: rotate the register right by one (bit 0 goes to bit 31), XOR
//! the data bit into bit 31 (bit 31 is now the feedback bit f), copy f to
//! a zero register m, use m to swap the constant P' = POLY ⊕ 2³¹ into a
//! zero register (`CSWAP`, the Fredkin cell), XOR it into the CRC, swap it
//! back and clear m from bit 31 again (P' has bit 31 clear, so bit 31 still
//! holds f). The byte rotates right once per bit, so its next bit is always
//! bit 0, and a final `ROTL 8` restores it before it leaves through the
//! port (the array keeps no word it does not need: the byte goes back
//! across the boundary).

use super::{KernelError, Plan, Run};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Op, Reg};
use recant_workloads::crc32::POLY;

const CRC: Reg = Reg::r(1);
const BYTE: Reg = Reg::r(2);
const M: Reg = Reg::r(3);
const Z: Reg = Reg::r(4);
const PC: Reg = Reg::r(5);
const ONES: Reg = Reg::r(6);

/// The PEs that run a stream, in stream order: every PE with an edge
/// port, with that port's direction and number.
pub fn sites(topo: Topology) -> Vec<(usize, crate::op::Dir, usize)> {
    (0..topo.pes())
        .filter_map(|pe| topo.first_port(pe).map(|(d, p)| (pe, d, p)))
        .collect()
}

/// The operations of one bit step.
pub fn bit_step() -> [Op; 8] {
    [
        Op::Rotr { d: CRC, sh: 1 },
        Op::Sllx {
            d: CRC,
            a: BYTE,
            sh: 31,
        },
        Op::Srlx {
            d: M,
            a: CRC,
            sh: 31,
        },
        Op::Cswap { c: M, a: Z, b: PC },
        Op::Xor { d: CRC, s: Z },
        Op::Cswap { c: M, a: Z, b: PC },
        Op::Srlx {
            d: M,
            a: CRC,
            sh: 31,
        },
        Op::Rotr { d: BYTE, sh: 1 },
    ]
}

/// Map one CRC-32 per stream; all streams must have the same length.
/// Each stream's port returns its bytes, then the checksum.
pub fn plan(streams: &[&[u8]]) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    let sites = sites(topo);
    let len = streams.first().map_or(0, |s| s.len());
    if streams.is_empty() || streams.len() > sites.len() || streams.iter().any(|s| s.len() != len) {
        return Err(KernelError::Map(format!(
            "need 1..={} streams of equal length",
            sites.len()
        )));
    }
    let mut cfg = Config::new(topo);
    let mut body = SegmentBuilder::new(topo.pes());
    let mut tail = SegmentBuilder::new(topo.pes());
    let mut inputs = Vec::new();
    for (&(pe, dir, port), data) in sites.iter().zip(streams) {
        let mut ops = vec![Op::Recv { d: BYTE, dir }];
        for _ in 0..8 {
            ops.extend(bit_step());
        }
        ops.extend([Op::Rotl { d: BYTE, sh: 8 }, Op::Send { dir, s: BYTE }]);
        body.place_all(pe, 0, &crate::sched::pad(&ops));
        tail.place_all(
            pe,
            0,
            &[Op::Xor { d: CRC, s: ONES }, Op::Send { dir, s: CRC }],
        );
        cfg.live
            .extend([(pe, CRC, 0xFFFF_FFFF), (pe, PC, POLY ^ 0x8000_0000)]);
        cfg.consts.push((pe, ONES, 0xFFFF_FFFF));
        inputs.push((port, data.iter().map(|&b| u32::from(b)).collect()));
    }
    if len > 0 {
        cfg.segments.push(body.finish(len as u32));
    }
    cfg.segments.push(tail.finish(1));
    Ok(Plan {
        config: cfg,
        inputs,
    })
}

/// The checksums of a finished run, in stream order.
pub fn checksums(run: &Run, streams: usize) -> Vec<u32> {
    sites(Topology::DEFAULT)
        .iter()
        .take(streams)
        .map(|&(_, _, port)| *run.engine.output(port).last().expect("checksum word"))
        .collect()
}

/// Map, run, and return the checksums with the run.
pub fn run(streams: &[&[u8]]) -> Result<(Vec<u32>, Run), KernelError> {
    let run = plan(streams)?.execute()?;
    Ok((checksums(&run, streams.len()), run))
}
