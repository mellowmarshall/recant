//! A phi even at a loop's top, in the `lift-sim` certificate
//! ([`crate::sim_lift`], #551).
//!
//! The lifter lifts `lshr i32 u, 1` in a loop's body as the rotation
//! `x rotr= 1` where the phi `u` is even at the loop's top: every edge into
//! the loop is taken only when `u`'s value there is even
//! ([`crate::llvm_summary::even_at_top`]; `gcd`'s first loop, `bb6`). The
//! rotation is the shift only on an even word. The relation the lifter
//! states at the top ([`recant_lift::relation::Header`]) does not say that
//! `u` is even, so a segment from the top with `u` odd was refuted, though
//! no run reaches that state (#551's measurement).
//!
//! **The rule.** For each header whose LLVM block has such phis, and for
//! each one the header states as a value ([`evens`]), the checker adds the
//! fact "its low bit is 0" ([`even`]) in two places of the query:
//!
//! - an assumption of the segment from that top, and
//! - a claim at every arrival at that top (by its entry edge and by every
//!   back edge), of the LLVM values there.
//!
//! The fact is assumed only where it is also claimed, so it adds no trust:
//! `lift-sim` proves it by its own induction over the segments (each
//! arrival proves it from the arriving segment's path, where the edge's
//! branch is in the guard). `even_at_top` only chooses where the fact is
//! stated; a wrong choice can only make a claim fail. `lift-struct` takes
//! the same fact from `even_at_top`'s reading of the branches.

use crate::llvm_bv::V;
use crate::llvm_ir::Func;
use crate::smtlib::{eq, extract, lit};
use recant_lift::relation::{Header, Holds};
use std::collections::HashMap;

/// The comment the query has where the rule applies: it is part of the
/// query text, so every other query stays as it was.
pub(crate) const EVEN_CLAIM: &str = "At the top of a loop whose LLVM block has a phi even at its top (every edge into the block taken only when the phi's value is even), each such phi the lifter states there has its low bit 0: assumed by the segment from the top, claimed at every arrival there.";

/// The phis of `f`'s block `block` that are even at its top and that `h`
/// states as values there, in the block's order.
pub(crate) fn evens(f: &Func, block: usize, h: &Header) -> Vec<String> {
    crate::llvm_summary::even_at_top(f, block)
        .into_iter()
        .filter(|p| h.holds.contains(&Holds::Value(p.clone())))
        .collect()
}

/// The fact on the LLVM values `env`: each of `names` has its low bit 0
/// (`false` where `env` has no such value, which no run meets).
pub(crate) fn even(names: &[String], env: &HashMap<String, V>) -> Vec<String> {
    names
        .iter()
        .map(|n| match env.get(n) {
            Some(v) => eq(&extract(0, 0, &v.bits), &lit(1, 0)),
            None => "false".to_string(),
        })
        .collect()
}
