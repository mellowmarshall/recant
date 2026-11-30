//! Pooling lanes ([`super::lanes`], #48): one pooled output per PE.
//!
//! **Max.** The signed int8 maximum of k taps (1 ≤ k ≤ [`MAX_TAPS`]),
//! with the biased compare a <s b ⇔ a ⊕ 2³¹ <u b ⊕ 2³¹: the running
//! maximum m starts as tap 0 ⊕ 2³¹; for each further tap, c = tap ⊕
//! 2³¹, f = [m <u c] (`SLTUX`) and `CSWAP` f, m, c leaves the larger in
//! m. OUT = m ⊕ 2³¹ is the copy of a compute–copy–uncompute: every c, f
//! and m return to 0 (each comparison has its own c and f, so the
//! uncompute undoes the swaps in reverse). Equal taps do not swap.
//!
//! **Average.** The window sum K = Σ (x − zx) over the window's own taps
//! (ACC starts at −zx · k and adds each tap) and one exact
//! [`OrtRequant`] of K ([`requant_ort::solve_steps`]); ACC keeps K.

use super::lanes::{Lane, TAPS};
use super::requant::{ACC, B, BIAS, OUT};
use super::requant_ort::OrtRequant;
use super::{KernelError, word8};
use crate::op::{Op, Reg};
use crate::sched::bennett;

/// The most taps of one maximum: its temporaries take every register
/// besides [`TAPS`], B and OUT.
pub const MAX_TAPS: usize = 9;

/// The maximum's temporaries: m, then (c, f) per further tap.
const TEMPS: [Reg; 17] = [
    Reg::r(1),
    Reg::r(4),
    Reg::r(8),
    Reg::r(9),
    Reg::r(10),
    Reg::r(11),
    Reg::r(12),
    Reg::r(17),
    Reg::r(18),
    Reg::r(19),
    Reg::r(20),
    Reg::r(21),
    Reg::r(22),
    Reg::r(23),
    Reg::r(24),
    Reg::r(25),
    Reg::r(26),
];

fn taps(x: &[i32]) -> Result<Vec<u32>, KernelError> {
    x.iter()
        .map(|&v| match i8::try_from(v) {
            Ok(v) => Ok(word8(v)),
            Err(_) => Err(KernelError::Map(format!("tap {v} is not int8"))),
        })
        .collect()
}

/// The maximum of `k` taps' operations (module docs).
pub fn max_ops(k: usize) -> Vec<Op> {
    let m = TEMPS[0];
    let mut compute = vec![Op::Xor { d: m, s: TAPS[0] }, Op::Xor { d: m, s: B }];
    for t in 1..k {
        let (c, f) = (TEMPS[2 * t - 1], TEMPS[2 * t]);
        compute.extend([
            Op::Xor { d: c, s: TAPS[t] },
            Op::Xor { d: c, s: B },
            Op::Sltux { d: f, a: m, b: c },
            Op::Cswap { c: f, a: m, b: c },
        ]);
    }
    bennett(
        &compute,
        &[Op::Xor { d: OUT, s: m }, Op::Xor { d: OUT, s: B }],
    )
}

/// The lane of a signed int8 maximum over the window `x`.
pub fn max_lane(x: &[i32]) -> Result<Lane, KernelError> {
    if x.is_empty() || x.len() > MAX_TAPS {
        return Err(KernelError::Map(format!(
            "a maximum of {} taps: 1 to {MAX_TAPS}",
            x.len()
        )));
    }
    Ok(Lane {
        taps: taps(x)?,
        ops: max_ops(x.len()),
        registers: vec![(B, BIAS, true)],
    })
}

/// The lane of an average over the window `x` (its own in-input taps) at
/// input zero point `zx`, requantized by `t` (a tuple over K).
pub fn avg_lane(x: &[i32], zx: i32, t: &OrtRequant) -> Result<Lane, KernelError> {
    if x.is_empty() || x.len() > TAPS.len() {
        return Err(KernelError::Map(format!(
            "an average of {} taps: 1 to {}",
            x.len(),
            TAPS.len()
        )));
    }
    let mut ops: Vec<Op> = TAPS[..x.len()]
        .iter()
        .map(|&s| Op::Add { d: ACC, s })
        .collect();
    ops.extend(t.ops());
    let mut registers = vec![(ACC, zx.wrapping_mul(-(x.len() as i32)) as u32, false)];
    registers.extend(t.registers());
    Ok(Lane {
        taps: taps(x)?,
        ops,
        registers,
    })
}
