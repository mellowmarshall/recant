//! The gate's control productions (`crate::gate`): labels, the closing
//! `}`, blank lines, `phi`, the terminators, and the calls with no result
//! (`llvm.assume`, a noalias scope, a panic). recant-smt reads the same
//! productions apart (`llvm_gate_flow`).

use crate::gate::Cur;
use crate::lex::Tok;

/// `name:` at column 0.
pub(crate) fn label(c: &mut Cur) -> bool {
    c.next(|t| matches!(t, Tok::Label(_)))
}

/// `}` at column 0.
pub(crate) fn end(c: &mut Cur) -> bool {
    c.p('}')
}

/// A line with no token (white space alone, or a comment).
pub(crate) fn blank(c: &mut Cur) -> bool {
    c.end()
}

/// `%v = phi T [ v, %l ] (, [ v, %l ])*`: `T` an integer type (a value is
/// one token of it, or `poison`) or `ptr` (a value is a local name).
pub(crate) fn phi(c: &mut Cur) -> bool {
    if !(c.def() && c.w("phi")) {
        return false;
    }
    let w = match c.w("ptr") {
        true => None,
        false => match c.ty_int() {
            Some(w) => Some(w),
            None => return false,
        },
    };
    let mut first = true;
    loop {
        if !first && !c.p(',') {
            return true;
        }
        first = false;
        let value = |c: &mut Cur| match w {
            Some(w) => c.val(w) || c.w("poison") || c.w("undef"),
            // a pointer, a constant global table, or `null` (#1031, `crate::fixed`)
            None => c.local() || c.global() || c.w("null"),
        };
        if !(c.p('[') && value(c) && c.p(',') && c.local() && c.p(']')) {
            return false;
        }
    }
}

/// `tail call void @llvm.assume(i1 %c)`.
pub(crate) fn assume(c: &mut Cur) -> bool {
    c.w("tail call void")
        && c.global_is("llvm.assume")
        && c.p('(')
        && c.w("i1")
        && c.local()
        && c.p(')')
}

/// `tail call void @llvm.experimental.noalias.scope.decl(metadata !N)`.
pub(crate) fn scope(c: &mut Cur) -> bool {
    c.w("tail call void")
        && c.global_is("llvm.experimental.noalias.scope.decl")
        && c.p('(')
        && c.w("metadata")
        && c.next(|t| matches!(t, Tok::Meta(n) if crate::gate_define::number(n)))
        && c.p(')')
}

/// A panic's argument: `IX noundef [range(IX lo, hi)] %v|N` (a `usize`, `IX`
/// the target's index type, #511, #1458); `i8 noundef [zeroext] N`
/// (`assert_failed`'s kind); `ptr noundef nonnull @g`; `ptr [noundef] nonnull
/// inttoptr (IX N to ptr)` (the one constant expression a real line holds); or
/// `ptr noalias nofree noundef [nonnull] readonly [align N] captures(address,
/// read_provenance) [dereferenceable(N)] @g`.
fn panic_arg(c: &mut Cur) -> bool {
    c.attempt(|c| {
        c.index()
            && c.w("noundef")
            && c.range().is_none_or(|k| k == c.target.index_bits())
            && (c.local() || c.int_of(c.target.index_bits()))
    }) || c.attempt(|c| c.w("i8 noundef") && c.opt("zeroext") && c.int_of(8))
        || c.attempt(|c| c.w("ptr noundef nonnull") && c.global())
        || c.attempt(|c| {
            c.w("ptr")
                && c.opt("noundef")
                && c.w("nonnull inttoptr")
                && c.p('(')
                && c.index()
                && c.nat()
                && c.w("to ptr")
                && c.p(')')
        })
        || c.attempt(|c| {
            c.w("ptr noalias nofree noundef")
                && c.opt("nonnull")
                && c.w("readonly")
                && {
                    c.attempt(|c| c.w("align") && c.pow2());
                    true
                }
                && c.w("captures")
                && c.p('(')
                && c.w("address")
                && c.p(',')
                && c.w("read_provenance")
                && c.p(')')
                && {
                    c.attempt(|c| c.wn("dereferenceable"));
                    true
                }
                && c.global()
        })
}

/// `[tail] call void @f(args) #N`: a call of a function that is no
/// intrinsic (the readers take it only when `@f` is `noreturn`, and its
/// `declare` line passes `crate::gate_module`).
pub(crate) fn panic(c: &mut Cur) -> bool {
    let callee = c.opt("tail")
        && c.w("call void")
        && c.next(|t| matches!(t, Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality"));
    let args = callee
        && c.p('(')
        && (c.p(')') || {
            let mut more = panic_arg(c);
            while more && c.p(',') {
                more = panic_arg(c);
            }
            more && c.p(')')
        });
    args && c.next(|t| matches!(t, Tok::Group(_)))
}

/// A debug record's location: `iK v`, `ptr %v`, or `undef`/`poison` of
/// either type.
fn located(c: &mut Cur) -> bool {
    if c.w("ptr") {
        return c.local() || c.global() || c.w("undef") || c.w("poison");
    }
    if c.w("i128") {
        return c.local() || crate::gate_wide128::int128(c) || c.w("undef") || c.w("poison");
    }
    c.ty_int()
        .is_some_and(|w| c.val(w) || c.w("undef") || c.w("poison"))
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

/// `#dbg_value(L, !N, !DIExpression(E, ...), !N)`, or `#dbg_declare(...)`
/// (a debug record, indented
/// by four spaces): `L` one location or `!DIArgList(L, ...)`, each `E` a
/// `DW_` word or a count. The readers skip it: it describes the code.
pub(crate) fn debug(c: &mut Cur) -> bool {
    let meta = |c: &mut Cur, n: &str| c.next(|t| matches!(t, Tok::Meta(m) if m == n));
    let numbered =
        |c: &mut Cur| c.next(|t| matches!(t, Tok::Meta(n) if crate::gate_define::number(n)));
    let list = |c: &mut Cur, item: &dyn Fn(&mut Cur) -> bool| {
        let mut ok = item(c);
        while ok && c.p(',') {
            ok = item(c);
        }
        ok
    };
    let location = (c.w("#dbg_value") || c.w("#dbg_declare"))
        && c.p('(')
        && (c.attempt(located)
            || meta(c, "DIArgList") && c.p('(') && list(c, &located) && c.p(')'));
    let operation = |c: &mut Cur| {
        c.nat() || c.next(|t| matches!(t, Tok::Word(w) if DW_WORDS.contains(&w.as_str())))
    };
    location
        && c.p(',')
        && numbered(c)
        && c.p(',')
        && meta(c, "DIExpression")
        && c.p('(')
        && (c.p(')') || list(c, &operation) && c.p(')'))
        && c.p(',')
        && numbered(c)
        && c.p(')')
}

/// `br i1 %c, label %a, label %b` (`%c` also `true` or `false`: an
/// inlined `i1` argument, #1025, which `crate::fixed` walks), or `br
/// label %a`.
pub(crate) fn br(c: &mut Cur) -> bool {
    c.w("br")
        && (c.attempt(|c| {
            c.w("i1")
                && (c.local() || c.w("true") || c.w("false"))
                && c.p(',')
                && c.w("label")
                && c.local()
                && c.p(',')
                && c.w("label")
                && c.local()
        }) || c.w("label") && c.local())
}

/// `ret void`, `ret iK %v` (`K` 1 (#1229: a `zeroext i1` result), 8, 16,
/// 32 or 64), or `ret { iW, iW } %v` (`W` 8, 16 or 32).
pub(crate) fn ret(c: &mut Cur) -> bool {
    c.w("ret")
        && (c.w("void")
            || c.attempt(|c| matches!(c.ty_int(), Some(1 | 8 | 16 | 32 | 64)) && c.local())
            || c.attempt(|c| {
                if !c.p('{') {
                    return false;
                }
                let Some(w @ (8 | 16 | 32)) = c.ty_int() else {
                    return false;
                };
                c.p(',') && c.ty_int() == Some(w) && c.p('}') && c.local()
            }))
}

/// `unreachable`.
pub(crate) fn unreachable(c: &mut Cur) -> bool {
    c.w("unreachable")
}

/// `switch iK %v, label %def [` (`K` 8, 16 or 32).
pub(crate) fn switch_head(c: &mut Cur) -> bool {
    c.w("switch")
        && matches!(c.ty_int(), Some(8 | 16 | 32))
        && c.local()
        && c.p(',')
        && c.w("label")
        && c.local()
        && c.p('[')
}

/// `iK C, label %tgt` inside a multi-line `switch` (`K` 8, 16 or 32).
pub(crate) fn switch_case(c: &mut Cur) -> bool {
    matches!(c.ty_int(), Some(w @ (8 | 16 | 32)) if c.int_of(w))
        && c.p(',')
        && c.w("label")
        && c.local()
}

/// `]` closing a multi-line `switch`.
pub(crate) fn switch_end(c: &mut Cur) -> bool {
    c.p(']')
}
