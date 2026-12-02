//! Trusted (#751): a conservative mask of the bits that can be 1 in a term
//! of [`crate::backend_terms`], so that its `bin(BinOp::Or, a, b)` writes
//! `a | b` as `a ^ b` when no bit can be 1 in both (`a | b == a ^ b`
//! whenever `a & b == 0`).
//!
//! Each rule is a transfer function the Tier 3 certs prove with Z3
//! (`tests/certs/backend_disjoint_or.rs`): for every word `x` with `x &
//! !m == 0`, the operator's result stays inside the rule's mask.
//!
//! Invariant: for every R-MIR expression `e`, `possible_bits(expr(e))` is a
//! subset of `recant_backend`'s `select::patterns::possible_bits(e)`, so
//! every `|` the backend splits into two exclusive-ors is also an `^` here.

use crate::backend_terms::{T, bit_mask, op_code, term_range_step};
use recant_mir::ir::BinOp;

/// Single-pass bottom-up unsigned `(min, max, possible_bits)` bounds for `t`,
/// mutually tightening interval and sparse-bit information at every node so
/// stripped boolean forms (such as `!!(1 - (a & 1))`) keep their `1` mask.
pub(crate) fn term_bounds(t: &T) -> (u32, u32, u32) {
    let (lo, hi) = term_range_step(t, term_bounds);
    let s_bits = structural_bits(t);
    let bits = s_bits & bit_mask(hi);
    let hi = hi.min(bits);
    let bits = bits & bit_mask(hi);
    (lo.min(hi), hi, bits)
}

/// The bits that can be 1 in `t`: for every value of every atom,
/// `word(t) & !possible_bits(t) == 0`. Its structure, cut to the bits below
/// `term_max(t)` (a sum or a stripped `!!` that is 0 or 1 has mask 1).
pub(crate) fn possible_bits(t: &T) -> u32 {
    term_bounds(t).2
}

fn structural_bits(t: &T) -> u32 {
    match t {
        T::Const(k) => *k,
        T::Atom(_) | T::Sum(..) => u32::MAX,
        T::Not(_) => 1,
        T::Shift(_, _, 32..) => 0,
        T::Shift(true, a, k) => possible_bits(a) << *k,
        T::Shift(false, a, k) => possible_bits(a) >> *k,
        T::Rot(left, a, n) => match n.as_ref() {
            T::Const(n) if *left => possible_bits(a).rotate_left(*n & 31),
            T::Const(n) => possible_bits(a).rotate_right(*n & 31),
            _ => u32::MAX,
        },
        T::Xor(k, vs) => vs.iter().fold(*k, |acc, v| acc | possible_bits(v)),
        T::Bin(code, a, b) => {
            let (ma, mb) = (possible_bits(a), possible_bits(b));
            match *code {
                c if c == op_code(BinOp::And) => ma & mb,
                c if c == op_code(BinOp::Or) => ma | mb,
                c if c == op_code(BinOp::Lt) => 1,
                c if c == op_code(BinOp::Mul) => match (ma, mb) {
                    (0, _) | (_, 0) => 0,
                    (1, _) => mb,
                    (_, 1) => ma,
                    _ => u32::MAX,
                },
                _ => u32::MAX,
            }
        }
    }
}
