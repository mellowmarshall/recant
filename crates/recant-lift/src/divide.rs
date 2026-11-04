//! `udiv` and `urem` as a reversible restoring division. A division is no
//! single R-MIR expression, so it is stepped: for each bit `i` of the
//! dividend `a`, from the top (`w - 1`) down, the partial remainder of the
//! bits above it, `R`, becomes
//!
//! ```text
//! S  = (R << 1) | ((a >> i) & 1)
//! c  = !(S < b)                    (| R >> 31 at w = 32: S's carry out)
//! R' = S - (b & (0 - c))
//! ```
//!
//! and `c` is bit `i` of the quotient. Each `R'` goes into its own zero
//! scratch ancilla (`R'` is no in-place update of `R`), so the steps are
//! reversible however lossy the division. The quotient is the or of the
//! carries (each an expression of the step's `R`), the remainder the last
//! `R'`. The caller copies the result into the value's own ancilla and
//! then emits the steps inverted ([`crate::embed::invert`]): every scratch
//! ancilla is 0 again, so the next division reuses them (compute, copy,
//! uncompute, in place of the division).
//!
//! **At w = 32** `S` can carry out of the word (`R` may reach `2^31` when
//! `b > 2^31`); then the true `S` is above `b`, so `c` is 1, and `S - b`
//! wraps to the true remainder. Below 32 the operands are zero-extended,
//! `S < 2^(w+1)`, and nothing carries.
//!
//! **Division by zero** is immediate undefined behaviour in LLVM: the
//! steps give some word (every `c` is 1), and the checker states `b != 0`
//! as a precondition of the function (recant-smt `llvm_bv`). It is never
//! hidden: a run that divides by zero is outside the claim, by name.

use crate::llvm::Div;
use crate::ops::{self, Arg};
use crate::walk::update;
use recant_syntax::ast::{BinOp, Expr, ShiftOp, Stmt, UpdateOp};

/// A restoring division `a / b` (`Udiv`) or `a % b` (`Urem`) at width `w`
/// into the scratch ancillas `scratch` (at least `w`, each 0): the steps,
/// and the expression of the result after them.
pub fn divide(d: Div, w: u32, a: &Arg, b: &Arg, scratch: &[String]) -> (Vec<Stmt>, Expr) {
    let bit = |i: u32| {
        let a = match i {
            0 => a.e.clone(),
            i => ops::shift(ShiftOp::Right, a.e.clone(), i),
        };
        ops::bin(BinOp::And, a, ops::lit(1))
    };
    // the remainder before step `i`: 0 above the top bit
    let before = |i: u32| match i + 1 {
        n if n >= w => ops::lit(0),
        n => ops::var(&scratch[n as usize]),
    };
    let shifted = |i: u32| ops::bin(BinOp::Or, ops::shift(ShiftOp::Left, before(i), 1), bit(i));
    let carry = |i: u32| {
        let ge = ops::not(ops::bin(BinOp::Lt, shifted(i), b.e.clone()));
        match w {
            32 => ops::bin(BinOp::Or, ops::shift(ShiftOp::Right, before(i), 31), ge),
            _ => ge,
        }
    };
    let mut steps = Vec::new();
    for i in (0..w).rev() {
        let take = ops::bin(
            BinOp::And,
            b.e.clone(),
            ops::bin(BinOp::Sub, ops::lit(0), carry(i)),
        );
        let r = ops::bin(BinOp::Sub, shifted(i), take);
        steps.push(update(UpdateOp::Xor, &scratch[i as usize], r));
    }
    let result = match d {
        Div::Urem => ops::var(&scratch[0]),
        Div::Udiv => (0..w)
            .map(|i| match i {
                0 => carry(0),
                i => ops::shift(ShiftOp::Left, carry(i), i),
            })
            .reduce(|x, y| ops::bin(BinOp::Or, x, y))
            .unwrap_or_else(|| ops::lit(0)),
    };
    (steps, result)
}
