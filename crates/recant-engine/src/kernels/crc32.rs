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
//!
//! Streams may differ in length: the body runs in one segment per distinct
//! length, each on the streams not yet finished, and the tail of a stream
//! that has finished (the final XOR, the checksum's `SEND`, and the XOR
//! that sets the register back to its initial value) runs in the first
//! iteration of the next segment, so every PE ends as it started.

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

/// Map one CRC-32 per stream (1 to one per edge PE, of any lengths).
/// Each stream's port returns its bytes, then the checksum.
pub fn plan(streams: &[&[u8]]) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    let sites = sites(topo);
    if streams.is_empty() || streams.len() > sites.len() {
        return Err(KernelError::Map(format!(
            "need 1..={} streams",
            sites.len()
        )));
    }
    let mut cfg = Config::new(topo);
    let mut inputs = Vec::new();
    let mut body = Vec::new();
    let mut tail = Vec::new();
    for (&(pe, dir, port), data) in sites.iter().zip(streams) {
        let mut ops = vec![Op::Recv { d: BYTE, dir }];
        for _ in 0..8 {
            ops.extend(bit_step());
        }
        ops.extend([Op::Rotl { d: BYTE, sh: 8 }, Op::Send { dir, s: BYTE }]);
        body.push((pe, crate::sched::pad(&ops)));
        tail.push((
            pe,
            [
                Op::Xor { d: CRC, s: ONES },
                Op::Send { dir, s: CRC },
                Op::Xor { d: CRC, s: ONES },
            ],
        ));
        cfg.live
            .extend([(pe, CRC, 0xFFFF_FFFF), (pe, PC, POLY ^ 0x8000_0000)]);
        cfg.consts.push((pe, ONES, 0xFFFF_FFFF));
        inputs.push((port, data.iter().map(|&b| u32::from(b)).collect()));
    }
    let mut lens: Vec<usize> = streams.iter().map(|s| s.len()).collect();
    lens.sort_unstable();
    lens.dedup();
    // a segment: the body on the streams longer than `from` (none if
    // `None`), the tail on those of length `ending`
    let segment = |from: Option<usize>, ending: Option<usize>| {
        let mut seg = SegmentBuilder::new(topo.pes());
        for (i, data) in streams.iter().enumerate() {
            if from.is_some_and(|f| data.len() > f) {
                seg.place_all(body[i].0, 0, &body[i].1);
            }
            if Some(data.len()) == ending {
                seg.place_all(tail[i].0, 0, &tail[i].1);
            }
        }
        seg
    };
    let mut done = None;
    for &len in &lens {
        let from = done.unwrap_or(0);
        if len > from {
            cfg.segments.push(segment(Some(from), done).finish(1));
            if len - from > 1 {
                let rest = segment(Some(from), None);
                cfg.segments.push(rest.finish((len - from - 1) as u32));
            }
        }
        done = Some(len);
    }
    cfg.segments.push(segment(None, done).finish(1));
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
