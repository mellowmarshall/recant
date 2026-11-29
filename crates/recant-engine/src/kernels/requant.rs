//! TFLite's requantization (`recant_workloads::quant::requantize`) on one
//! PE with the PISA-T operations plus `MULHX`, bit-exact, in three
//! compute–copy–uncompute stages.
//!
//! 1. `SaturatingRoundingDoublingHighMul(acc << left, m)`: the 64-bit
//!    product as (`MULHX`, `MAC`) words; the nudge 2³⁰ or 1 − 2³⁰ chosen by
//!    the product's sign with a `CSWAP` of two constants and added with an
//!    explicit carry (`SLTUX`); then floor(t / 2³¹) = (hi << 1) | (lo >> 31),
//!    plus one when t < 0 and t mod 2³¹ ≠ 0 (truncation toward zero, as
//!    the C++ division). Result X.
//! 2. `RoundingDivideByPOT(X, right)`: remainder X & mask, threshold
//!    (mask >> 1) + [X < 0], the arithmetic shift as ((X ⊕ 2³¹) >> e) −
//!    2³¹⁻ᵉ, plus [remainder > threshold]. Result R.
//! 3. The clamp: clamp(R + Z, min, max) = clamp(R, min − Z, max − Z) + Z
//!    (no overflow), with biased unsigned compares (a <s b ⇔ a ⊕ 2³¹ <u
//!    b ⊕ 2³¹) and two `CSWAP`s. Result OUT.
//!
//! The left shift wraps where `multiply_by_quantized_multiplier` panics
//! (x · 2^left outside i32, outside TFLite's contract).
//!
//! Each stage uncomputes its temporaries, so X and R are the only words
//! left besides OUT. The multiplier must not be i32::MIN (the saturating
//! case of the high multiply, which `quantize_multiplier` never returns for
//! a positive scale).

use crate::op::{Op, Reg};
use crate::sched::bennett;
use recant_workloads::quant::{Activation, Requant};

/// The accumulator register.
pub const ACC: Reg = Reg::r(1);
/// The result register (a sign-extended int8).
pub const OUT: Reg = Reg::r(31);

pub(super) const BIAS: u32 = 0x8000_0000;
// constants (parked) and live swap operands
pub(super) const M: Reg = Reg::r(4);
pub(super) const B: Reg = Reg::r(5);
const M31: Reg = Reg::r(6);
const MASK: Reg = Reg::r(7);
const HALF: Reg = Reg::r(8);
pub(super) const KE: Reg = Reg::r(9);
const ZOUT: Reg = Reg::r(10);
const LOB: Reg = Reg::r(11);
const HIB: Reg = Reg::r(12);
const P: Reg = Reg::r(15);
const Q: Reg = Reg::r(16);
const LOC: Reg = Reg::r(17);
const HIC: Reg = Reg::r(18);
// stage results
const X: Reg = Reg::r(29);
pub(super) const R: Reg = Reg::r(30);

/// The registers the stages use as temporaries (zero before and after).
const T: [Reg; 10] = [
    Reg::r(19),
    Reg::r(20),
    Reg::r(21),
    Reg::r(22),
    Reg::r(23),
    Reg::r(24),
    Reg::r(25),
    Reg::r(26),
    Reg::r(27),
    Reg::r(28),
];

/// The requantization operations for channel parameters `rq` (stage
/// order; not latency-padded).
pub fn ops(rq: Requant) -> Vec<Op> {
    let left = rq.shift.max(0) as u8;
    let right = (-rq.shift).max(0) as u8;
    let [s, hi, lo, n, c, f, tn, r, nz, inc] = T;
    let stage1 = [
        Op::Sllx {
            d: s,
            a: ACC,
            sh: left,
        },
        Op::Mulhx { d: hi, a: s, b: M },
        Op::Mac { d: lo, a: s, b: M },
        Op::Srlx {
            d: n,
            a: hi,
            sh: 31,
        },
        Op::Cswap { c: n, a: P, b: Q },
        Op::Add { d: lo, s: P },
        Op::Sltux { d: c, a: lo, b: P },
        Op::Add { d: hi, s: c },
        Op::Sub { d: hi, s: n },
        Op::Sllx { d: f, a: hi, sh: 1 },
        Op::Srlx {
            d: f,
            a: lo,
            sh: 31,
        },
        Op::Srlx {
            d: tn,
            a: hi,
            sh: 31,
        },
        Op::Andx {
            d: r,
            a: lo,
            b: M31,
        },
        Op::Sltux {
            d: nz,
            a: Reg::ZERO,
            b: r,
        },
        Op::Andx {
            d: inc,
            a: tn,
            b: nz,
        },
        Op::Add { d: f, s: inc },
    ];
    let [rem, xn, thr, gt, sh, ..] = T;
    let stage2 = [
        Op::Andx {
            d: rem,
            a: X,
            b: MASK,
        },
        Op::Srlx {
            d: xn,
            a: X,
            sh: 31,
        },
        Op::Xor { d: thr, s: HALF },
        Op::Add { d: thr, s: xn },
        Op::Sltux {
            d: gt,
            a: thr,
            b: rem,
        },
        Op::Xor { d: X, s: B },
        Op::Srlx {
            d: sh,
            a: X,
            sh: right,
        },
        Op::Xor { d: X, s: B },
        Op::Sub { d: sh, s: KE },
        Op::Add { d: sh, s: gt },
    ];
    let mut out = bennett(&stage1, &[Op::Xor { d: X, s: f }]);
    out.extend(bennett(&stage2, &[Op::Xor { d: R, s: sh }]));
    out.extend(clamp());
    out
}

/// Stage 3 alone: OUT = clamp(R + Z, min, max) with R left as it was
/// (shared with [`super::requant_ort`], whose result is in R too).
pub(super) fn clamp() -> Vec<Op> {
    let [f1, f2, ..] = T;
    let stage3 = [
        Op::Xor { d: R, s: B },
        Op::Sltux {
            d: f1,
            a: R,
            b: LOB,
        },
        Op::Cswap {
            c: f1,
            a: R,
            b: LOC,
        },
        Op::Sltux {
            d: f2,
            a: HIB,
            b: R,
        },
        Op::Cswap {
            c: f2,
            a: R,
            b: HIC,
        },
        Op::Xor { d: R, s: B },
        Op::Add { d: R, s: ZOUT },
    ];
    bennett(&stage3, &[Op::Xor { d: OUT, s: R }])
}

/// The registers of [`clamp`] for the range `[min, max]` and output zero
/// point `z` (`min - z` and `max - z` must not overflow): the bias 2³¹
/// (parked), Z, the biased bounds (parked) and their live swap copies.
pub(super) fn clamp_registers(min: i32, max: i32, z: i32) -> Vec<(Reg, u32, bool)> {
    let biased = |v: i32| (v as u32) ^ BIAS;
    let (lob, hib) = (biased(min - z), biased(max - z));
    vec![
        (B, BIAS, true),
        (ZOUT, z as u32, true),
        (LOB, lob, true),
        (HIB, hib, true),
        (LOC, lob, false),
        (HIC, hib, false),
    ]
}

/// The constants (parked) and live initial values the operations need:
/// (register, value, parked).
pub fn registers(rq: Requant, zero_point: i8, act: Activation) -> Vec<(Reg, u32, bool)> {
    let right = (-rq.shift).max(0) as u32;
    let mask = ((1u64 << right) - 1) as u32;
    let mut out = vec![
        (M, rq.multiplier as u32, true),
        (M31, 0x7FFF_FFFF, true),
        (MASK, mask, true),
        (HALF, mask >> 1, true),
        (KE, (1u64 << (31 - right)) as u32, true),
        (P, 1 << 30, false),
        (Q, 0xC000_0001, false),
    ];
    out.extend(clamp_registers(
        i32::from(act.min),
        i32::from(act.max),
        i32::from(zero_point),
    ));
    out
}

/// Whether the mapping supports `rq`.
pub fn supported(rq: Requant) -> bool {
    rq.multiplier != i32::MIN && (-31..=31).contains(&rq.shift)
}
