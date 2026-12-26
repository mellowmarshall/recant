//! The gate's memory productions (`crate::gate`): loads, stores, address
//! arithmetic, the local arrays and copies of #503, and the returned pair
//! rustc builds with `insertvalue`. recant-smt reads the same productions
//! apart (`llvm_gate_mem`).

use crate::gate::Cur;

/// The widths a load or a store moves.
fn word(c: &mut Cur) -> Option<u32> {
    c.ty_int().filter(|w| matches!(w, 8 | 16 | 32 | 64))
}

/// `%v = load iK|ptr, ptr %p, align N`.
pub(crate) fn load(c: &mut Cur) -> bool {
    c.def()
        && c.w("load")
        && (word(c).is_some() || c.w("ptr"))
        && c.p(',')
        && c.w("ptr")
        && c.local()
        && c.p(',')
        && c.w("align")
        && c.pow2()
}

/// `store iK v, ptr %p, align N`.
pub(crate) fn store(c: &mut Cur) -> bool {
    c.w("store")
        && word(c).is_some_and(|w| c.val(w))
        && c.p(',')
        && c.w("ptr")
        && c.local()
        && c.p(',')
        && c.w("align")
        && c.pow2()
}

/// `%v = getelementptr [inbounds nuw] i8|[N x i8], ptr %p|@g, IX %i|N`,
/// `IX` the target's index type (`i64`, `i32`: `Target::index`); with no
/// flags, `N` may be negative (#722: a local array's word at `16 - 64`,
/// which `crate::local` bounds on constants).
pub(crate) fn getelementptr(c: &mut Cur) -> bool {
    if !(c.def() && c.w("getelementptr")) {
        return false;
    }
    c.opt("inbounds nuw");
    let arr = c.attempt(|c| c.p('[') && c.nat() && c.w("x") && word(c).is_some() && c.p(']'));
    let ok = (arr || word(c).is_some())
        && c.p(',')
        && c.w("ptr")
        && (c.local() || c.global())
        && c.p(',')
        && c.index()
        && (c.local() || c.int_of(c.target.index_bits()));
    if !ok {
        return false;
    }
    if arr {
        c.attempt(|c| c.p(',') && c.index() && (c.local() || c.int_of(c.target.index_bits())));
    }
    true
}

/// `%v = alloca [N x iW], align N` (#503, #507).
pub(crate) fn alloca(c: &mut Cur) -> bool {
    c.def()
        && c.w("alloca")
        && c.p('[')
        && c.nat()
        && c.w("x")
        && word(c).is_some()
        && c.p(']')
        && c.p(',')
        && c.w("align")
        && c.pow2()
}

/// `%v = insertvalue { iW, iW } %a|poison, iW v, 0|1`
/// (`W` 8, 16 or 32; `v` a local or in-range integer constant).
pub(crate) fn insertvalue(c: &mut Cur) -> bool {
    if !(c.def() && c.w("insertvalue") && c.p('{')) {
        return false;
    }
    let Some(w @ (8 | 16 | 32)) = c.ty_int() else {
        return false;
    };
    c.p(',')
        && c.ty_int() == Some(w)
        && c.p('}')
        && (c.local() || c.w("poison"))
        && c.p(',')
        && c.ty_int() == Some(w)
        && c.val(w)
        && c.p(',')
        && c.next(|t| matches!(t, crate::lex::Tok::Int(n) if n == "0" || n == "1"))
}

/// `call void @llvm.lifetime.start.p0(ptr nonnull %a)`, or `.end.p0` (#503).
pub(crate) fn lifetime(c: &mut Cur) -> bool {
    c.w("call void")
        && (c.global_is("llvm.lifetime.start.p0") || c.global_is("llvm.lifetime.end.p0"))
        && c.p('(')
        && c.w("ptr nonnull")
        && c.local()
        && c.p(')')
}

/// `call void @llvm.memset.p0.IX(ptr noundef nonnull align N
/// dereferenceable(N) %v, i8 B, IX N, i1 false)` (#722), `IX` the target's
/// index type (`Target::memset`) or `i64` on every target (#1031: rustc
/// zeroes `expand_key`'s `[[u8; 16]; 11]` so on RV32IM).
pub(crate) fn memset(c: &mut Cur) -> bool {
    let fixed = c.attempt(|c| {
        let wide = c.attempt(|c| c.w("call void") && c.global_is("llvm.memset.p0.i64"));
        (wide || (c.w("call void") && c.global_is(c.target.memset())))
            && c.p('(')
            && c.w("ptr noundef nonnull align")
            && c.pow2()
            && c.wn("dereferenceable")
            && c.local()
            && c.p(',')
            && c.w("i8")
            && c.int_of(8)
            && c.p(',')
            && (if wide { c.w("i64") } else { c.index() })
            && c.nat()
            && c.p(',')
            && c.w("i1 false")
            && c.p(')')
    });
    let allow_tail_memset = match c.target {
        crate::target::Target::X86_64 | crate::target::Target::Aarch64 => false,
        crate::target::Target::Riscv32 | crate::target::Target::Thumbv7em => true,
    };
    fixed
        || (allow_tail_memset
            && c.opt("tail")
            && c.w("call void")
            && c.global_is("llvm.memset.p0.i32")
            && c.p('(')
            && c.w("ptr nonnull align")
            && c.pow2()
            && c.local()
            && c.p(',')
            && c.w("i8")
            && c.int_of(8)
            && c.p(',')
            && c.w("i32")
            && c.local()
            && c.p(',')
            && c.w("i1 false")
            && c.p(')'))
}

/// A copy's side: `ptr noundef nonnull align N dereferenceable(N) %v|@g`.
fn side(c: &mut Cur) -> bool {
    c.w("ptr noundef nonnull align")
        && c.pow2()
        && c.wn("dereferenceable")
        && (c.local() || c.global())
}

/// `[tail] call void @llvm.memcpy.p0.p0.IX(S, S, IX N, i1 false)` (#503),
/// `IX` the target's index type (`Target::memcpy`, #511).
pub(crate) fn memcpy(c: &mut Cur) -> bool {
    c.opt("tail")
        && c.w("call void")
        && c.global_is(c.target.memcpy())
        && c.p('(')
        && side(c)
        && c.p(',')
        && side(c)
        && c.p(',')
        && c.index()
        && c.nat()
        && c.p(',')
        && c.w("i1 false")
        && c.p(')')
}
