//! The relation the lifter states at a loop's top, as the `lift-sim`
//! certificate reads it ([`crate::sim_lift`], [`recant_lift::relation`]):
//! the R-MIR words of the store on the LLVM values there, and the
//! branches the path took. A constant word (`Holds::Const`, a hoisted CRC
//! polynomial, #777) is assumed by the segment from the top and claimed
//! at every arrival there, like every other word of the relation.

use crate::llvm_bv::V;
use crate::llvm_low64::Fact;
use crate::smtlib::{and, app, eq, extract, lit, zext};
use recant_lift::relation::{Header, Holds};
use std::collections::HashMap;

/// The claim's note when a header states a constant word.
pub(crate) const CONST_CLAIM: &str = "At the top of a loop where the lifter states a variable as a constant word (a polynomial set before the loop and not written in it), the variable holds that word: assumed by the segment from the top, claimed at every arrival there.";

/// Does any header of `headers` state a constant word?
pub(crate) fn has_const(headers: &[Header]) -> bool {
    headers
        .iter()
        .any(|h| h.holds.iter().any(|x| matches!(x, Holds::Const(_))))
}

/// The facts of `h` on the LLVM values `env`: each branch the path took.
pub(crate) fn facts(h: &Header, env: &HashMap<String, V>) -> Vec<String> {
    h.facts
        .iter()
        .map(|(n, b)| match env.get(n) {
            Some(v) => eq(&v.bits, &lit(v.w, u64::from(*b))),
            None => "false".to_string(),
        })
        .collect()
}

/// A `Bool`: the R-MIR `words` are the store `h` states on the LLVM values
/// `env`, the loop's counter `count` (none: no count is right there).
pub(crate) fn word32(v: &V) -> String {
    if v.w > 32 {
        extract(31, 0, &v.bits)
    } else {
        zext(32 - v.w, &v.bits)
    }
}

pub(crate) fn related(
    h: &Header,
    words: &[String],
    env: &HashMap<String, V>,
    count: Option<&str>,
    bounds: &HashMap<String, Fact>,
) -> String {
    let mut out = facts(h, env);
    for (x, w) in h.holds.iter().zip(words) {
        out.push(match x {
            Holds::Value(n) => match env.get(n) {
                Some(v) if v.w > 32 => match bounds.get(n) {
                    Some(&Fact::Below(m)) => and(&[
                        eq(&zext(32, w), &v.bits),
                        app("bvule", &[&v.bits, &lit(v.w, u64::from(m))]),
                    ]),
                    Some(Fact::Low) | None => "false".to_string(),
                },
                Some(v) => eq(w, &zext(32 - v.w, &v.bits)),
                None => "false".to_string(),
            },
            Holds::Zero => eq(w, &lit(32, 0)),
            Holds::Const(k) => eq(w, &lit(32, u64::from(*k))),
            Holds::Count => count.map_or_else(|| "false".to_string(), |c| eq(w, c)),
            Holds::Any => "true".to_string(),
        });
    }
    and(&out)
}
