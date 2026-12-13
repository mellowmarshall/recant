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

/// `%v = icmp [samesign] PRED iK a, b`, or `ptr %a, %b`, or `eq`/`ne`
/// `ptr %a, null` (#1031: an `Option` niche, `crate::fixed`).
pub(crate) fn icmp(c: &mut Cur) -> bool {
    if !(c.def() && c.w("icmp") && c.opt("samesign")) {
        return false;
    }
    let Some(p) = PREDICATES.iter().position(|p| c.w(p)) else {
        return false;
    };
    let null = p < 2 && c.attempt(|c| c.w("ptr") && c.local() && c.p(',') && c.w("null"));
    null || c.attempt(|c| c.w("ptr") && c.local() && c.p(',') && c.local())
        || c.ty_int().is_some_and(|w| c.val(w) && c.p(',') && c.val(w))
}

/// `%v = select i1 %c, iK a, iK b` (an arm also `undef`, #1025:
/// `aes128::encrypt_block`'s `i1 undef`; `crate::fixed` walks it), or
/// `ptr a, ptr b` with each a local or `null` (#1031, `crate::fixed`).
pub(crate) fn select(c: &mut Cur) -> bool {
    let ptr = |c: &mut Cur| c.w("ptr") && (c.local() || c.w("null"));
    c.def()
        && c.w("select i1")
        && c.local()
        && c.p(',')
        && (c.attempt(|c| ptr(c) && c.p(',') && ptr(c))
            || c.ty_int().is_some_and(|w| {
                let arm = |c: &mut Cur| c.val(w) || c.w("undef");
                arm(c) && c.p(',') && c.ty_int() == Some(w) && arm(c)
            }))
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

/// `%v = freeze iK %a`.
pub(crate) fn freeze(c: &mut Cur) -> bool {
    c.def() && c.w("freeze") && c.ty_int().is_some() && c.local()
}

/// The intrinsics a value declaration or call names: `llvm.OP.iK`, its count of
/// `iK` arguments, whether an `i1` flag follows them (`ctlz` takes `i1 false`
/// only), and whether the width is restricted to `i32`.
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

/// Look up a value intrinsic `llvm.OP.i{w}` (excluding `scmp`), returning its
/// `(arity, has_flag)` when `w` satisfies the intrinsic's width constraint.
pub(crate) fn value_intrinsic(name: &str, w: u32) -> Option<(usize, bool)> {
    let suffix = format!(".i{w}");
    let op = name.strip_prefix("llvm.")?.strip_suffix(&suffix)?;
    INTRINSICS
        .iter()
        .find(|(k, _, _, i32_only)| *k == op && (!i32_only || w == 32))
        .map(|(_, n, flag, _)| (*n, *flag))
}

/// `%v = tail call [noundef] [range(iK lo, hi)] iK @llvm.OP.iK(args)`, or
/// `@llvm.scmp.iK.iK(iK a, iK b)`, or
/// `%v = tail call { i32, i1 } @llvm.{sadd,ssub}.with.overflow.i32(i32 a, i32 b)`.
pub(crate) fn intrinsic(c: &mut Cur) -> bool {
    if c.attempt(|c| {
        c.def()
            && c.w("tail call")
            && c.p('{')
            && c.w("i32")
            && c.p(',')
            && c.w("i1")
            && c.p('}')
            && (c.global_is("llvm.sadd.with.overflow.i32")
                || c.global_is("llvm.ssub.with.overflow.i32"))
            && c.p('(')
            && c.w("i32")
            && c.val(32)
            && c.p(',')
            && c.w("i32")
            && c.val(32)
            && c.p(')')
    }) {
        return true;
    }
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
        let Some((n, flag)) = value_intrinsic(&name, w) else {
            return false;
        };
        (n, flag)
    };
    let range_arg = ["llvm.smin.", "llvm.smax.", "llvm.umin."]
        .iter()
        .any(|p| name.starts_with(p));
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

/// `%v = extractvalue { i32, i1 } %agg, 0|1`.
pub(crate) fn extractvalue(c: &mut Cur) -> bool {
    c.def()
        && c.w("extractvalue")
        && c.p('{')
        && c.w("i32")
        && c.p(',')
        && c.w("i1")
        && c.p('}')
        && c.local()
        && c.p(',')
        && c.next(|t| matches!(t, crate::lex::Tok::Int(k) if k == "0" || k == "1"))
}
