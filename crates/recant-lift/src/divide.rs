//! `udiv` and `urem` as a reversible restoring division. A division is no
//! single R-MIR expression, so it is stepped: for each bit `i` of the
//! dividend `a`, from the top (`w - 1`) down, the partial remainder of the
//! bits above it, `R`, becomes
//!
//! ```text
//! S  = (R << 1) | ((a >> i) & 1)
//! c  = !(S < b)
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
//! **No carry.** Before step `i` the remainder is that of `a >> (i + 1)`,
//! so it is below `2^(w - 1 - i)`, and `S` below `2^(w - i)`: at `w = 32`
//! too, `S` fits in the word.
//!
//! **Division by zero** is immediate undefined behaviour in LLVM: the
//! steps give some word (every `c` is 1), and the checker states `b != 0`
//! as a precondition of the function (recant-smt `llvm_bv`). It is never
//! hidden: a run that divides by zero is outside the claim, by name.

use crate::llvm::Div;
use crate::ops::{self, Arg};
use crate::rules::{div_carry, div_end, div_step};
use crate::walk::update;
use recant_syntax::ast::{Expr, Stmt, UpdateOp};

/// A restoring division `a / b` (`Udiv`) or `a % b` (`Urem`) at width `w`
/// into the scratch ancillas `scratch` (at least `w`, each 0): the steps,
/// and the expression of the result after them. Each step and the end are
/// the rule table's templates (`crate::rules`).
pub fn divide(d: Div, w: u32, a: &Arg, b: &Arg, scratch: &[String]) -> (Vec<Stmt>, Expr) {
    // the remainder before step `i`: 0 above the top bit
    let before = |i: u32| match i + 1 {
        n if n >= w => ops::lit(0),
        n => ops::var(&scratch[n as usize]),
    };
    let steps = (0..w)
        .rev()
        .map(|i| {
            update(
                UpdateOp::Xor,
                &scratch[i as usize],
                div_step(i, a, b, before(i)),
            )
        })
        .collect();
    let carries = (0..w).map(|i| div_carry(i, a, b, before(i))).collect();
    (steps, div_end(d, carries, ops::var(&scratch[0])))
}
