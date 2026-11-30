//! The checker's `i128` productions (`crate::llvm_gate`, #964), written
//! apart from the lifter's (`recant_lift::gate_wide128`). Trusted code:
//! the three `i128` line shapes of `poly1305::clamp_r` at `opt-level=1`
//! (a `load`, an `and` with a constant, a `store`), each a production of
//! its kind's name (`load`, `binary`, `store`) so that kind's metadata and
//! name rules hold on it. Every other `i128` line matches no production.

use crate::llvm_gate::{def, lit, local, one, pow2, whole};
use crate::llvm_target::Target;

/// An integer of `i128` as LLVM prints it: digits with no leading zero
/// (`0` alone), after at most one `-` (never `-0`), in the signed range.
fn int128(s: &str) -> bool {
    let d = s.strip_prefix('-').unwrap_or(s);
    let digits = !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    let lead = !d.starts_with('0') || s == "0";
    digits && lead && s.parse::<i128>().is_ok()
}

/// `, ptr %p, align N`, whole.
fn at(t: Option<&[&str]>) -> bool {
    let read = || one(lit(one(lit(t?, ", ptr")?, local)?, ", align")?, pow2);
    whole(read())
}

/// `%v = load i128, ptr %p, align N`.
pub(crate) fn load(t: &[&str], _: Target) -> bool {
    at(def(t).and_then(|t| lit(t, "load i128")))
}

/// `%v = and i128 %a, C`, `C` a constant.
pub(crate) fn and(t: &[&str], _: Target) -> bool {
    let read = || one(lit(one(lit(def(t)?, "and i128")?, local)?, ",")?, int128);
    whole(read())
}

/// `store i128 %v, ptr %p, align N`.
pub(crate) fn store(t: &[&str], _: Target) -> bool {
    at(lit(t, "store i128").and_then(|t| one(t, local)))
}
