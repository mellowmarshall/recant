//! The gate's `define` production (`crate::gate`): the line rustc writes
//! to open a function, read token by token. recant-smt reads the same
//! production apart (`llvm_gate_define`).
//!
//! `define` LINKAGE RESULT `@f(` [P (`, ` P)*] `)`
//! [`unnamed_addr`] [`#N`] [`personality ptr @rust_eh_personality`]
//! [`!dbg !N`] [`!guid !N`] `{`, where
//! - LINKAGE is [`internal fastcc`] on x86-64 and AArch64, and
//!   `internal fastcc` or `dso_local` on RV32IM and Thumbv7em (#511, #1129,
//!   #2249: rustc's static relocation model there marks every other function
//!   `dso_local`);
//! - RESULT is `void`, `{ i8, i8 }`, `{ i16, i16 }`, `{ i32, i32 }`,
//!   [`noundef`] `zeroext i1` (#1229: a `bool`), [`noundef`] `i64`
//!   (two-word `i64` return, no `range`), or [`noundef`] [`range(iK lo, hi)`]
//!   `iK` with `K` 8, 16 or 32 (the range's type the result's);
//! - P is an integer parameter `iK` [`noundef`] [`zeroext` for `i1`,
//!   `signext` for `i8` and `i16` on x86-64, or `zeroext`/`signext` for
//!   those widths on RV32IM; none for `i8`/`i16` on Thumbv7em or AArch64]
//!   [`range(iK lo, hi)`] `%v`, `K`
//!   1, 8, 16, 32 or 64, or `i128 noundef %v` (#1011,
//!   `crate::gate_wide128::param`), or a pointer
//!   parameter `ptr`, then the attributes of [`PTR_ATTRIBUTES`] in that
//!   order, each at most once, then `%v`.

use crate::gate::Cur;
use crate::lex::Tok;
use crate::target::Target;

/// A pointer parameter's attributes, in the order LLVM prints them: a
/// word, or a word and its operand (`sret([N x i8])`, `align N`,
/// `captures(none)` or `captures(address)`, `dereferenceable(N)`,
/// `initializes((N, N))`). `readonly` and `writeonly` exclude each other.
pub(crate) const PTR_ATTRIBUTES: [&str; 14] = [
    "dead_on_unwind",
    "noalias",
    "nofree",
    "noundef",
    "nonnull",
    "writable",
    "readonly",
    "writeonly",
    "sret",
    "align",
    "captures",
    "dead_on_return",
    "dereferenceable",
    "initializes",
];

/// One pointer attribute `a` with its operand, if it comes next.
fn ptr_attribute(c: &mut Cur, a: &str) -> bool {
    c.attempt(|c| {
        c.w(a)
            && match a {
                "sret" => c.p('(') && c.p('[') && c.nat() && c.w("x i8") && c.p(']') && c.p(')'),
                "align" => c.pow2(),
                "captures" => c.p('(') && (c.w("none") || c.w("address")) && c.p(')'),
                "dereferenceable" => c.p('(') && c.nat() && c.p(')'),
                "initializes" => {
                    let pair = |c: &mut Cur| c.p('(') && c.nat() && c.p(',') && c.nat() && c.p(')');
                    let mut ok = c.p('(') && pair(c);
                    while ok && c.p(',') {
                        ok = pair(c);
                    }
                    ok && c.p(')')
                }
                _ => true,
            }
    })
}

/// A parameter of the `define` line.
fn param(c: &mut Cur) -> bool {
    if c.attempt(crate::gate_wide128::param) {
        return true;
    }
    if c.w("ptr") {
        let mut readonly = false;
        for a in PTR_ATTRIBUTES {
            if a == "writeonly" && readonly {
                continue;
            }
            let took = ptr_attribute(c, a);
            readonly |= a == "readonly" && took;
        }
        return c.local();
    }
    let Some(w) = c.ty_int() else {
        return false;
    };
    c.opt("noundef");
    match (w, c.target) {
        (1, _) => {
            c.opt("zeroext");
        }
        (8 | 16, Target::X86_64) => {
            c.opt("signext");
        }
        (8 | 16, Target::Riscv32) => {
            if !c.attempt(|c| c.w("zeroext")) {
                c.opt("signext");
            }
        }
        (8 | 16, Target::Thumbv7em | Target::Aarch64) => {}
        _ => {}
    }
    // a malformed `range` stays, and `%v` is then not next
    c.range().is_none_or(|k| k == w) && c.local()
}

/// The function's result.
fn result(c: &mut Cur) -> bool {
    if c.w("void")
        || c.attempt(|c| {
            if !c.p('{') {
                return false;
            }
            let Some(w @ (8 | 16 | 32)) = c.ty_int() else {
                return false;
            };
            c.p(',') && c.ty_int() == Some(w) && c.p('}')
        })
    {
        return true;
    }
    c.opt("noundef");
    if c.attempt(|c| c.w("zeroext") && c.w("i1")) {
        return true;
    }
    let k = c.range();
    let w = c.ty_int();
    (k.is_none_or(|k| Some(k) == w) && matches!(w, Some(8 | 16 | 32)))
        || (w == Some(64) && k.is_none())
}

/// The function's LINKAGE (module doc).
fn linkage(c: &mut Cur) -> bool {
    match c.target {
        Target::X86_64 | Target::Aarch64 => c.opt("internal fastcc"),
        Target::Riscv32 | Target::Thumbv7em => {
            c.attempt(|c| c.w("internal fastcc")) || c.w("dso_local")
        }
    }
}

/// `define ... {` (module doc).
pub(crate) fn define(c: &mut Cur) -> bool {
    let head = c.w("define") && linkage(c) && result(c) && c.global() && c.p('(');
    let params = head
        && (c.p(')') || {
            let mut more = param(c);
            while more && c.p(',') {
                more = param(c);
            }
            more && c.p(')')
        });
    params && c.opt("unnamed_addr") && {
        c.next(|t| matches!(t, Tok::Group(_)));
        c.attempt(|c| c.w("personality ptr") && c.global_is("rust_eh_personality"));
        for kind in ["dbg", "guid"] {
            c.attempt(|c| {
                c.next(|t| matches!(t, Tok::Meta(m) if m == kind))
                    && c.next(|t| matches!(t, Tok::Meta(n) if number(n)))
            });
        }
        c.p('{')
    }
}

/// Is `n` a metadata number as LLVM prints it (`!N`)?
pub(crate) fn number(n: &str) -> bool {
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
}
