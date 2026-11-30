//! The checker's `i128` productions (`crate::llvm_gate`, #964), written
//! apart from the lifter's (`recant_lift::gate_wide128`). Trusted code:
//! the `i128` line shapes of `poly1305::clamp_r` and `poly1305::limbs` at
//! `opt-level=1` (#1011) (a `load`, an `and` with a constant, a `store`,
//! an `lshr` by a constant from 0 to 127, a `trunc` to `i64`), each a
//! production of its kind's name (`load`, `binary`, `cast`, `store`) so
//! that kind's metadata and name rules hold on it, and the parameter
//! `i128 noundef %v` (`crate::llvm_gate_define`). Every other `i128` line
//! (a shift by a value or by 128 or more, `ashr`, `mul`, a return, ...)
//! matches no production.

use crate::llvm_gate::{def, lit, local, nat, one, opt, pow2, whole};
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

/// `%v = lshr i128 %a, K`, `K` from 0 to 127 as LLVM prints it.
pub(crate) fn lshr(t: &[&str], _: Target) -> bool {
    let shift = |s: &str| nat(s) && s.parse::<u32>().is_ok_and(|k| k < 128);
    let read = || one(lit(one(lit(def(t)?, "lshr i128")?, local)?, ",")?, shift);
    whole(read())
}

/// `%v = trunc [nuw] [nsw] i128 %a to i64`.
pub(crate) fn trunc(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "trunc")?, "nuw"), "nsw");
        lit(one(lit(t, "i128")?, local)?, "to i64")
    };
    whole(read())
}

/// The parameter `i128 noundef %v`: the tokens after it.
pub(crate) fn param<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    one(lit(t, "i128 noundef")?, local)
}
