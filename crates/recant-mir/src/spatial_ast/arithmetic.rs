//! Synthesize word arithmetic in the existing reversible instruction set.
//! Each temporary starts and ends at zero, so ordinary trace inversion and
//! downstream interpreters see exactly the same operations.

use crate::spatial::{
    ChannelOp::{self, *},
    SpatialError,
};

fn uncompute(ops: &mut Vec<ChannelOp>, range: std::ops::Range<usize>) -> Result<(), SpatialError> {
    for i in range.rev() {
        ops.push(ops[i].invert()?);
    }
    Ok(())
}

/// Extract bit i of x into zero t. Rotate the bit to position 30 and
/// XOR the word with its increment by 2^30. The only differences are
/// bit 30 (always) and bit 31 (the carry). Remove bit 30 and rotate.
fn bit(ops: &mut Vec<ChannelOp>, x: usize, i: u32, t: usize) {
    const K: u32 = 1 << 30;
    let bits = 30u32.wrapping_sub(i);
    ops.extend([
        RotlImm { reg: x, bits },
        XorReg { dst: t, src: x },
        AddImm { reg: t, imm: K },
        XorReg { dst: t, src: x },
        RotlImm {
            reg: x,
            bits: bits.wrapping_neg(),
        },
        AddImm {
            reg: t,
            imm: K.wrapping_neg(),
        },
        RotlImm { reg: t, bits: 1 },
    ]);
}

/// Add 2k if t is one. Otherwise t-1 complements the word on both
/// sides of the first addition, turning it into a subtraction.
fn conditional(ops: &mut Vec<ChannelOp>, dst: usize, t: usize, k: u32) {
    ops.extend([
        AddImm {
            reg: t,
            imm: u32::MAX,
        },
        XorReg { dst, src: t },
        AddImm { reg: dst, imm: k },
        XorReg { dst, src: t },
        AddImm { reg: t, imm: 1 },
        AddImm { reg: dst, imm: k },
    ]);
}

/// Add or subtract a register using three clean words at t. Handle the
/// units bit separately since a conditional double cannot change parity.
/// For low bits a and b, (a + 2b + 1) has bit 2 set exactly when a & b.
/// Apply the carry before XORing the units so its inputs survive cleanup.
pub(super) fn accumulate(
    ops: &mut Vec<ChannelOp>,
    dst: usize,
    src: usize,
    t: usize,
    subtract: bool,
) -> Result<(), SpatialError> {
    let start = ops.len();
    bit(ops, src, 0, t);
    let units = start..ops.len();
    let carry = ops.len();
    bit(ops, dst, 0, t + 1);
    ops.extend([
        RotlImm { reg: t, bits: 1 },
        XorReg { dst: t + 1, src: t },
        AddImm { reg: t + 1, imm: 1 },
    ]);
    bit(ops, t + 1, 2, t + 2);
    let setup = carry..ops.len();
    conditional(ops, dst, t + 2, 1);
    uncompute(ops, setup)?;
    ops.push(XorReg { dst, src: t });
    uncompute(ops, units)?;

    for i in 1..32 {
        let begin = ops.len();
        bit(ops, src, i, t);
        let setup = begin..ops.len();
        conditional(ops, dst, t, 1 << (i - 1));
        uncompute(ops, setup)?;
    }
    if subtract {
        ops[start..].reverse();
        for op in &mut ops[start..] {
            *op = op.invert()?;
        }
    }
    Ok(())
}
