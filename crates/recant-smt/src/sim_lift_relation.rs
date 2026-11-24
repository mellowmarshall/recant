//! The relation the lifter states at a loop's top, as the `lift-sim`
//! certificate reads it ([`crate::sim_lift`], [`recant_lift::relation`]):
//! the R-MIR words of the store on the LLVM values there, and the
//! branches the path took. A constant word (`Holds::Const`, a hoisted CRC
//! polynomial, #777) is assumed by the segment from the top and claimed
//! at every arrival there, like every other word of the relation. So is
//! a countdown (`Holds::Left`, #787): the countdown variable's word is the
//! slice's length less the word of the loop's counter, `rem = len - i`.
//!
//! **The counter** ([`counted`]). A header states `Count` at its counter
//! and nowhere else; or, for a countdown loop, no `Count`, its counter a
//! stated LLVM value (the counter phi) and one `Left` at another variable.
//! The checker's own count of the passes stays in the segments either way
//! (0 by the entry, one more by the back edge).

use crate::llvm_bv::V;
use crate::llvm_low64::Fact;
use crate::smtlib::{and, app, eq, extract, lit, zext};
use recant_lift::relation::{Header, Holds};
use std::collections::HashMap;

/// The claim's note when a header states a constant word.
pub(crate) const CONST_CLAIM: &str = "At the top of a loop where the lifter states a variable as a constant word (a polynomial set before the loop and not written in it), the variable holds that word: assumed by the segment from the top, claimed at every arrival there.";

/// The counter of `h` as `lift-sim` takes it (module doc), or why not.
pub(crate) fn counted(h: &Header) -> Result<(), String> {
    let at = |p: &dyn Fn(&Holds) -> bool| -> Vec<usize> {
        (0..h.holds.len()).filter(|i| p(&h.holds[*i])).collect()
    };
    let counts = at(&|x| *x == Holds::Count);
    let lefts = at(&|x| matches!(x, Holds::Left(_)));
    let value = matches!(h.holds.get(h.counter), Some(Holds::Value(_)));
    let ok = match (counts.as_slice(), lefts.as_slice()) {
        ([c], []) => *c == h.counter,
        ([], [r]) => *r != h.counter && value,
        _ => false,
    };
    match ok {
        true => Ok(()),
        false => Err(format!(
            "the relation at %{} gives its counter (variable {}) as {:?}, `Count` at {counts:?}",
            h.block,
            h.counter,
            h.holds.get(h.counter)
        )),
    }
}

/// The countdown's word: the length word `len` less the counter's word.
fn left(len: &str, counter: &str) -> String {
    app("bvsub", &[len, counter])
}

/// Each `Left` word of `words` (the store at `h`'s top, on the LLVM values
/// `env`, which hold every value `h` states) set from the length and the
/// counter's word there.
pub(crate) fn lefts(h: &Header, words: &mut [String], env: &HashMap<String, V>) {
    for (i, x) in h.holds.iter().enumerate() {
        if let Holds::Left(len) = x {
            words[i] = left(&word32(&env[len]), &words[h.counter]);
        }
    }
}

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
            Holds::Left(len) => match (env.get(len), words.get(h.counter)) {
                (Some(v), Some(c)) => eq(w, &left(&word32(v), c)),
                _ => "false".to_string(),
            },
        });
    }
    and(&out)
}
