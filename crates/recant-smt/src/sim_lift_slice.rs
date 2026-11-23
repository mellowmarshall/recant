//! A slice loop's counter below the slice's length at the loop's top, in
//! the `lift-sim` certificate ([`crate::sim_lift`], #749).
//!
//! A loop over a read-only slice lifted in place (`crate::lift_load_loop`:
//! a counter `%i` from 0 by 1, leaving when its next value is the length
//! `%len`) loads `m[base + %i]` in its body. The relation the lifter states
//! at the top ([`recant_lift::relation::Header`]) gives `%i` and `%len` as
//! values but not that `%i <u %len`, so a segment from the top with `%i`
//! past the length reads past the slice: the claim that no run-time load
//! reads out of its array was refuted, though no run reaches that state.
//!
//! **The rule.** For each header whose LLVM block is such a loop and that
//! states both `%i` and `%len` as values ([`slice`]), the checker adds the
//! fact `%i <u %len` in two places of the query, as [`crate::sim_lift_even`]
//! does for an even phi:
//!
//! - an assumption of the segment from that top, and
//! - a claim at every arrival at that top (by its entry edge and by every
//!   back edge), of the LLVM values there.
//!
//! The fact is assumed only where it is also claimed, so it adds no trust:
//! `lift-sim` proves it by its own induction over the segments.
//! `lift_load_loop::counter` only chooses where the fact is stated; a wrong
//! choice can only make a claim fail.

use crate::llvm_bv::V;
use crate::llvm_ir::Func;
use crate::smtlib::app;
use recant_lift::relation::{Header, Holds};
use std::collections::HashMap;

/// The comment the query has where the rule applies: it is part of the
/// query text, so every other query stays as it was.
pub(crate) const SLICE_CLAIM: &str = "At the top of a loop over a read-only slice (a counter from 0 by 1 whose next value the exit compares with the slice's length), where the lifter states both the counter and the length, the counter is below the length: assumed by the segment from the top, claimed at every arrival there.";

/// The counter and the length of `f`'s block `block` when it is a loop
/// over a slice and `h` states both as values.
pub(crate) fn slice(f: &Func, block: usize, h: &Header) -> Option<(String, String)> {
    let c = crate::lift_load_loop::counter(f, block)?;
    let stated = |n: &str| h.holds.contains(&Holds::Value(n.to_string()));
    (stated(&c.i) && stated(&c.len)).then_some((c.i, c.len))
}

/// The facts at the top of `f`'s block `block` stated by `h`, on the LLVM
/// values `env`: each even phi's low bit 0 ([`crate::sim_lift_even`]),
/// then a slice loop's counter below its length (`false` where `env` has
/// no such value, which no run meets).
pub(crate) fn top_facts(
    f: &Func,
    block: usize,
    h: &Header,
    env: &HashMap<String, V>,
) -> Vec<String> {
    let mut out = crate::sim_lift_even::even(&crate::sim_lift_even::evens(f, block, h), env);
    if let Some((i, len)) = slice(f, block, h) {
        out.push(match (env.get(&i), env.get(&len)) {
            (Some(i), Some(len)) => app("bvult", &[&i.bits, &len.bits]),
            _ => "false".to_string(),
        });
    }
    out
}
