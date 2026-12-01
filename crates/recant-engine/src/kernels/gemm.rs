//! One INT8 GEMM tile (`recant_workloads::qgemm::qgemm`), output
//! stationary: PE (i, j) of the 4 × 4 array computes C[i][j].
//!
//! Row i of A enters at the west port of row i, row j of W at the north
//! port of column j; each PE takes a and w from its west and north links,
//! accumulates `MAC acc, a, w` and passes a east and w south. The edge PEs
//! subtract the zero points first (`SUB`), so the links carry
//! (q − Z); the ports feed i (or j) pad words equal to the zero point
//! before the data, which skews the streams so that a[i][k] and w[j][k]
//! meet at PE (i, j) in iteration k + i + j, and pad words after it. The
//! link latches start full with a zero word, so a PE's first iterations
//! multiply zeros. The words leaving the east and south edges go back
//! across the boundary. After the K + 6 iterations every PE requantizes
//! its accumulator for channel j ([`super::requant`], or any
//! [`Requantizer`] through [`tile`]; PE p starts p slots
//! late, so the multipliers take turns) and the results
//! shift east along each row to the east ports: row i's port returns
//! C[i][3], C[i][2], C[i][1], C[i][0] after the a stream. The tile
//! leaves its accumulators and the requantization's stage results in the
//! array; [`super::gemm_clean`] runs the same mapping to the end of an
//! uncompute.

use super::{KernelError, Plan, Run, requant, word8};
use crate::config::{Config, Segment, SegmentBuilder, Topology};
use crate::op::{Dir, Op, Reg};
use crate::sched::pad;
use recant_workloads::qgemm::{OutputQuant, QMatrix};

const ACC: Reg = requant::ACC;
pub(super) const A: Reg = Reg::r(2);
pub(super) const W: Reg = Reg::r(3);
const ZA: Reg = Reg::r(13);
const ZW: Reg = Reg::r(14);
const OUT: Reg = requant::OUT;

/// One channel's requantization on a PE: its operations (ACC in, OUT the
/// sign-extended int8 result) and its registers (register, value,
/// parked). Every channel's schedule must have the same padded length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requantizer {
    /// The operations, not latency-padded.
    pub ops: Vec<Op>,
    /// The constants (parked) and live initial values.
    pub registers: Vec<(Reg, u32, bool)>,
}

/// Map the tile C = requant(A·Wᵀ + bias) for a 4-row A and a 4-row W.
pub fn plan(
    a: &QMatrix,
    w: &QMatrix,
    bias: &[i32],
    out: &OutputQuant,
) -> Result<Plan, KernelError> {
    let n = Topology::DEFAULT.cols;
    let rq_ok = (out.requant.len() == 1 || out.requant.len() == n)
        && (0..n).all(|j| requant::supported(out.channel(j)));
    if !rq_ok {
        return Err(KernelError::Map(format!(
            "need 1 or {n} supported multipliers"
        )));
    }
    let rqs: Vec<Requantizer> = (0..n)
        .map(|j| Requantizer {
            ops: requant::ops(out.channel(j)),
            registers: requant::registers(out.channel(j), out.zero_point, out.act),
        })
        .collect();
    tile(a, w, bias, &rqs)
}

/// Map the tile C = rq_j(A·Wᵀ + bias) for a 4-row A, a 4-row W and one
/// requantizer per column.
pub fn tile(
    a: &QMatrix,
    w: &QMatrix,
    bias: &[i32],
    rqs: &[Requantizer],
) -> Result<Plan, KernelError> {
    let topo = Topology::DEFAULT;
    let (m, n, k) = (topo.rows, topo.cols, a.cols);
    let shape_ok = a.rows == m && w.rows == n && w.cols == k && k > 0 && bias.len() == n;
    let sizes_ok = a.data.len() == m * k && w.data.len() == n * k;
    let rq_len = rqs.first().map(|r| pad(&r.ops).len());
    let rq_ok = rqs.len() == n && rqs.iter().all(|r| Some(pad(&r.ops).len()) == rq_len);
    if !(shape_ok && sizes_ok && rq_ok) {
        return Err(KernelError::Map(format!(
            "need a {m}×K A, a {n}×K W and {n} requantizers of one schedule length"
        )));
    }
    let iters = iterations(k);
    let mut cfg = Config::new(topo);
    for i in 0..m {
        for (j, &b) in bias.iter().enumerate() {
            let pe = topo.pe(i, j);
            if j == 0 {
                cfg.consts.push((pe, ZA, word8(a.zero_point)));
            } else {
                cfg.tokens.push((topo.pe(i, j - 1), Dir::E, 0));
            }
            if i == 0 {
                cfg.consts.push((pe, ZW, word8(w.zero_point)));
            } else {
                cfg.tokens.push((topo.pe(i - 1, j), Dir::S, 0));
            }
            cfg.live.push((pe, ACC, b as u32));
            for &(reg, v, parked) in &rqs[j].registers {
                if parked {
                    cfg.consts.push((pe, reg, v))
                } else {
                    cfg.live.push((pe, reg, v))
                }
            }
        }
    }
    let ops: Vec<Vec<Op>> = rqs.iter().map(|r| pad(&r.ops)).collect();
    let [body, drain] = k_loop(iters, Op::Mac { d: ACC, a: A, b: W });
    cfg.segments = vec![body, drain, tail(&ops, OUT)];
    Ok(Plan {
        config: cfg,
        inputs: streams(a, w, iters),
    })
}

/// The K loop's iterations for depth `k`: the skew of both streams
/// across the 4 × 4 array, then the last product's trip to the far
/// corner.
pub fn iterations(k: usize) -> usize {
    let topo = Topology::DEFAULT;
    k + (topo.rows - 1) + (topo.cols - 1)
}

/// The K loop's two segments: the body (`RECV` a and w, the edge's
/// zero-point `SUB`, `step` on ACC, A and W, `SEND` a east and w south),
/// run `iters` times, then the drain that takes the last word of every
/// interior link latch (a pad, 0 after the `SUB`).
pub(super) fn k_loop(iters: usize, step: Op) -> [Segment; 2] {
    let topo = Topology::DEFAULT;
    let mut body = SegmentBuilder::new(topo.pes());
    let mut drain = SegmentBuilder::new(topo.pes());
    for i in 0..topo.rows {
        for j in 0..topo.cols {
            let pe = topo.pe(i, j);
            let recv = [
                Op::Recv { d: A, dir: Dir::W },
                Op::Recv { d: W, dir: Dir::N },
            ];
            body.place_all(pe, 0, &recv);
            match j {
                0 => body.place(pe, 2, Op::Sub { d: A, s: ZA }),
                _ => drain.place(pe, 0, recv[0]),
            }
            match i {
                0 => body.place(pe, 3, Op::Sub { d: W, s: ZW }),
                _ => drain.place(pe, 1, recv[1]),
            }
            let send = [
                Op::Send { dir: Dir::E, s: A },
                Op::Send { dir: Dir::S, s: W },
            ];
            body.place_all(pe, 4, &[step, send[0], send[1]]);
        }
    }
    [body.finish(iters as u32), drain.finish(1)]
}

/// The requantization and the shift out: PE p runs its column's `ops`
/// (latency-padded, one length) from slot p (staggered by one slot per
/// PE, so the multipliers do not all run in the same cycle), then `reg`
/// shifts east along each row to the east ports: row i's port returns
/// C[i][3], C[i][2], C[i][1], C[i][0].
pub(super) fn tail(ops: &[Vec<Op>], reg: Reg) -> Segment {
    let topo = Topology::DEFAULT;
    let (n, len) = (topo.cols, ops.first().map_or(0, Vec::len));
    let mut tail = SegmentBuilder::new(topo.pes());
    for i in 0..topo.rows {
        for (j, ops) in ops.iter().enumerate() {
            let pe = topo.pe(i, j);
            tail.place_all(pe, pe, ops);
            let shift = len + topo.pes();
            for r in 0..n {
                tail.place(
                    pe,
                    shift + 2 * r,
                    Op::Send {
                        dir: Dir::E,
                        s: reg,
                    },
                );
                if j > 0 {
                    tail.place(
                        pe,
                        shift + 2 * r + 1,
                        Op::Recv {
                            d: reg,
                            dir: Dir::W,
                        },
                    );
                }
            }
        }
    }
    tail.pad_to(len + topo.pes() + 2 * n);
    tail.finish(1)
}

/// The input streams: row i of A at the west port of row i and row j of W
/// at the north port of column j, each after i (or j) zero-point pad
/// words and padded with zero points to `iters` words.
pub(super) fn streams(a: &QMatrix, w: &QMatrix, iters: usize) -> Vec<(usize, Vec<u32>)> {
    let topo = Topology::DEFAULT;
    let stream = |row: &[i8], skew: usize, z: i8| {
        let mut s = vec![word8(z); skew];
        s.extend(row.iter().map(|&v| word8(v)));
        s.resize(iters, word8(z));
        s
    };
    let k = a.cols;
    let mut inputs = Vec::new();
    for i in 0..topo.rows {
        let port = topo.port(topo.pe(i, 0), Dir::W).expect("west edge");
        inputs.push((port, stream(&a.data[i * k..(i + 1) * k], i, a.zero_point)));
    }
    for j in 0..topo.cols {
        let port = topo.port(topo.pe(0, j), Dir::N).expect("north edge");
        inputs.push((port, stream(&w.data[j * k..(j + 1) * k], j, w.zero_point)));
    }
    inputs
}

/// C (row-major) of a finished run.
pub fn outputs(run: &Run) -> Vec<i8> {
    let topo = Topology::DEFAULT;
    let mut c = vec![0i8; topo.rows * topo.cols];
    for i in 0..topo.rows {
        let port = topo
            .port(topo.pe(i, topo.cols - 1), Dir::E)
            .expect("east edge");
        let words = run.engine.output(port);
        let tail = &words[words.len() - topo.cols..];
        for (r, &v) in tail.iter().enumerate() {
            c[i * topo.cols + topo.cols - 1 - r] = v as i32 as i8;
        }
    }
    c
}

/// Map, run, and return C with the run.
pub fn run(
    a: &QMatrix,
    w: &QMatrix,
    bias: &[i32],
    out: &OutputQuant,
) -> Result<(Vec<i8>, Run), KernelError> {
    let run = plan(a, w, bias, out)?.execute()?;
    Ok((outputs(&run), run))
}
