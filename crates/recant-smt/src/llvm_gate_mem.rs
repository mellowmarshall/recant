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

/// `%v = load iK, ptr %p, align N`.
pub(crate) fn load(t: &[&str], _: Target) -> bool {
    let read = || {
        let (_, t) = word(lit(def(t)?, "load")?)?;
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

/// `%v = insertvalue { i32, i32 } %a|poison, i32 %b, 0|1`.
pub(crate) fn insertvalue(t: &[&str], _: Target) -> bool {
    let read = || {
        let t = lit(def(t)?, "insertvalue { i32 , i32 }")?;
        let t = one(t, |s| local(s) || s == "poison")?;
        let t = one(lit(t, ", i32")?, local)?;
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
/// target's `usize`.
pub(crate) fn memset(t: &[&str], target: Target) -> bool {
    let (call, len) = (
        format!("call void @{} ( ptr noundef nonnull align", target.memset()),
        format!(", {}", target.usize_type()),
    );
    let read = || {
        let t = one(lit(t, &call)?, pow2)?;
        let t = one(lit(one(lit(t, "dereferenceable (")?, nat)?, ")")?, local)?;
        let t = one(lit(t, ", i8")?, |s| int_of(s, 8))?;
        lit(one(lit(t, &len)?, nat)?, ", i1 false )")
    };
    whole(read())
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
