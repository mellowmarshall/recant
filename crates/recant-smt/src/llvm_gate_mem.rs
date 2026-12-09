//! The checker's memory productions (`crate::llvm_gate`), written apart
//! from the lifter's (`recant_lift::gate_mem`). Trusted code: loads,
//! stores, address arithmetic, #503's local arrays and copies, and the
//! returned pair (`insertvalue`).

use crate::llvm_gate::{def, global, int_of, lit, local, nat, one, opt, pow2, value, whole, width};
use crate::llvm_target::Target;

/// A word a load or store moves: `i8`, `i16`, `i32` or `i64`.
fn word<'a, 'b>(t: &'a [&'b str]) -> Option<(u32, &'a [&'b str])> {
    width(t).filter(|(w, _)| matches!(w, 8 | 16 | 32 | 64))
}

/// `, align N`.
fn aligned<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    one(lit(t, ", align")?, pow2)
}

/// `%v = load iK|ptr, ptr %p, align N`.
pub(crate) fn load(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "load")?;
        let t = lit(t, "ptr").or_else(|| word(t).map(|(_, r)| r))?;
        aligned(one(lit(t, ", ptr")?, local)?)
    };
    whole(read())
}

/// `store iK v, ptr %p, align N`.
pub(crate) fn store(t: &[&str], _: Target) -> bool {
    let read = || {
        let (w, t) = word(lit(t, "store")?)?;
        aligned(one(lit(value(t, w)?, ", ptr")?, local)?)
    };
    whole(read())
}

/// `%v = getelementptr [inbounds nuw] i8|[N x i8], ptr %p|@g, iP %i|N`,
/// `iP` the target's `usize` (`i64`, `i32`: `Target::usize_type`, #511);
/// with no flags `N` may be negative (#722), which `crate::llvm_alloca_word`
/// bounds on constants for a local array.
pub(crate) fn getelementptr(t: &[&str], target: Target) -> bool {
    let index = format!(", {}", target.usize_type());
    let read = || {
        let t = opt(lit(def(t)?, "getelementptr")?, "inbounds nuw");
        let t = lit(t, "i8").or_else(|| lit(one(lit(t, "[")?, nat)?, "x i8 ]"))?;
        let t = one(lit(t, ", ptr")?, |s| local(s) || global(s))?;
        one(lit(t, &index)?, |s| local(s) || int_of(s, target.bits()))
    };
    whole(read())
}

/// `%v = alloca [N x i8], align N` (#503).
pub(crate) fn alloca(t: &[&str], _: Target) -> bool {
    let read = || aligned(lit(one(lit(def(t)?, "alloca [")?, nat)?, "x i8 ]")?);
    whole(read())
}

/// A 2-field constant aggregate literal `{ iW (poison|C), iW (poison|C) }`
/// with at least one `poison` field.
fn const_pair<'a, 'b>(t: &'a [&'b str], w: u32) -> Option<&'a [&'b str]> {
    let field = |t: &'a [&'b str]| -> Option<(bool, &'a [&'b str])> {
        let (fw, rest) = width(t)?;
        if fw != w {
            return None;
        }
        if let Some(after) = lit(rest, "poison") {
            Some((true, after))
        } else {
            Some((false, one(rest, |s| int_of(s, w))?))
        }
    };
    let t = lit(t, "{")?;
    let (p0, t) = field(t)?;
    let (p1, t) = field(lit(t, ",")?)?;
    (p0 || p1).then_some(())?;
    lit(t, "}")
}

/// `%v = insertvalue { iW, iW } %a|poison|{ iW ..., iW ... }, iW v, 0|1`
/// (`W` 8, 16 or 32; `v` a local or in-range integer constant).
pub(crate) fn insertvalue(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "insertvalue")?;
        let (w, op_ty, t) = if let Some(rest) = lit(t, "{ i32 , i32 }") {
            (32, ", i32", rest)
        } else if let Some(rest) = lit(t, "{ i16 , i16 }") {
            (16, ", i16", rest)
        } else {
            (8, ", i8", lit(t, "{ i8 , i8 }")?)
        };
        let t = one(t, |s| local(s) || s == "poison").or_else(|| const_pair(t, w))?;
        let t = value(lit(t, op_ty)?, w)?;
        one(lit(t, ",")?, |s| s == "0" || s == "1")
    };
    whole(read())
}

/// `call void @llvm.lifetime.start.p0(ptr nonnull %a)`, or `.end.p0`.
pub(crate) fn lifetime(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(t, "call void")?;
        let t = lit(t, "@llvm.lifetime.start.p0").or_else(|| lit(t, "@llvm.lifetime.end.p0"))?;
        lit(one(lit(t, "( ptr nonnull")?, local)?, ")")
    };
    whole(read())
}

/// `call void @llvm.memset.p0.iP(ptr noundef nonnull align N
/// dereferenceable(N) %v, i8 B, iP N, i1 false)` (#722), `iP` the
/// target's `usize`, or `llvm.memset.p0.i64` with an `i64` length on every
/// target (#1031: `expand_key`'s `[[u8; 16]; 11]` on RV32IM).
pub(crate) fn memset(t: &[&str], target: Target) -> bool {
    let ours = (target.memset(), target.usize_type());
    let read = |(name, ty): (&str, &str)| {
        let call = format!("call void @{name} ( ptr noundef nonnull align");
        let len = format!(", {ty}");
        let t = one(lit(t, &call)?, pow2)?;
        let t = one(lit(one(lit(t, "dereferenceable (")?, nat)?, ")")?, local)?;
        let t = one(lit(t, ", i8")?, |s| int_of(s, 8))?;
        lit(one(lit(t, &len)?, nat)?, ", i1 false )")
    };
    whole(read(ours)) || whole(read(("llvm.memset.p0.i64", "i64")))
}

/// A copy's side: `ptr noundef nonnull align N dereferenceable(N) %v|@g`.
fn side<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    let t = one(lit(t, "ptr noundef nonnull align")?, pow2)?;
    let t = lit(one(lit(t, "dereferenceable (")?, nat)?, ")")?;
    one(t, |s| local(s) || global(s))
}

/// `[tail] call void @llvm.memcpy.p0.p0.iP(S, S, iP N, i1 false)`, `iP`
/// the target's `usize` (#511).
pub(crate) fn memcpy(t: &[&str], target: Target) -> bool {
    let (call, len) = (
        format!("call void @{} (", target.memcpy()),
        format!(", {}", target.usize_type()),
    );
    let read = || {
        let t = lit(opt(t, "tail"), &call)?;
        let t = side(lit(side(t)?, ",")?)?;
        lit(one(lit(t, &len)?, nat)?, ", i1 false )")
    };
    whole(read())
}
