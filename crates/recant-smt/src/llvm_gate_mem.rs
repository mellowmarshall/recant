//! The checker's memory productions (`crate::llvm_gate`), written apart
//! from the lifter's (`recant_lift::gate_mem`). Trusted code: loads,
//! stores, address arithmetic, #503's local arrays and copies, and the
//! returned pair (`insertvalue`).

use crate::llvm_gate::{def, global, int_of, lit, local, nat, one, opt, pow2, whole, width};

/// A word a load or store moves: `i8`, `i16` or `i32`.
fn word<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    width(t)
        .filter(|(w, _)| matches!(w, 8 | 16 | 32))
        .map(|(_, t)| t)
}

/// `, align N`.
fn aligned<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    one(lit(t, ", align")?, pow2)
}

/// `%v = load iK, ptr %p, align N`.
pub(crate) fn load(t: &[&str]) -> bool {
    let read = || aligned(one(lit(word(lit(def(t)?, "load")?)?, ", ptr")?, local)?);
    whole(read())
}

/// `store iK %v, ptr %p, align N`.
pub(crate) fn store(t: &[&str]) -> bool {
    let read = || {
        aligned(one(
            lit(one(word(lit(t, "store")?)?, local)?, ", ptr")?,
            local,
        )?)
    };
    whole(read())
}

/// `%v = getelementptr inbounds nuw i8|[N x i8], ptr %p|@g, i64 %i|N`.
pub(crate) fn getelementptr(t: &[&str]) -> bool {
    let read = || {
        let t = lit(def(t)?, "getelementptr inbounds nuw")?;
        let t = lit(t, "i8").or_else(|| lit(one(lit(t, "[")?, nat)?, "x i8 ]"))?;
        let t = one(lit(t, ", ptr")?, |s| local(s) || global(s))?;
        one(lit(t, ", i64")?, |s| local(s) || int_of(s, 64))
    };
    whole(read())
}

/// `%v = alloca [N x i8], align N` (#503).
pub(crate) fn alloca(t: &[&str]) -> bool {
    let read = || aligned(lit(one(lit(def(t)?, "alloca [")?, nat)?, "x i8 ]")?);
    whole(read())
}

/// `%v = insertvalue { i32, i32 } %a|poison, i32 %b, 0|1`.
pub(crate) fn insertvalue(t: &[&str]) -> bool {
    let read = || {
        let t = lit(def(t)?, "insertvalue { i32 , i32 }")?;
        let t = one(t, |s| local(s) || s == "poison")?;
        let t = one(lit(t, ", i32")?, local)?;
        one(lit(t, ",")?, |s| s == "0" || s == "1")
    };
    whole(read())
}

/// `call void @llvm.lifetime.start.p0(ptr nonnull %a)`, or `.end.p0`.
pub(crate) fn lifetime(t: &[&str]) -> bool {
    let read = || {
        let t = lit(t, "call void")?;
        let t = lit(t, "@llvm.lifetime.start.p0").or_else(|| lit(t, "@llvm.lifetime.end.p0"))?;
        lit(one(lit(t, "( ptr nonnull")?, local)?, ")")
    };
    whole(read())
}

/// A copy's side: `ptr noundef nonnull align N dereferenceable(N) %v|@g`.
fn side<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    let t = one(lit(t, "ptr noundef nonnull align")?, pow2)?;
    let t = lit(one(lit(t, "dereferenceable (")?, nat)?, ")")?;
    one(t, |s| local(s) || global(s))
}

/// `[tail] call void @llvm.memcpy.p0.p0.i64(S, S, i64 N, i1 false)`.
pub(crate) fn memcpy(t: &[&str]) -> bool {
    let read = || {
        let t = lit(opt(t, "tail"), "call void @llvm.memcpy.p0.p0.i64 (")?;
        let t = side(lit(side(t)?, ",")?)?;
        lit(one(lit(t, ", i64")?, nat)?, ", i1 false )")
    };
    whole(read())
}
