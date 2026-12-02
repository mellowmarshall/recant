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

use crate::backend_terms::{T, bit_mask, op_code, term_max};
use recant_mir::ir::BinOp;

/// Structural bit mask independent of `term_range`, used to tighten
/// `term_range`'s upper bound without recursion.
pub(crate) fn raw_possible_bits(t: &T) -> u32 {
    structural_bits(t, raw_possible_bits)
}

/// The bits that can be 1 in `t`: for every value of every atom,
/// `word(t) & !possible_bits(t) == 0`. Its structure, cut to the bits below
/// `term_max(t)` (a sum or a stripped `!!` that is 0 or 1 has mask 1).
pub(crate) fn possible_bits(t: &T) -> u32 {
    structural_bits(t, possible_bits) & bit_mask(term_max(t))
}

fn structural_bits(t: &T, child: fn(&T) -> u32) -> u32 {
    match t {
        T::Const(k) => *k,
        T::Atom(_) | T::Sum(..) => u32::MAX,
        T::Not(_) => 1,
        T::Shift(_, _, 32..) => 0,
        T::Shift(true, a, k) => child(a) << *k,
        T::Shift(false, a, k) => child(a) >> *k,
        T::Rot(left, a, n) => match n.as_ref() {
            T::Const(n) if *left => child(a).rotate_left(*n & 31),
            T::Const(n) => child(a).rotate_right(*n & 31),
            _ => u32::MAX,
        },
        T::Xor(k, vs) => vs.iter().fold(*k, |acc, v| acc | child(v)),
        T::Bin(code, a, b) => {
            let (ma, mb) = (child(a), child(b));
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
