//! The checker's `i128` productions (`crate::llvm_gate`, #964), written
//! apart from the lifter's (`recant_lift::gate_wide128`). Trusted code:
//! the `i128` line shapes of `poly1305::clamp_r`, `poly1305::limbs`
//! (#1011) and `poly1305::mac` (#1017) at `opt-level=1` (a `load`, an
//! `and` with a constant, a `store`, an `lshr` or a `shl [nuw] [nsw]` by a
//! constant from 0 to 127, a `trunc` to `i64`, a `zext` of an `i64`, an
//! `or [disjoint]` or an `add` of two locals), each a production of its
//! kind's name (`load`, `binary`, `cast`, `store`) so that kind's metadata
//! and name rules hold on it, and the parameter `i128 noundef %v`
//! (`crate::llvm_gate_define`). Every other `i128` line (a shift by a
//! value or by 128 or more, `ashr`, `mul`, `sub`, an `add` with flags, a
//! return, ...) matches no production.

use crate::llvm_gate::{def, lit, local, nat, one, opt, pow2, whole};
use crate::llvm_target::Target;

/// An integer of `i128` as LLVM prints it: digits with no leading zero
/// (`0` alone), after at most one `-` (never `-0`), in the signed range.
pub(crate) fn int128(s: &str) -> bool {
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

/// A shift amount from 0 to 127 as LLVM prints it.
fn shift(s: &str) -> bool {
    nat(s) && s.parse::<u32>().is_ok_and(|k| k < 128)
}

/// `%v = lshr i128 %a, K`, `K` from 0 to 127 as LLVM prints it.
pub(crate) fn lshr(t: &[&str], _: Target) -> bool {
    let read = || one(lit(one(lit(def(t)?, "lshr i128")?, local)?, ",")?, shift);
    whole(read())
}

/// `%v = ashr i128 %a, K`, `K` from 0 to 127 as LLVM prints it.
pub(crate) fn ashr(t: &[&str], _: Target) -> bool {
    let read = || one(lit(one(lit(def(t)?, "ashr i128")?, local)?, ",")?, shift);
    whole(read())
}

/// `%v = shl [nuw] [nsw] i128 %a, K`, `K` from 0 to 127.
pub(crate) fn shl(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "shl")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, shift)
    };
    whole(read())
}

/// `%v = or [disjoint] i128 %a, %b`.
pub(crate) fn or(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(lit(def(t)?, "or")?, "disjoint");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, local)
    };
    whole(read())
}

/// `%v = add [nuw] [nsw] i128 %a, (%b | C)`.
pub(crate) fn add(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "add")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, |s| {
            local(s) || int128(s)
        })
    };
    whole(read())
}

/// `%v = mul [nuw] [nsw] i128 %a, (%b | C)`.
pub(crate) fn mul(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "mul")?, "nuw"), "nsw");
        one(lit(one(lit(t, "i128")?, local)?, ",")?, |s| {
            local(s) || int128(s)
        })
    };
    whole(read())
}

/// `%v = icmp ult i128 %a, C`, `C` a constant.
pub(crate) fn icmp(t: &[&str], _: Target) -> bool {
    let read = || {
        one(
            lit(one(lit(def(t)?, "icmp ult i128")?, local)?, ",")?,
            int128,
        )
    };
    whole(read())
}

/// `%v = zext i64 %a to i128`.
pub(crate) fn zext(t: &[&str], _: Target) -> bool {
    let read = || lit(one(lit(def(t)?, "zext i64")?, local)?, "to i128");
    whole(read())
}

/// `%v = sext i32|i64 %a to i128`.
pub(crate) fn sext(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "sext")?;
        let t = one(t, |s| s == "i64" || s == "i32")?;
        lit(one(t, local)?, "to i128")
    };
    whole(read())
}

/// `%v = trunc [nuw] [nsw] i128 %a to i32|i64`.
pub(crate) fn trunc(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(opt(lit(def(t)?, "trunc")?, "nuw"), "nsw");
        let t = lit(one(lit(t, "i128")?, local)?, "to")?;
        one(t, |s| s == "i64" || s == "i32")
    };
    whole(read())
}

/// The parameter `i128 noundef %v`: the tokens after it.
pub(crate) fn param<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    one(lit(t, "i128 noundef")?, local)
}
