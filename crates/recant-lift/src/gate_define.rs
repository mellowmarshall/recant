//! The gate's `define` production (`crate::gate`): the line rustc writes
//! to open a function, read token by token. recant-smt reads the same
//! production apart (`llvm_gate_define`).
//!
//! `define` [`internal fastcc`] RESULT `@f(` [P (`, ` P)*] `)`
//! [`unnamed_addr`] [`#N`] [`personality ptr @rust_eh_personality`]
//! [`!dbg !N`] [`!guid !N`] `{`, where
//! - RESULT is `void`, `{ i32, i32 }`, or [`noundef`] [`range(iK lo, hi)`]
//!   `iK` with `K` 8, 16 or 32 (the range's type the result's);
//! - P is an integer parameter `iK` [`noundef`] [`zeroext`, `K` = 1]
//!   [`range(iK lo, hi)`] `%v`, `K` 1, 8, 16, 32 or 64, or a pointer
//!   parameter `ptr`, then the attributes of [`PTR_ATTRIBUTES`] in that
//!   order, each at most once, then `%v`.

use crate::gate::Cur;
use crate::lex::Tok;

/// A pointer parameter's attributes, in the order LLVM prints them: a
/// word, or a word and its operand (`sret([N x i8])`, `align N`,
/// `captures(none)` or `captures(address)`, `dereferenceable(N)`,
/// `initializes((N, N))`). `readonly` and `writeonly` exclude each other.
pub(crate) const PTR_ATTRIBUTES: [&str; 13] = [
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
                    c.p('(') && c.p('(') && c.nat() && c.p(',') && c.nat() && c.p(')') && c.p(')')
                }
                _ => true,
            }
    })
}

/// A parameter of the `define` line.
fn param(c: &mut Cur) -> bool {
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
    if w == 1 {
        c.opt("zeroext");
    }
    // a malformed `range` stays, and `%v` is then not next
    c.range().is_none_or(|k| k == w) && c.local()
}

/// The function's result.
fn result(c: &mut Cur) -> bool {
    if c.w("void") || c.attempt(|c| c.p('{') && c.w("i32") && c.p(',') && c.w("i32") && c.p('}')) {
        return true;
    }
    c.opt("noundef");
    let k = c.range();
    let w = c.ty_int();
    k.is_none_or(|k| Some(k) == w) && matches!(w, Some(8 | 16 | 32))
}

/// `define ... {` (module doc).
pub(crate) fn define(c: &mut Cur) -> bool {
    let head = c.w("define") && c.opt("internal fastcc") && result(c) && c.global() && c.p('(');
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
                c.next(|t| *t == Tok::Meta(kind.into()))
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
