//! Value bounds at loop tops, in the `lift-sim` certificate
//! ([`crate::sim_lift`], #797), for a division chain of fewer steps.
//!
//! The lifter runs a division by a constant `c` in `bits < w` restoring
//! steps when it bounds the dividend (recant-lift's `divide_bound`). Its
//! effect ([`crate::rmir_div`]) holds only where the encoder shows the
//! dividend at most `A'` (the guard), and a segment from a loop's top
//! knows nothing of the values the lifter states there
//! ([`recant_lift::relation::Header`]), so an accumulator `a` with `a' =
//! (a + byte) % c` would be any word at the top.
//!
//! **The rule.** When the structural check matched a chain of fewer steps
//! ([`crate::lift_struct::Found::has_short_div`]), for each value `v` a
//! header states, with a bound `B` below its width's largest word
//! ([`crate::llvm_div_bound`]), the checker adds the fact `zext(v) <= B`
//! in two places of the query, as [`crate::sim_lift_slice`] does:
//!
//! - an assumption of the segment from that top, and
//! - a claim at every arrival at that top (by its entry edge and by every
//!   back edge), of the LLVM values there.
//!
//! The fact is assumed only where it is also claimed, so it adds no trust:
//! `lift-sim` proves it by its own induction over the segments. The bound
//! table only chooses which facts are stated; a wrong bound can only make
//! a claim fail. With no such chain no fact is stated, so every other
//! query stays as it was; the gate is the structural result, not whether
//! chains run as their effect (`lift_with(.., None)` states the same).

use crate::llvm_bv::V;
use crate::llvm_div_bound::{Bounds, mask, table};
use crate::llvm_ir::{Func, Kind};
use crate::sim_lift_relation::word32;
use crate::smtlib::{app, lit};
use recant_lift::Lifted;
use recant_lift::relation::{Header, Holds};
use std::collections::HashMap;

/// The comment the query has where the rule applies: it is part of the
/// query text, so every other query stays as it was.
pub(crate) const DIV_CLAIM: &str = "Where the lifted program has a division chain of fewer steps than its width (its dividend bounded), at the top of every loop each LLVM value the lifter states there that has a bound below its width's largest word (the checker's own bounds in definition order) is at most that bound: assumed by the segment from the top, claimed at every arrival there.";

/// The bounds of the values of the reading `read` unrolled as `l` states
/// when the structural check of `l` matches a chain of fewer steps; else
/// none.
pub(crate) fn bounds(read: &Func, l: &Lifted) -> Option<Bounds> {
    let divides = read
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.kind, Kind::Bin { op, .. } if op == "udiv" || op == "urem"));
    if !divides || !crate::lift_struct::check(read, l).ok()?.has_short_div {
        return None;
    }
    Some(table(&crate::llvm_unroll::by(read, &l.unrolled).ok()?))
}

/// The facts at a loop's top stated by `h`, on the LLVM values `env`:
/// each stated value with a bound in `t` below its width's largest word
/// is at most it (`false` where `env` has no such value, which no run
/// meets). None with no table.
pub(crate) fn facts(t: Option<&Bounds>, h: &Header, env: &HashMap<String, V>) -> Vec<String> {
    let Some(t) = t else {
        return Vec::new();
    };
    h.holds
        .iter()
        .filter_map(|x| match x {
            Holds::Value(n) => Some((n, *t.get(n)?)),
            _ => None,
        })
        .filter_map(|(n, b)| match env.get(n) {
            Some(v) if v.w <= 32 && u64::from(b) < mask(v.w) => {
                Some(app("bvule", &[&word32(v), &lit(32, u64::from(b))]))
            }
            Some(_) => None,
            None => Some("false".to_string()),
        })
        .collect()
}
