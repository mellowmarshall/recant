//! The Q15 FIR filter (`recant_workloads::fir::filter`) as a systolic chain
//! of tap PEs along a snake through the mesh, followed by one output PE.
//!
//! Each tap PE holds m consecutive taps as constants: m = 1 up to 15 taps,
//! m = 2 from 16 to 30 taps (the 4 × 4 snake has 16 PEs, one of them the
//! output PE), so ⌈K/m⌉ tap PEs. Tap PE p keeps m + 1 sample latches
//! X0..Xm (newest first) and moves its oldest sample on every iteration:
//! samples move one PE every m + 1 iterations and partial sums one PE per
//! iteration, so partial sum n meets x[n − mp − j] in latch Xj of PE p and
//! multiplies it by h[mp + j] (`MAC acc, h, x`). The multiplies of all tap
//! PEs are staggered, one tap PE per slot (in slot 3 + m + p, then
//! 3 + m + P + p for the second tap with P tap PEs). With an odd K the last tap PE has
//! one tap and runs one `MAC` (no zero tap).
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
//! filter at rest), so the first P outputs are those of samples before the
//! first: zero. The controller streams (m + 1)·P zero samples after the
//! data, so the last sample leaves the chain before the run ends and the
//! array ends as it started (every sample and partial sum has crossed
//! back).

use super::{KernelError, Plan, Run, word16};
use crate::config::{Config, SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};
use crate::sched::{bennett, pad};

const ACC: Reg = Reg::r(1);
/// The sample latches X0..X2, newest first.
const X: [Reg; 3] = [Reg::r(2), Reg::r(3), Reg::r(5)];
/// The tap constants of a tap PE, by latch.
const H: [Reg; 2] = [Reg::r(4), Reg::r(6)];
/// Most taps the 4 × 4 snake maps (two per PE).
pub const MAX_TAPS: usize = 30;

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

/// Taps per tap PE for `k` taps.
pub fn taps_per_pe(k: usize) -> usize {
    if k <= 15 { 1 } else { 2 }
}

/// Tap PEs for `k` taps: ⌈k/m⌉.
pub fn tap_pes(k: usize) -> usize {
    k.div_ceil(taps_per_pe(k))
}

/// Map the filter of `taps` (1 to [`MAX_TAPS`]) over `x` from rest.
pub fn plan(taps: &[i16], x: &[i16]) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    let chain = snake(topo);
    let k = taps.len();
    let gain: u32 = taps.iter().map(|h| u32::from(h.unsigned_abs())).sum();
    if k == 0 || k > MAX_TAPS || gain >= 1 << 16 {
        return Err(KernelError::Map(format!(
            "need 1..={MAX_TAPS} taps with Σ|h| < 2^16"
        )));
    }
    let (m, p_n) = (taps_per_pe(k), tap_pes(k));
    let (out_pe, _) = chain[p_n];
    let Some((out_dir, _)) = topo.first_port(out_pe) else {
        return Err(KernelError::Map(format!(
            "{k} taps put the output PE inside the array"
        )));
    };
    let mut cfg = Config::new(topo);
    let mut seg = SegmentBuilder::new(topo.pes());
    // the first multiply slot: after the sample has arrived in slot 2 + m
    let mac0 = 3 + m;
    for (p, hs) in taps.chunks(m).enumerate() {
        let (pe, to) = chain[p];
        let from = if p == 0 {
            Dir::W
        } else {
            chain[p - 1].1.opposite()
        };
        if p > 0 {
            seg.place(pe, 0, Op::Recv { d: ACC, dir: from });
        }
        // send the oldest sample, shift the others one latch older
        seg.place(pe, 1, Op::Send { dir: to, s: X[m] });
        for j in (0..m).rev() {
            seg.place(
                pe,
                2 + m - 1 - j,
                Op::Swap {
                    a: X[j + 1],
                    b: X[j],
                },
            );
        }
        seg.place(pe, 2 + m, Op::Recv { d: X[0], dir: from });
        // staggered: one tap PE multiplies per slot, which flattens the
        // clock load (spec/engine/README.md, "Tank partitioning"); the
        // older latches first, X0 last (it arrives last)
        for (j, &h) in hs.iter().enumerate() {
            let round = m - 1 - j;
            seg.place(
                pe,
                mac0 + round * p_n + p,
                Op::Mac {
                    d: ACC,
                    a: H[j],
                    b: X[j],
                },
            );
            cfg.consts.push((pe, H[j], word16(h)));
        }
        seg.place(
            pe,
            mac0 + 3 + (m - 1) * p_n + p,
            Op::Send { dir: to, s: ACC },
        );
        cfg.tokens.push((pe, to, 0));
    }
    let from = chain[p_n - 1].1.opposite();
    let mut ops = vec![Op::Recv { d: ACC, dir: from }, Op::Nop, Op::Nop];
    ops.extend([
        Op::Recv { d: X[0], dir: from },
        Op::Send {
            dir: out_dir,
            s: X[0],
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
    // the last tap PE's partial sum leaves in slot mac0 + 2 + m·P
    seg.pad_to(mac0 + 3 + m * p_n);
    for (r, v) in [(7, 32768), (8, 98303)] {
        cfg.live.push((out_pe, Reg::r(r), v));
    }
    for (r, v) in [(10, 0x8000_4000), (11, 32768), (12, 98303), (13, 65536)] {
        cfg.consts.push((out_pe, Reg::r(r), v));
    }
    let tail = (m + 1) * p_n;
    cfg.segments.push(seg.finish((x.len() + tail) as u32));
    let in_port = topo.port(chain[0].0, Dir::W).expect("west edge");
    let mut samples: Vec<u32> = x.iter().map(|&v| word16(v)).collect();
    samples.resize(x.len() + tail, 0);
    Ok(Plan {
        config: cfg,
        inputs: vec![(in_port, samples)],
    })
}

/// y[0..n] of a finished run of `k` taps over `n` samples.
pub fn outputs(run: &Run, k: usize, n: usize) -> Vec<i16> {
    let topo = Topology::DEFAULT;
    let p_n = tap_pes(k);
    let (out_pe, _) = snake(topo)[p_n];
    let (_, port) = topo.first_port(out_pe).expect("output port");
    let words = run.engine.output(port);
    (p_n..p_n + n)
        .map(|it| words[3 * it + 1] as i32 as i16)
        .collect()
}

/// Map, run, and return y with the run.
pub fn run(taps: &[i16], x: &[i16]) -> Result<(Vec<i16>, Run), KernelError> {
    let run = plan(taps, x)?.execute()?;
    Ok((outputs(&run, taps.len(), x.len()), run))
}
