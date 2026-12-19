//! The checker's `define` production (`crate::llvm_gate`), written apart
//! from the lifter's (`recant_lift::gate_define`). Trusted code.
//!
//! `define` LINKAGE RESULT `@f(` [P (`, ` P)*] `)`
//! [`unnamed_addr`] [`#N`] [`personality ptr @rust_eh_personality`]
//! [`!dbg !N`] [`!guid !N`] `{`. LINKAGE: [`internal fastcc`] on x86-64 and
//! AArch64; `internal fastcc` or `dso_local` on RV32IM and Thumbv7em (#511,
//! #1129, #2249). RESULT: `void`,
//! `{ i8, i8 }`, `{ i16, i16 }`, `{ i32, i32 }`, [`noundef`] `zeroext i1`
//! (#1229: a `bool`), [`noundef`] `i64` (no `range`), or [`noundef`]
//! [`range(iK lo, hi)`] `iK`, `K` 8, 16 or 32, the range's type the
//! result's. P: `iK` [`noundef`] [`zeroext` for `i1`, `signext` for
//! `i8` and `i16` on x86-64, or `zeroext`/`signext` for those widths on
//! RV32IM; none for `i8`/`i16` on Thumbv7em or AArch64]
//! [`range(iK lo, hi)`] `%v` (`K` 1 to 64), or `i128 noundef %v` (#1011,
//! `crate::llvm_gate_wide128::param`), or `ptr`, then each attribute of
//! [`POINTER`] at most once in that order (`readonly` and `writeonly` not
//! both), then `%v`.

use crate::llvm_gate::{lit, local, nat, one, opt, pow2, range, whole, width};
use crate::llvm_target::Target;

/// A pointer parameter's attributes in LLVM's order, each with the tokens
/// of its operand (`N` a count, `A` an alignment).
const POINTER: [&str; 14] = [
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
    "dead_on_return",
    "dereferenceable ( N )",
    "initializes",
];

/// `t` after the pattern `p`: its words literal, `N` a count, `A` an
/// alignment, `a|b` either word, `"initializes"` one or more `(N, N)` pairs.
fn pattern<'a, 'b>(t: &'a [&'b str], p: &str) -> Option<&'a [&'b str]> {
    if p == "initializes" {
        let pair = |t: &'a [&'b str]| lit(one(lit(one(lit(t, "(")?, nat)?, ",")?, nat)?, ")");
        let mut t = pair(lit(t, "initializes (")?)?;
        while let Some(rest) = lit(t, ",") {
            t = pair(rest)?;
        }
        return lit(t, ")");
    }
    p.split(' ').try_fold(t, |t, w| match w {
        "N" => one(t, nat),
        "A" => one(t, pow2),
        _ if w.contains('|') => one(t, |s| w.split('|').any(|x| x == s)),
        _ => lit(t, w),
    })
}

fn param<'a, 'b>(t: &'a [&'b str], target: Target) -> Option<&'a [&'b str]> {
    if let Some(rest) = crate::llvm_gate_wide128::param(t) {
        return Some(rest);
    }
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
    // RV32IM's calling convention extends a narrow argument (#511)
    let t = match (w, target) {
        (1, _) => opt(t, "zeroext"),
        (8 | 16, Target::Riscv32) => lit(t, "zeroext").or_else(|| lit(t, "signext")).unwrap_or(t),
        (8 | 16, Target::X86_64) => opt(t, "signext"),
        (8 | 16, Target::Thumbv7em | Target::Aarch64) => t,
        _ => t,
    };
    let t = match range(t) {
        Some((k, rest)) if k == w => rest,
        Some(_) => return None,
        None => t,
    };
    one(t, local)
}

fn result<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    if let Some(t) = lit(t, "void")
        .or_else(|| lit(t, "{ i32 , i32 }"))
        .or_else(|| lit(t, "{ i16 , i16 }"))
        .or_else(|| lit(t, "{ i8 , i8 }"))
    {
        return Some(t);
    }
    let t = opt(t, "noundef");
    if let Some(t) = lit(t, "zeroext i1") {
        return Some(t);
    }
    let (k, t) = match range(t) {
        Some((k, rest)) => (Some(k), rest),
        None => (None, t),
    };
    let (w, t) = width(t)?;
    ((matches!(w, 8 | 16 | 32) && k.is_none_or(|k| k == w)) || (w == 64 && k.is_none()))
        .then_some(t)
}

/// A metadata number as LLVM prints it: `!N`.
pub(crate) fn numbered(s: &str) -> bool {
    s.strip_prefix('!').is_some_and(|n| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    })
}

/// `define ... {` (module doc).
pub(crate) fn define(t: &[&str], target: Target) -> bool {
    let read = || {
        let t = lit(t, "define")?;
        let t = match target {
            Target::X86_64 | Target::Aarch64 => opt(t, "internal fastcc"),
            Target::Riscv32 | Target::Thumbv7em => {
                lit(t, "internal fastcc").or_else(|| lit(t, "dso_local"))?
            }
        };
        let mut t = lit(one(result(t)?, crate::llvm_gate::global)?, "(")?;
        if let Some(rest) = lit(t, ")") {
            t = rest;
        } else {
            t = param(t, target)?;
            while let Some(rest) = lit(t, ",") {
                t = param(rest, target)?;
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
