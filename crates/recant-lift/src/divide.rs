//! `udiv` and `urem` as reversible steps. A division is no single R-MIR
//! expression unless its divisor is a constant power of two (a shift or a
//! mask), or, at 16 bits or fewer, a constant whose reciprocal's product
//! fits in the word (a multiply and a shift, [`crate::rules::div_const`]):
//! then it is one, with no step and no scratch.
//!
//! Any other divisor `b` is a restoring division in place on two scratch
//! ancillas, the remainder `R` and the quotient `Q` (both 0 before): `R ^=
//! a`, then for each bit `i` from the top (`w - 1`) down
//!
//! ```text
//! Q ^= ((R >> i) < b) << i ^ 2^i     (bit i of the quotient: R >= b 2^i)
//! R -= b * (Q & 2^i)                 (b 2^i taken when it is set)
//! ```
//!
//! No update reads the word it changes, so each is reversible. Before step
//! `i`, `R` is `a` less the quotient's bits above `i` times `b`, so it is
//! below `b * 2^(i + 1)`, and the carry is bit `i` of `a / b`. The compare
//! shifts `R` down, never `b` up, so nothing carries out of the word, and
//! `b 2^i` is taken only when it is at most `R`. After the last step `R`
//! is the remainder and `Q` the quotient. The caller copies the result
//! into the value's own ancilla and then emits the steps inverted
//! ([`crate::embed::invert`]): both scratch ancillas are 0 again, so the
//! next division reuses them (compute, copy, uncompute, in place of the
//! division). Two scratch words, where one per bit spilled the store.
//!
//! **Fewer steps** (#797). With a constant divisor `c` and a dividend at
//! most `A` ([`crate::divide_bound`]), the quotient is below `2^bits` for
//! `bits` the length of `A / c` (at least 1): its bits from `bits` up are
//! 0, so before step `bits - 1` `R` is `a` itself, below `c * 2^bits`, and
//! the steps from `bits - 1` down give the same `Q` and `R`. The chain is
//! then the load and those `bits` steps; with no bound it is all `w`, as
//! before.
//!
//! **Division by zero** is immediate undefined behaviour in LLVM: the
//! steps give some word (every carry is 1), and the checker states `b !=
//! 0` as a precondition of the function (recant-smt `llvm_bv`). It is never
//! hidden: a run that divides by zero is outside the claim, by name.

use crate::llvm::Div;
use crate::ops::{self, Arg};
use crate::rules::{div_carry, div_const, div_end, div_load, div_take};
use crate::walk::update;
use recant_syntax::ast::{Expr, Stmt, UpdateOp};

/// The division `a / b` (`Udiv`) or `a % b` (`Urem`) at width `w`: the
/// steps, on the scratch ancillas `scratch` gives by index (each 0, asked
/// for only when there are steps: 0 the remainder, 1 the quotient), and
/// the expression of the result after them. Each step and the end are the
/// rule table's templates (`crate::rules`).
pub fn divide(
    d: Div,
    w: u32,
    a: &Arg,
    b: &Arg,
    scratch: impl FnMut(usize) -> String,
) -> (Vec<Stmt>, Expr) {
    divide_under(d, (w, None), a, b, scratch)
}

/// [`divide`] with the dividend at most `amax` where that is known
/// ([`crate::divide_bound`]): fewer steps by a constant divisor.
pub fn divide_under(
    d: Div,
    (w, amax): (u32, Option<u32>),
    a: &Arg,
    b: &Arg,
    mut scratch: impl FnMut(usize) -> String,
) -> (Vec<Stmt>, Expr) {
    if let Some(e) = b.k.and_then(|c| div_const(d, w, a, c)) {
        return (Vec::new(), e);
    }
    let bits = crate::divide_bound::bits(w, amax, b.k);
    let (r, q) = (scratch(0), scratch(1));
    let mut steps = vec![update(UpdateOp::Xor, &r, div_load(a))];
    for i in (0..bits).rev() {
        steps.push(update(UpdateOp::Xor, &q, div_carry(i, b, ops::var(&r))));
        steps.push(update(UpdateOp::Sub, &r, div_take(i, b, ops::var(&q))));
    }
    (steps, div_end(d, ops::var(&q), ops::var(&r)))
}
