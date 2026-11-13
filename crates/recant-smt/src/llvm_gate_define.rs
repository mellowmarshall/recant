//! The checker's `define` production (`crate::llvm_gate`), written apart
//! from the lifter's (`recant_lift::gate_define`). Trusted code.
//!
//! `define` [`internal fastcc`] RESULT `@f(` [P (`, ` P)*] `)`
//! [`unnamed_addr`] [`#N`] [`personality ptr @rust_eh_personality`]
//! [`!dbg !N`] [`!guid !N`] `{`. RESULT: `void`, `{ i32, i32 }`, or [`noundef`]
//! [`range(iK lo, hi)`] `iK`, `K` 8, 16 or 32, the range's type the
//! result's. P: `iK` [`noundef`] [`zeroext`, only `i1`] [`range(iK lo,
//! hi)`] `%v` (`K` 1 to 64), or `ptr`, then each attribute of
//! [`POINTER`] at most once in that order (`readonly` and `writeonly` not
//! both), then `%v`.

use crate::llvm_gate::{lit, local, nat, one, opt, pow2, range, whole, width};

/// A pointer parameter's attributes in LLVM's order, each with the tokens
/// of its operand (`N` a count, `A` an alignment).
const POINTER: [&str; 13] = [
    "dead_on_unwind",
    "noalias",
    "nofree",
    "noundef",
    "nonnull",
    "writable",
    "readonly",
    "writeonly",
    "sret ( [ N x i8 ] )",
    "align A",
    "captures ( none|address )",
    "dereferenceable ( N )",
    "initializes ( ( N , N ) )",
];

/// `t` after the pattern `p`: its words literal, `N` a count, `A` an
/// alignment, `a|b` either word.
fn pattern<'a, 'b>(t: &'a [&'b str], p: &str) -> Option<&'a [&'b str]> {
    p.split(' ').try_fold(t, |t, w| match w {
        "N" => one(t, nat),
        "A" => one(t, pow2),
        _ if w.contains('|') => one(t, |s| w.split('|').any(|x| x == s)),
        _ => lit(t, w),
    })
}

fn param<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    if let Some(mut t) = lit(t, "ptr") {
        let mut readonly = false;
        for p in POINTER {
            if p == "writeonly" && readonly {
                continue;
            }
            if let Some(rest) = pattern(t, p) {
                readonly |= p == "readonly";
                t = rest;
            }
        }
        return one(t, local);
    }
    let (w, t) = width(t)?;
    let t = opt(t, "noundef");
    let t = if w == 1 { opt(t, "zeroext") } else { t };
    let t = match range(t) {
        Some((k, rest)) if k == w => rest,
        Some(_) => return None,
        None => t,
    };
    one(t, local)
}

fn result<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    if let Some(t) = lit(t, "void").or_else(|| lit(t, "{ i32 , i32 }")) {
        return Some(t);
    }
    let t = opt(t, "noundef");
    let (k, t) = match range(t) {
        Some((k, rest)) => (Some(k), rest),
        None => (None, t),
    };
    let (w, t) = width(t)?;
    (matches!(w, 8 | 16 | 32) && k.is_none_or(|k| k == w)).then_some(t)
}

/// A metadata number as LLVM prints it: `!N`.
pub(crate) fn numbered(s: &str) -> bool {
    s.strip_prefix('!').is_some_and(|n| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    })
}

/// `define ... {` (module doc).
pub(crate) fn define(t: &[&str]) -> bool {
    let read = || {
        let t = opt(lit(t, "define")?, "internal fastcc");
        let mut t = lit(one(result(t)?, crate::llvm_gate::global)?, "(")?;
        if let Some(rest) = lit(t, ")") {
            t = rest;
        } else {
            t = param(t)?;
            while let Some(rest) = lit(t, ",") {
                t = param(rest)?;
            }
            t = lit(t, ")")?;
        }
        let t = opt(t, "unnamed_addr");
        let t = one(t, crate::llvm_gate::group).unwrap_or(t);
        let t = opt(t, "personality ptr @rust_eh_personality");
        let t = ["!dbg", "!guid"].iter().fold(t, |t, kind| {
            one(t, |s| s == *kind)
                .and_then(|r| one(r, numbered))
                .unwrap_or(t)
        });
        lit(t, "{")
    };
    whole(read())
}
