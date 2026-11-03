//! The Q15 FIR filter (`recant_workloads::fir::filter`) as a systolic chain
//! of tap PEs along a snake through the mesh, followed by one output PE.
//!
//! Tap PE k holds h[k] as a constant. Samples move one PE every two
//! iterations (two latches per PE, XA then XB) and partial sums one PE per
//! iteration, so partial sum n meets x[n − k] at PE k: `MAC acc, h, xa`
//! (in slot 4 + k: the tap PEs multiply in turn, not all at once).
//! The partial sum is a 32-bit word, exact when Σ|h| < 2¹⁶ (|acc| <
//! 2³¹ − 2¹⁵); the mapping refuses other tap sets (a widening accumulator
//! is an open design point). The output PE rounds and saturates as
//! `fir::round_sat_q15`, with unsigned compares only:
//! u = acc + 2¹⁴ + 2³¹ (the bias makes the shift arithmetic), t = u >> 15 =
//! floor((acc + 2¹⁴)/2¹⁵) + 2¹⁶, clamp t to [2¹⁶ − 2¹⁵, 2¹⁶ + 2¹⁵ − 1]
//! with two compares and two `CSWAP`s, y = t − 2¹⁶. It computes, copies y
//! and uncomputes (Bennett), then sends y and returns the sample and the
//! partial sum across the boundary, so no garbage stays in the array.
//! The link latches of the chain start full with a zero partial sum (the
//! filter at rest), so the first K outputs are those of samples before the
//! first: zero. The controller streams 2·K zero samples after the data, so
//! the last sample leaves the chain before the run ends and the array ends
//! as it started (every sample and partial sum has crossed back).

use super::{KernelError, Plan, Run, word16};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};
use crate::sched::{bennett, pad};

const ACC: Reg = Reg::r(1);
const XA: Reg = Reg::r(2);
const XB: Reg = Reg::r(3);
const H: Reg = Reg::r(4);

/// The PEs of the chain in order (a snake: row 0 west to east, row 1 east
/// to west, ...), each with the direction to the next.
pub fn snake(topo: Topology) -> Vec<(usize, Dir)> {
    let mut out = Vec::new();
    for r in 0..topo.rows {
        for i in 0..topo.cols {
            let east = r % 2 == 0;
            let c = if east { i } else { topo.cols - 1 - i };
            let last = i == topo.cols - 1;
            let dir = match (last, east) {
                (true, _) => Dir::S,
                (false, true) => Dir::E,
                (false, false) => Dir::W,
            };
            out.push((topo.pe(r, c), dir));
        }
    }
    out
}

/// The output PE's rounding and saturation of `ACC` into `Y` (module
/// docs): compute, copy, uncompute.
pub fn round_sat_ops() -> Vec<Op> {
    let [u, t, f1, f2, loc, hic, y, bk, lo, hi, k16] =
        [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13].map(Reg::r);
    let compute = [
        Op::Xor { d: u, s: ACC },
        Op::Add { d: u, s: bk },
        Op::Srlx { d: t, a: u, sh: 15 },
        Op::Sltux { d: f1, a: t, b: lo },
        Op::Cswap {
            c: f1,
            a: t,
            b: loc,
        },
        Op::Sltux { d: f2, a: hi, b: t },
        Op::Cswap {
            c: f2,
            a: t,
            b: hic,
        },
    ];
    bennett(
        &compute,
        &[Op::Xor { d: y, s: t }, Op::Sub { d: y, s: k16 }],
    )
}

/// Map the filter of `taps` over `x` from rest.
pub fn plan(taps: &[i16], x: &[i16]) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    let chain = snake(topo);
    let k = taps.len();
    let gain: u32 = taps.iter().map(|h| u32::from(h.unsigned_abs())).sum();
    if k == 0 || k >= chain.len() || gain >= 1 << 16 {
        return Err(KernelError::Map(format!(
            "need 1..{} taps with Σ|h| < 2^16",
            chain.len()
        )));
    }
    let (out_pe, _) = chain[k];
    let Some((out_dir, _)) = topo.first_port(out_pe) else {
        return Err(KernelError::Map(format!(
            "{k} taps put the output PE inside the array"
        )));
    };
    let mut cfg = Config::new(topo);
    let mut seg = SegmentBuilder::new(topo.pes());
    for (i, &h) in taps.iter().enumerate() {
        let (pe, to) = chain[i];
        let from = if i == 0 {
            Dir::W
        } else {
            chain[i - 1].1.opposite()
        };
        if i > 0 {
            seg.place(pe, 0, Op::Recv { d: ACC, dir: from });
        }
        seg.place_all(
            pe,
            1,
            &[Op::Send { dir: to, s: XB }, Op::Swap { a: XA, b: XB }],
        );
        seg.place(pe, 3, Op::Recv { d: XA, dir: from });
        // staggered: one tap PE multiplies per slot, which flattens the
        // clock load (spec/engine/README.md, "Tank partitioning")
        seg.place(
            pe,
            4 + i,
            Op::Mac {
                d: ACC,
                a: H,
                b: XA,
            },
        );
        seg.place(pe, 7 + i, Op::Send { dir: to, s: ACC });
        cfg.consts.push((pe, H, word16(h)));
        cfg.tokens.push((pe, to, 0));
    }
    let from = chain[k - 1].1.opposite();
    let mut ops = vec![Op::Recv { d: ACC, dir: from }, Op::Nop, Op::Nop];
    ops.extend([
        Op::Recv { d: XA, dir: from },
        Op::Send {
            dir: out_dir,
            s: XA,
        },
    ]);
    ops.extend(round_sat_ops());
    ops.extend([
        Op::Send {
            dir: out_dir,
            s: Reg::r(9),
        },
        Op::Send {
            dir: out_dir,
            s: ACC,
        },
    ]);
    seg.place_all(out_pe, 0, &pad(&ops));
    seg.pad_to(8);
    for (r, v) in [(7, 32768), (8, 98303)] {
        cfg.live.push((out_pe, Reg::r(r), v));
    }
    for (r, v) in [(10, 0x8000_4000), (11, 32768), (12, 98303), (13, 65536)] {
        cfg.consts.push((out_pe, Reg::r(r), v));
    }
    cfg.segments.push(seg.finish((x.len() + 2 * k) as u32));
    let in_port = topo.port(chain[0].0, Dir::W).expect("west edge");
    let mut samples: Vec<u32> = x.iter().map(|&v| word16(v)).collect();
    samples.resize(x.len() + 2 * k, 0);
    Ok(Plan {
        config: cfg,
        inputs: vec![(in_port, samples)],
    })
}

/// y[0..n] of a finished run of `k` taps over `n` samples.
pub fn outputs(run: &Run, k: usize, n: usize) -> Vec<i16> {
    let topo = Topology::DEFAULT;
    let (out_pe, _) = snake(topo)[k];
    let (_, port) = topo.first_port(out_pe).expect("output port");
    let words = run.engine.output(port);
    (k..k + n)
        .map(|it| words[3 * it + 1] as i32 as i16)
        .collect()
}

/// Map, run, and return y with the run.
pub fn run(taps: &[i16], x: &[i16]) -> Result<(Vec<i16>, Run), KernelError> {
    let run = plan(taps, x)?.execute()?;
    Ok((outputs(&run, taps.len(), x.len()), run))
}
