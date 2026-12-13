//! The checker's integer productions (`crate::llvm_gate`), written apart
//! from the lifter's (`recant_lift::gate_int`). Trusted code. Each value
//! operand is ONE token of its type (`crate::llvm_gate::value`).

use crate::llvm_gate::{def, lit, local, one, opt, range, value, whole, width};
use crate::llvm_target::Target;

/// The binary opcodes and the flags each takes, in LLVM's order.
const BINARY: [(&str, &[&str]); 13] = [
    ("add", &["nuw", "nsw"]),
    ("sub", &["nuw", "nsw"]),
    ("mul", &["nuw", "nsw"]),
    ("shl", &["nuw", "nsw"]),
    ("lshr", &["exact"]),
    ("ashr", &[]),
    ("udiv", &[]),
    ("sdiv", &[]),
    ("urem", &[]),
    ("srem", &[]),
    ("and", &[]),
    ("or", &["disjoint"]),
    ("xor", &[]),
];

/// The `icmp` predicates.
const PREDICATES: [&str; 10] = [
    "eq", "ne", "ugt", "uge", "ult", "ule", "sgt", "sge", "slt", "sle",
];

/// The casts and their flags; only `trunc` makes the result narrower.
const CASTS: [(&str, &[&str]); 3] = [
    ("zext", &["nneg"]),
    ("sext", &[]),
    ("trunc", &["nuw", "nsw"]),
];

/// `t` after an opcode of `table` and its flags, with the opcode.
fn opcode<'a, 'b>(
    t: &'a [&'b str],
    table: &[(&'static str, &'static [&'static str])],
) -> Option<(&'static str, &'a [&'b str])> {
    let (h, rest) = t.split_first()?;
    let (op, flags) = table.iter().find(|(o, _)| o == h)?;
    Some((op, flags.iter().fold(rest, |t, f| opt(t, f))))
}

/// `iK a, b`: two values of one type.
fn pair<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    let (w, t) = width(t)?;
    value(lit(value(t, w)?, ",")?, w)
}

/// `%v = OP FLAGS iK a, b`.
pub(crate) fn binary(t: &[&str], _: Target) -> bool {
    whole(
        def(t)
            .and_then(|t| opcode(t, &BINARY))
            .and_then(|(_, t)| pair(t)),
    )
}

/// `%v = icmp [samesign] PRED iK a, b`, `ptr %a, %b`, or `eq`/`ne` `ptr
/// %a, null`.
pub(crate) fn icmp(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = opt(lit(def(t)?, "icmp")?, "samesign");
        let pred = t.first().copied()?;
        let t = one(t, |s| PREDICATES.contains(&s))?;
        match lit(t, "ptr") {
            // `eq`/`ne` against `null` (#1031, `crate::llvm_fixed`)
            Some(t) => {
                let t = lit(one(t, local)?, ",")?;
                match lit(t, "null") {
                    Some(rest) if pred == "eq" || pred == "ne" => Some(rest),
                    _ => one(t, local),
                }
            }
            None => pair(t),
        }
    };
    whole(read())
}

/// `%v = select i1 %c, iK a, iK b` (an arm also `undef`, #1025, which
/// `crate::llvm_fixed` walks), or `ptr a, ptr b`, each a local or `null`
/// (#1031, `crate::llvm_fixed`).
pub(crate) fn select(t: &[&str], _: Target) -> bool {
    fn pointer<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
        let t = lit(t, "ptr")?;
        lit(t, "null").or_else(|| one(t, local))
    }
    let read = || {
        let t = lit(one(lit(def(t)?, "select i1")?, local)?, ",")?;
        if let Some(rest) = pointer(t) {
            return pointer(lit(rest, ",")?);
        }
        let (w, t) = width(t)?;
        let arm = |t| value(t, w).or_else(|| lit(t, "undef"));
        let t = lit(arm(t)?, ",")?;
        let (v, t) = width(t)?;
        (v == w).then_some(())?;
        arm(t)
    };
    whole(read())
}

/// `%v = CAST FLAGS iJ %a to iK`: `K` wider (`zext`, `sext`) or narrower
/// (`trunc`).
pub(crate) fn cast(t: &[&str], _: Target) -> bool {
    let read = || {
        let (op, t) = opcode(def(t)?, &CASTS)?;
        let wider = op != "trunc";
        let (j, t) = width(t)?;
        let (k, t) = width(lit(one(t, local)?, "to")?)?;
        (k != j && (k > j) == wider).then_some(t)
    };
    whole(read())
}

/// `%v = freeze iK %a`.
pub(crate) fn freeze(t: &[&str], _: Target) -> bool {
    let read = || {
        let (_, t) = width(lit(def(t)?, "freeze")?)?;
        one(t, local)
    };
    whole(read())
}

/// The intrinsics of a value declaration or call: `llvm.OP.iK`, its count of
/// `iK` arguments, whether `i1 true|false` (or `i1 immarg` in declarations)
/// follows them (`ctlz` takes `i1 false` only), and whether the width is
/// restricted to `i32`.
const INTRINSICS: [(&str, usize, bool, bool); 12] = [
    ("fshl", 3, false, false),
    ("fshr", 3, false, false),
    ("umin", 2, false, false),
    ("umax", 2, false, false),
    ("smin", 2, false, false),
    ("smax", 2, false, false),
    ("abs", 1, true, false),
    ("bitreverse", 1, false, false),
    ("bswap", 1, false, true),
    ("ctpop", 1, false, false),
    ("usub.sat", 2, false, true),
    ("ctlz", 1, true, true),
];

/// Look up a value intrinsic `@llvm.OP.i{w}` (excluding `scmp`), returning its
/// `(op, arity, has_flag)` when `w` satisfies the intrinsic's width constraint.
pub(crate) fn value_intrinsic(sym: &str, w: u32) -> Option<(&'static str, usize, bool)> {
    let suffix = format!(".i{w}");
    let op = sym.strip_prefix("@llvm.")?.strip_suffix(&suffix)?;
    INTRINSICS
        .iter()
        .find(|(k, _, _, i32_only)| *k == op && (!i32_only || w == 32))
        .map(|(k, n, flag, _)| (*k, *n, *flag))
}

/// `%v = tail call [noundef] [range(iK lo, hi)] iK @llvm.OP.iK(args)`, or
/// `@llvm.scmp.iK.iK(iK a, iK b)`, or
/// `%v = tail call { i32, i1 } @llvm.{sadd,ssub}.with.overflow.i32(i32 a, i32 b)`.
pub(crate) fn intrinsic(t: &[&str], _: Target) -> bool {
    let overflow = || {
        let t = lit(def(t)?, "tail call { i32 , i1 }")?;
        let t = one(t, |s| {
            matches!(
                s,
                "@llvm.sadd.with.overflow.i32" | "@llvm.ssub.with.overflow.i32"
            )
        })?;
        let t = value(lit(t, "( i32")?, 32)?;
        let t = value(lit(t, ", i32")?, 32)?;
        lit(t, ")")
    };
    if whole(overflow()) {
        return true;
    }
    let read = || {
        let t = opt(lit(def(t)?, "tail call")?, "noundef");
        let (k, t) = match range(t) {
            Some((k, rest)) => (Some(k), rest),
            None => (None, t),
        };
        let (w, t) = width(t)?;
        (w > 1 && k.is_none_or(|k| k == w)).then_some(())?;
        let (callee, t) = t.split_first()?;
        let (op, n, flag) = if *callee == format!("@llvm.scmp.i{w}.i{w}") {
            ("scmp", 2, false)
        } else {
            value_intrinsic(callee, w)?
        };
        let range_arg = matches!(op, "smin" | "smax" | "umin");
        let mut t = lit(t, "(")?;
        for j in 0..n {
            if j > 0 {
                t = lit(t, ",")?;
            }
            let (v, mut rest) = width(t)?;
            (v == w).then_some(())?;
            if range_arg && let Some((rk, after)) = range(rest) {
                (rk == w).then_some(())?;
                rest = after;
            }
            t = value(rest, w)?;
        }
        if flag {
            t = one(lit(t, ", i1")?, |s| {
                s == "false" || (op != "ctlz" && s == "true")
            })?;
        }
        lit(t, ")")
    };
    whole(read())
}

/// `%v = extractvalue { i32, i1 } %agg, 0|1`.
pub(crate) fn extractvalue(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = one(lit(def(t)?, "extractvalue { i32 , i1 }")?, local)?;
        one(lit(t, ",")?, |s| s == "0" || s == "1")
    };
    whole(read())
}
