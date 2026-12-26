#![doc = r"Scalar RV32I schedule for one forward batch. One instruction per
cycle with operands resident in registers, free register renaming, unrolled
loops, and no branch penalty. Both the forward bits and inverse restoration
are checked before any counts leave this module."]

use super::{BATCH, Kernel};
use recant_workloads::fixed::{Q16, Q32};
use recant_workloads::swar::{I16x8, I32x4};

#[doc = r"Signed shift-and-add without the M extension. Start with a cleared
double-width product and a sign-extended multiplicand. Each gain bit costs
ANDI and a branch, with SRLI between bits of the same word. Shifting n
limbs costs n shifts and n−1 shift/OR pairs. A selected row adds or
subtracts with two instructions at each end and five per interior limb
(two adds, two carry tests and OR). The gain sign bit subtracts its row.

Q16.16 extracts the middle word with three instructions and its rounding
bit with two, then adds the bit and accumulator. Q32.32 selects two whole
words, extracts one bit, then uses three instructions to propagate rounding
and four for the two-word accumulation."]
fn shift_add(sample: i128, gain: i128, frac: u32) -> (i128, u64) {
    let bits = 2 * frac;
    let limbs = 2 * u64::from(bits / 32);
    let mut cycles = limbs + limbs / 2;
    let mut product = 0;
    for bit in 0..bits {
        cycles += 2 + u64::from(bit % 32 != 0);
        if bit != 0 {
            cycles += 3 * limbs - 2;
        }
        if gain & (1 << bit) != 0 {
            let row = sample << bit;
            product += if bit == bits - 1 { -row } else { row };
            cycles += 4 + 5 * (limbs - 2);
        }
    }
    let rounded = (product + (1 << (frac - 1))) >> frac;
    (rounded, cycles + if frac == 16 { 7 } else { 8 })
}

macro_rules! lift {
    ($q:ident, $raw:ty, $seed:expr) => {{
        let mut cycles = 0;
        for (i, (a, x, gain)) in $q::vectors($seed).take(BATCH).enumerate() {
            let (increment, cost) = shift_add(x.0.into(), gain.0.into(), $q::FRAC_BITS);
            let (right, sum) = a.lift(x, gain);
            let scalar = a.0.wrapping_add(increment as $raw);
            if (right, sum.0) != (x, scalar) || right.unlift(sum, gain) != (a, x) {
                return Err(format!("lift mismatch at input {i}"));
            }
            cycles += cost;
        }
        Ok(cycles)
    }};
}

#[doc = r"One sign-extended register per lane. Haar takes SUB, SRAI and ADD.
Each residual update takes SRAI, XORI, AND and ADD. Both halfword results
need SLLI and SRAI to restore sign extension before reuse."]
macro_rules! packed {
    ($pack:ident, $seed:expr, $haar:expr) => {{
        let mut cycles = 0;
        for (i, (x, y)) in $pack::vectors($seed).take(BATCH).enumerate() {
            let (u, v) = if $haar { x.haar(y) } else { x.residual(y) };
            let restored = if $haar {
                u.inverse_haar(v)
            } else {
                u.inverse_residual(v)
            };
            if restored != (x, y) {
                return Err(format!("inverse mismatch at input {i}"));
            }
            let a = x.to_lanes();
            let b = y.to_lanes();
            let first = u.to_lanes();
            let second = v.to_lanes();
            for lane in 0..a.len() {
                let (left, right) = (a[lane], b[lane]);
                let scalar = if $haar {
                    let d = left.wrapping_sub(right);
                    (right.wrapping_add(d >> 1), d)
                } else {
                    let z = left.wrapping_add(right.max(0));
                    (z, right.wrapping_add(z.max(0)))
                };
                if (first[lane], second[lane]) != scalar {
                    return Err(format!("forward mismatch at input {i}, lane {lane}"));
                }
                cycles += if $haar { 3 } else { 8 };
                if a.len() == 8 {
                    cycles += 4;
                }
            }
        }
        Ok(cycles)
    }};
}

pub(super) fn rv32i_cycles(kernel: Kernel, seed: u32) -> Result<u64, String> {
    match kernel {
        Kernel::LiftQ16 => lift!(Q16, i32, seed),
        Kernel::LiftQ32 => lift!(Q32, i64, seed),
        Kernel::Haar4x32 => packed!(I32x4, seed, true),
        Kernel::Haar8x16 => packed!(I16x8, seed, true),
        Kernel::Residual4x32 => packed!(I32x4, seed, false),
        Kernel::Residual8x16 => packed!(I16x8, seed, false),
    }
}
