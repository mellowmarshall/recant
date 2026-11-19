//! The gate's integer productions (`crate::gate`): the arithmetic, the
//! comparisons, `select`, the casts and the intrinsic calls rustc writes
//! in the real functions both readers take. Each value operand is ONE
//! token of its type (`Cur::val`). recant-smt reads the same productions
//! apart (`llvm_gate_int`).

use crate::gate::Cur;

/// The binary opcodes and each one's flags, in the order LLVM prints them.
pub(crate) const BINARY: [(&str, &[&str]); 13] = [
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
pub(crate) const PREDICATES: [&str; 10] = [
    "eq", "ne", "ugt", "uge", "ult", "ule", "sgt", "sge", "slt", "sle",
];

/// The casts, each one's flags, and whether the result is wider.
pub(crate) const CASTS: [(&str, &[&str], bool); 3] = [
    ("zext", &["nneg"], true),
    ("sext", &[], true),
    ("trunc", &["nuw", "nsw"], false),
];

/// Each flag of `flags`, in order, at most once.
fn flags(c: &mut Cur, flags: &[&str]) {
    for f in flags {
        c.opt(f);
    }
}

/// `%v = OP FLAGS iK a, b`.
pub(crate) fn binary(c: &mut Cur) -> bool {
    c.def()
        && BINARY.iter().any(|(op, fl)| {
            c.attempt(|c| {
                c.w(op) && {
                    flags(c, fl);
                    c.ty_int().is_some_and(|w| c.val(w) && c.p(',') && c.val(w))
                }
            })
        })
}

/// `%v = icmp [samesign] PRED iK a, b`, or `ptr %a, %b`.
pub(crate) fn icmp(c: &mut Cur) -> bool {
    c.def()
        && c.w("icmp")
        && c.opt("samesign")
        && PREDICATES.iter().any(|p| c.w(p))
        && (c.attempt(|c| c.w("ptr") && c.local() && c.p(',') && c.local())
            || c.ty_int().is_some_and(|w| c.val(w) && c.p(',') && c.val(w)))
}

/// `%v = select i1 %c, iK a, iK b`.
pub(crate) fn select(c: &mut Cur) -> bool {
    c.def()
        && c.w("select i1")
        && c.local()
        && c.p(',')
        && c.ty_int()
            .is_some_and(|w| c.val(w) && c.p(',') && c.ty_int() == Some(w) && c.val(w))
}

/// `%v = CAST FLAGS iJ %a to iK`, `K` wider than `J` (`zext`, `sext`) or
/// narrower (`trunc`).
pub(crate) fn cast(c: &mut Cur) -> bool {
    c.def()
        && CASTS.iter().any(|(op, fl, wider)| {
            c.attempt(|c| {
                c.w(op) && {
                    flags(c, fl);
                    let from = c.ty_int();
                    let ok = from.is_some() && c.local() && c.w("to");
                    let to = c.ty_int();
                    ok && match (from, to) {
                        (Some(j), Some(k)) => (k > j) == *wider && k != j,
                        _ => false,
                    }
                }
            })
        })
}

/// The intrinsics a value call names: `llvm.OP.iK` and its arguments
/// (`n` of `iK`, then `i1 true|false` when `flag`; `ctlz` takes `i1 false`
/// only, and `usub.sat`/`ctlz` are `i32`-only).
pub(crate) const INTRINSICS: [(&str, usize, bool); 11] = [
    ("fshl", 3, false),
    ("fshr", 3, false),
    ("umin", 2, false),
    ("umax", 2, false),
    ("smin", 2, false),
    ("smax", 2, false),
    ("abs", 1, true),
    ("bitreverse", 1, false),
    ("ctpop", 1, false),
    ("usub.sat", 2, false),
    ("ctlz", 1, true),
];

/// `%v = tail call [noundef] [range(iK lo, hi)] iK @llvm.OP.iK(args)`, or
/// `@llvm.scmp.iK.iK(iK a, iK b)`.
pub(crate) fn intrinsic(c: &mut Cur) -> bool {
    if !(c.def() && c.w("tail call") && c.opt("noundef")) {
        return false;
    }
    let k = c.range();
    let Some(w) = c.ty_int() else {
        return false;
    };
    let Some(name) = c.global_name() else {
        return false;
    };
    let ty = format!("i{w}");
    let (n, flag) = if name == format!("llvm.scmp.{ty}.{ty}") {
        (2, false)
    } else {
        let Some((n, flag)) = INTRINSICS
            .iter()
            .find(|(op, _, _)| {
                name == format!("llvm.{op}.{ty}")
                    && (!matches!(*op, "usub.sat" | "ctlz") || w == 32)
            })
            .map(|(_, n, f)| (*n, *f))
        else {
            return false;
        };
        (n, flag)
    };
    let range_arg = name.starts_with("llvm.smin.") || name.starts_with("llvm.smax.");
    let mut ok = k.is_none_or(|k| k == w) && w > 1 && c.p('(');
    for j in 0..n {
        ok = ok
            && (j == 0 || c.p(','))
            && c.ty_int() == Some(w)
            && (!range_arg || c.range().is_none_or(|rk| rk == w))
            && c.val(w);
    }
    if flag {
        let ctlz = name == "llvm.ctlz.i32";
        ok = ok && c.p(',') && c.w("i1") && (c.w("false") || (!ctlz && c.w("true")));
    }
    ok && c.p(')')
}
