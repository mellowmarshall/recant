//! Words: expression evaluation and the update operators on 32-bit words,
//! as core.bend's `eval` and `apply` (rules R-EXP, R-MUL, R-SHIFT, R-ROT).
//! A word is true when it is not zero.

use crate::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};

/// 1 for true, 0 for false (core.bend `b2w`).
fn b2w(b: bool) -> u32 {
    u32::from(b)
}

/// A shift by `k` bits; `k` of 32 or more gives 0 (core.bend `shlk`,
/// `shrk`; the right shift is logical).
fn shift(op: ShiftOp, w: u32, k: u32) -> u32 {
    match op {
        ShiftOp::Left => w.checked_shl(k).unwrap_or(0),
        ShiftOp::Right => w.checked_shr(k).unwrap_or(0),
    }
}

/// The value of `e`, reading values with `read`; `None` if `e` reads a
/// value that `read` does not give.
pub fn eval(e: &Expr, read: &impl Fn(Value) -> Option<u32>) -> Option<u32> {
    Some(match e {
        Expr::Lit(v) => *v,
        Expr::Val(v) => read(*v)?,
        Expr::Bin(op, a, b) => {
            let (a, b) = (eval(a, read)?, eval(b, read)?);
            match op {
                BinOp::Add => a.wrapping_add(b),
                BinOp::Sub => a.wrapping_sub(b),
                BinOp::Xor => a ^ b,
                BinOp::And => a & b,
                BinOp::Or => a | b,
                BinOp::Eq => b2w(a == b),
                BinOp::Lt => b2w(a < b),
                BinOp::Mul => a.wrapping_mul(b),
            }
        }
        Expr::Not(a) => b2w(eval(a, read)? == 0),
        Expr::Shift(op, a, k) => shift(*op, eval(a, read)?, *k),
    })
}

/// `h op k` (core.bend `apply`): the rotations turn `h` by the low 5 bits
/// of `k` (core.bend `amt`); left moves bit i to bit i + 1.
pub fn apply(op: UpdateOp, h: u32, k: u32) -> u32 {
    match op {
        UpdateOp::Add => h.wrapping_add(k),
        UpdateOp::Sub => h.wrapping_sub(k),
        UpdateOp::Xor => h ^ k,
        UpdateOp::Rotl => h.rotate_left(k & 31),
        UpdateOp::Rotr => h.rotate_right(k & 31),
    }
}
