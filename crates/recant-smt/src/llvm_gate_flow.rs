//! The checker's control productions (`crate::llvm_gate`), written apart
//! from the lifter's (`recant_lift::gate_flow`). Trusted code: labels, the
//! closing `}`, `phi`, the terminators, and the calls with no result
//! (`llvm.assume`, a noalias scope, a panic).

use crate::llvm_gate::{def, global, int_of, lit, local, nat, one, opt, pow2, value, whole, width};
use crate::llvm_gate_define::numbered;
use crate::llvm_target::Target;

/// `name:` at column 0 (the lexer's label token).
pub(crate) fn label(t: &[&str], _: Target) -> bool {
    matches!(t, [l] if l.len() > 1 && l.ends_with(':'))
}

/// `}` at column 0.
pub(crate) fn end(t: &[&str], _: Target) -> bool {
    t == ["}"]
}

/// A line with no token (white space alone, or a comment).
pub(crate) fn blank(t: &[&str], _: Target) -> bool {
    t.is_empty()
}

/// `%v = phi T [ v, %l ] (, [ v, %l ])*`: `T` an integer type (a value is
/// one token of it, or `poison`) or `ptr` (a local name).
pub(crate) fn phi(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "phi")?;
        let (w, mut t) = match lit(t, "ptr") {
            Some(rest) => (None, rest),
            None => width(t).map(|(w, rest)| (Some(w), rest))?,
        };
        let mut first = true;
        loop {
            if !first {
                match lit(t, ",") {
                    Some(rest) => t = rest,
                    None => return Some(t),
                }
            }
            first = false;
            let rest = lit(t, "[")?;
            let rest = match w {
                Some(w) => value(rest, w)
                    .or_else(|| lit(rest, "poison"))
                    .or_else(|| lit(rest, "undef"))?,
                // a pointer, a constant global table, or `null` (#1031, `crate::llvm_fixed`)
                None => lit(rest, "null").or_else(|| one(rest, |s| local(s) || global(s)))?,
            };
            t = lit(one(lit(rest, ",")?, local)?, "]")?;
        }
    };
    whole(read())
}

/// `tail call void @llvm.assume(i1 %c)`.
pub(crate) fn assume(t: &[&str], _: Target) -> bool {
    whole(lit(t, "tail call void @llvm.assume ( i1").and_then(|t| lit(one(t, local)?, ")")))
}

/// `tail call void @llvm.experimental.noalias.scope.decl(metadata !N)`.
pub(crate) fn scope(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(
            t,
            "tail call void @llvm.experimental.noalias.scope.decl ( metadata",
        )?;
        lit(one(t, numbered)?, ")")
    };
    whole(read())
}

/// A panic's argument: `iP noundef [range(iP lo, hi)] %v|N` (a `usize`, `iP`
/// the target's: #511, #1458); `i8 noundef [zeroext] N` (`assert_failed`'s
/// kind); `ptr noundef nonnull @g` or `ptr [noundef] nonnull inttoptr (iP N
/// to ptr)` (the one constant expression of a real line); `ptr noalias nofree
/// noundef [nonnull] readonly [align N] captures(address, read_provenance)
/// [dereferenceable(N)] @g`.
fn argument<'a, 'b>(t: &'a [&'b str], target: Target) -> Option<&'a [&'b str]> {
    let ty = target.usize_type();
    if let Some(t) = lit(t, &format!("{ty} noundef")) {
        let t = match crate::llvm_gate::range(t) {
            Some((k, rest)) if k == target.bits() => rest,
            Some(_) => return None,
            None => t,
        };
        return one(t, |s| local(s) || int_of(s, target.bits()));
    }
    if let Some(t) = lit(t, "i8 noundef") {
        return one(opt(t, "zeroext"), |s| int_of(s, 8));
    }
    if let Some(t) = lit(t, "ptr noundef nonnull") {
        let cast = format!("inttoptr ( {ty}");
        return one(t, global).or_else(|| lit(one(lit(t, &cast)?, nat)?, "to ptr )"));
    }
    if let Some(t) = lit(t, &format!("ptr nonnull inttoptr ( {ty}")) {
        return lit(one(t, nat)?, "to ptr )");
    }
    let t = lit(
        opt(lit(t, "ptr noalias nofree noundef")?, "nonnull"),
        "readonly",
    )?;
    let t = lit(t, "align").and_then(|r| one(r, pow2)).unwrap_or(t);
    let t = lit(t, "captures ( address , read_provenance )")?;
    let t = lit(t, "dereferenceable (")
        .and_then(|r| lit(one(r, nat)?, ")"))
        .unwrap_or(t);
    one(t, global)
}

/// `[tail] call void @f(args) #N`: `@f` no intrinsic (the reader takes it
/// only when `@f` is `noreturn`; `crate::llvm_gate_module` gates its
/// `declare`).
pub(crate) fn panic(t: &[&str], target: Target) -> bool {
    let read = || {
        let callee = |s: &str| {
            s.strip_prefix('@')
                .is_some_and(|n| !n.starts_with("llvm.") && n != "rust_eh_personality")
        };
        let mut t = lit(one(lit(opt(t, "tail"), "call void")?, callee)?, "(")?;
        if let Some(rest) = lit(t, ")") {
            t = rest;
        } else {
            t = argument(t, target)?;
            while let Some(rest) = lit(t, ",") {
                t = argument(rest, target)?;
            }
            t = lit(t, ")")?;
        }
        one(t, crate::llvm_gate::group)
    };
    whole(read())
}

/// A debug record's location: `iK v`, `ptr %v`, or `undef`/`poison`.
fn located<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    let undefined = |s: &str| matches!(s, "undef" | "poison");
    if let Some(t) = lit(t, "ptr") {
        return one(t, |s| local(s) || global(s) || undefined(s));
    }
    if let Some(t) = lit(t, "i128") {
        return one(t, |s| {
            local(s) || crate::llvm_gate_wide128::int128(s) || undefined(s)
        });
    }
    let (w, t) = width(t)?;
    value(t, w).or_else(|| one(t, undefined))
}

/// Items `item` apart by commas, at least one.
fn items<'a, 'b>(
    t: &'a [&'b str],
    item: &dyn Fn(&'a [&'b str]) -> Option<&'a [&'b str]>,
) -> Option<&'a [&'b str]> {
    let mut t = item(t)?;
    while let Some(rest) = lit(t, ",") {
        t = item(rest)?;
    }
    Some(t)
}

/// The DWARF expression/type words rustc emits in `DIExpression(...)`.
pub(crate) const DW_WORDS: [&str; 22] = [
    "DW_ATE_signed",
    "DW_ATE_unsigned",
    "DW_OP_LLVM_arg",
    "DW_OP_LLVM_convert",
    "DW_OP_LLVM_fragment",
    "DW_OP_and",
    "DW_OP_consts",
    "DW_OP_constu",
    "DW_OP_deref",
    "DW_OP_gt",
    "DW_OP_lt",
    "DW_OP_minus",
    "DW_OP_mul",
    "DW_OP_not",
    "DW_OP_or",
    "DW_OP_plus",
    "DW_OP_plus_uconst",
    "DW_OP_shl",
    "DW_OP_shr",
    "DW_OP_shra",
    "DW_OP_stack_value",
    "DW_OP_xor",
];

/// `#dbg_value(L, !N, !DIExpression(E, ...), !N)` or `#dbg_declare(...)`,
/// four spaces in: `L` a
/// location or `!DIArgList(L, ...)`, `E` a `DW_` word or a count. The
/// reading skips it (it describes the code).
pub(crate) fn debug(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(t, "#dbg_value (").or_else(|| lit(t, "#dbg_declare ("))?;
        let t = located(t).or_else(|| lit(items(lit(t, "!DIArgList (")?, &located)?, ")"))?;
        let t = lit(one(lit(t, ",")?, numbered)?, ", !DIExpression (")?;
        let operation = |t| one(t, |s: &str| nat(s) || DW_WORDS.contains(&s));
        let t = lit(t, ")").or_else(|| lit(items(t, &operation)?, ")"))?;
        lit(one(lit(t, ",")?, numbered)?, ")")
    };
    whole(read())
}

/// `br i1 %c, label %a, label %b` (`%c` also `true` or `false`: an
/// inlined `i1` argument, #1025, which `crate::llvm_fixed` walks), or
/// `br label %a`.
pub(crate) fn br(t: &[&str], _: Target) -> bool {
    let two = || {
        let flag = |s: &str| local(s) || matches!(s, "true" | "false");
        let t = one(lit(t, "br i1")?, flag)?;
        let t = one(lit(t, ", label")?, local)?;
        one(lit(t, ", label")?, local)
    };
    whole(two()) || whole(lit(t, "br label").and_then(|t| one(t, local)))
}

/// `ret void`, `ret iK %v` (`K` 1 (#1229: a `zeroext i1` result), 8, 16,
/// 32 or 64), or `ret { iW, iW } %v` (`W` 8, 16 or 32).
pub(crate) fn ret(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(t, "ret")?;
        if let Some(rest) = lit(t, "void") {
            return Some(rest);
        }
        let t = match width(t) {
            Some((1 | 8 | 16 | 32 | 64, rest)) => rest,
            Some(_) => return None,
            None => lit(t, "{ i32 , i32 }")
                .or_else(|| lit(t, "{ i16 , i16 }"))
                .or_else(|| lit(t, "{ i8 , i8 }"))?,
        };
        one(t, local)
    };
    whole(read())
}

/// `unreachable`.
pub(crate) fn unreachable(t: &[&str], _: Target) -> bool {
    t == ["unreachable"]
}

/// `switch iK %v, label %def [` (`K` 8, 16 or 32).
pub(crate) fn switch_head(t: &[&str], _: Target) -> bool {
    let parse = || {
        let rest = lit(t, "switch")?;
        let (w, rest) = width(rest)?;
        if !matches!(w, 8 | 16 | 32) {
            return None;
        }
        let rest = one(rest, local)?;
        let rest = lit(rest, ", label")?;
        let rest = one(rest, local)?;
        lit(rest, "[")
    };
    whole(parse())
}

/// `iK C, label %tgt` inside a multi-line `switch` (`K` 8, 16 or 32).
pub(crate) fn switch_case(t: &[&str], _: Target) -> bool {
    let parse = || {
        let (w, rest) = width(t)?;
        if !matches!(w, 8 | 16 | 32) {
            return None;
        }
        let rest = one(rest, |s| int_of(s, w))?;
        let rest = lit(rest, ", label")?;
        one(rest, local)
    };
    whole(parse())
}

/// `]` closing a multi-line `switch`.
pub(crate) fn switch_end(t: &[&str], _: Target) -> bool {
    t == ["]"]
}
