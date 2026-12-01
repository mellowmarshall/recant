//! The INT8 GEMM tile with no garbage: [`super::gemm`]'s mapping run to
//! the end of a Bennett uncompute, so the array ends as configured (the
//! report's GEMM case, Baseline A's `qgemm` workload).
//!
//! [`super::gemm::plan`] leaves each PE's accumulator, the two stage
//! results of its requantization (X and R) and the result OUT. Here each
//! PE instead runs its channel's requantization, copies OUT into the
//! (empty) A register with an `XOR`, and runs the requantization's
//! inverse, so OUT, R and X go back to 0; A shifts east to the east
//! ports as OUT does in [`super::gemm`]. The interior link latches are
//! refilled with a zero word each (the tokens the K loop starts from),
//! the controller streams A and W a second time, and the K loop runs
//! again with `MSUB` in place of `MAC`: every accumulator returns to its
//! bias. The drain then empties the latches. Every register ends at its
//! initial value, every link latch empty, every input word consumed; the
//! words across the boundary are the results and the zero-point-shifted
//! operands of both passes.
//!
//! Row i's east port returns the a pass (K + 6 words), C[i][3], C[i][2],
//! C[i][1], C[i][0], then the second a pass.

use super::gemm::{self, A};
use super::requant::{ACC, OUT};
use super::{KernelError, Plan, Run, requant};
use crate::config::{SegmentBuilder, Topology};
use crate::op::{Dir, Op};
use crate::sched::{bennett, pad};
use recant_workloads::qgemm::{OutputQuant, QMatrix};

/// Map the tile C = requant(A·Wᵀ + bias) (as [`gemm::plan`]) with its
/// uncompute (module docs).
pub fn plan(
    a: &QMatrix,
    w: &QMatrix,
    bias: &[i32],
    out: &OutputQuant,
) -> Result<Plan, KernelError> {
    let mut plan = gemm::plan(a, w, bias, out)?;
    let topo = Topology::DEFAULT;
    let copy = [Op::Xor { d: A, s: OUT }];
    let ops: Vec<Vec<Op>> = (0..topo.cols)
        .map(|j| pad(&bennett(&requant::ops(out.channel(j)), &copy)))
        .collect();
    if ops.iter().any(|o| o.len() != ops[0].len()) {
        return Err(KernelError::Map(
            "the uncomputed requantizations differ in length".into(),
        ));
    }
    let iters = gemm::iterations(a.cols);
    let [body, drain] = gemm::k_loop(
        iters,
        Op::Msub {
            d: ACC,
            a: A,
            b: gemm::W,
        },
    );
    let segments = &mut plan.config.segments;
    segments[2] = gemm::tail(&ops, A);
    segments.extend([refill(), body, drain]);
    for (_, words) in &mut plan.inputs {
        words.extend_from_within(..);
    }
    Ok(plan)
}

/// One zero word into every interior link latch: the K loop's tokens
/// again (A and W are 0 after the shift out).
fn refill() -> crate::config::Segment {
    let topo = Topology::DEFAULT;
    let mut s = SegmentBuilder::new(topo.pes());
    for i in 0..topo.rows {
        for j in 0..topo.cols {
            let pe = topo.pe(i, j);
            if j + 1 < topo.cols {
                s.place(pe, 0, Op::Send { dir: Dir::E, s: A });
            }
            if i + 1 < topo.rows {
                s.place(
                    pe,
                    1,
                    Op::Send {
                        dir: Dir::S,
                        s: gemm::W,
                    },
                );
            }
        }
    }
    s.pad_to(2);
    s.finish(1)
}

/// C (row-major) of a finished run of depth `k`.
pub fn outputs(run: &Run, k: usize) -> Vec<i8> {
    let topo = Topology::DEFAULT;
    let (n, iters) = (topo.cols, gemm::iterations(k));
    let mut c = vec![0i8; topo.rows * n];
    for i in 0..topo.rows {
        let port = topo.port(topo.pe(i, n - 1), Dir::E).expect("east edge");
        let words = run.engine.output(port);
        for (r, &v) in words[iters..iters + n].iter().enumerate() {
            c[i * n + n - 1 - r] = v as i32 as i8;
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
    Ok((outputs(&run, a.cols), run))
}
