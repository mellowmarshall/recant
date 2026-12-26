//! Mapping helpers: latency padding of straight-line PE code and the
//! compute–copy–uncompute (Bennett) construction.

use crate::op::{NREGS, Op};
use crate::timing::{TICKS_PER_CYCLE, latency};

/// Insert `NOP`s so that every operation of `ops` (local operations of one
/// PE, in order) issues only when its operands are valid, assuming every
/// register is valid at the start. The array checks the result again.
pub fn pad(ops: &[Op]) -> Vec<Op> {
    let mut ready = [0u64; NREGS];
    let mut out = Vec::with_capacity(ops.len());
    for &op in ops {
        if op == Op::Nop {
            out.push(Op::Nop);
            continue;
        }
        let need = op
            .read_regs()
            .into_iter()
            .flatten()
            .map(|r| ready[r.index()])
            .max()
            .unwrap_or(0);
        while (out.len() as u64) * TICKS_PER_CYCLE < need {
            out.push(Op::Nop);
        }
        let now = out.len() as u64 * TICKS_PER_CYCLE;
        for r in op.write_regs().into_iter().flatten() {
            ready[r.index()] = now + latency(op.class());
        }
        out.push(op);
    }
    out
}

/// `compute`, then `copy`, then the inverses of `compute` in reverse
/// order: the copy's targets keep the result, everything else returns to
/// its state before `compute`.
pub fn bennett(compute: &[Op], copy: &[Op]) -> Vec<Op> {
    let mut out = compute.to_vec();
    out.extend_from_slice(copy);
    out.extend(compute.iter().rev().map(|op| op.inverse()));
    out
}
