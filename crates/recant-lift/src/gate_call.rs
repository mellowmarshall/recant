//! The gate's `call` production (`crate::gate`, #766): a call of a
//! function this module defines, which the inliner (`crate::inline`)
//! replaces with the callee's lines before any reading. recant-smt reads
//! the same production apart (`llvm_gate_call`). This module uses `std`
//! alone (the differential fuzzer of the two gates compiles it as it is).
//!
//! `call void @f(` P (`, ` P)* `) #N`, with no `tail`, no result, no
//! operand bundle and at least one argument, where each P is
//! - `ptr noalias nofree noundef` [`readonly`] [`sret([N x i8])`]
//!   [`align A`] [`captures(none)` | `captures(address)` |
//!   `captures(address, read_provenance)`] `dereferenceable(N) %v`, the
//!   attributes in LLVM's order, each at most once (the whole
//!   `recant_workloads` crate's `block` passes its `sret` slot with
//!   `captures(address)`); or
//! - `i32 noundef V`, `V` a local `%v` or an `i32` as LLVM prints it
//!   (`crate::gate::Cur::int_of`: in `-2^31..2^31`, no leading zero, no
//!   `-0`; #970: `poly1305::key_gen` passes counter `0`); or
//! - `i64 noundef V` (`V` a local or an `i64` as LLVM prints it) or
//!   `i128 noundef %v` (a local only), #1017: `poly1305::mac` calls
//!   `limbs(v, 0)`; or
//! - `i1 noundef zeroext V`, `V` a local, `true` or `false` (#1025:
//!   `aes128::encrypt_block` calls `round(.., last)` with `false` and
//!   with a flag it computes).
//!
//! `poison`, `undef`, a pointer constant (`ptr null`), another width,
//! `byval`, `inalloca`, `preallocated`, `writeonly`, `musttail` and an
//! indirect callee match no production; the gate's refusal of such a
//! line names its first argument of no production ([`refused`]). The module check ([`check`]): `@f` is a `define` of the
//! module (never a `declare`), and group `#N` is `{ nounwind }` alone.
//! After the inliner, a `call` line left is refused ([`LEFT`]).

use crate::gate::{Cur, Gated};
use crate::gate_index::ModuleIndex;
use crate::lex::Tok;
use crate::target::Target;
use std::collections::HashSet;

/// Why a `call` line is refused where calls are not taken (the text after
/// the inliner).
pub(crate) const LEFT: &str = "a call of a function of the module left after inlining";

/// A pointer argument's optional attributes after `noundef`, in LLVM's
/// order: each at most once.
fn pointer(c: &mut Cur) -> bool {
    if !c.w("ptr noalias nofree noundef") {
        return false;
    }
    c.opt("nonnull");
    c.opt("readonly");
    c.attempt(|c| {
        c.w("sret") && c.p('(') && c.p('[') && c.nat() && c.w("x i8") && c.p(']') && c.p(')')
    });
    c.attempt(|c| c.w("align") && c.pow2());
    c.attempt(|c| {
        c.w("captures")
            && c.p('(')
            && (c.w("none")
                || c.w("address") && {
                    c.attempt(|c| c.p(',') && c.w("read_provenance"));
                    true
                })
            && c.p(')')
    });
    c.wn("dereferenceable") && c.local()
}

/// One argument of the module doc.
fn argument(c: &mut Cur) -> bool {
    c.attempt(pointer)
        || c.attempt(|c| c.w("i32 noundef") && c.val(32))
        || c.attempt(|c| c.w("i64 noundef") && c.val(64))
        || c.attempt(|c| c.w("i128 noundef") && c.local())
        || c.attempt(|c| c.w("i1 noundef zeroext") && (c.local() || c.w("true") || c.w("false")))
}

/// The arguments of a `call` line's tokens `t`: each argument's tokens,
/// split at the commas outside brackets, to the `)` that closes the list.
fn split(t: &[Tok]) -> Vec<&[Tok]> {
    let Some(open) = t.iter().position(|x| *x == Tok::Punct('(')) else {
        return Vec::new();
    };
    let (mut depth, mut from, mut out) = (0usize, open + 1, Vec::new());
    for (k, x) in t.iter().enumerate().skip(open + 1) {
        match x {
            Tok::Punct('(' | '[') => depth += 1,
            Tok::Punct(')') if depth == 0 => {
                out.push(&t[from..k]);
                break;
            }
            Tok::Punct(')' | ']') => depth -= 1,
            Tok::Punct(',') if depth == 0 => {
                out.push(&t[from..k]);
                from = k + 1;
            }
            _ => {}
        }
    }
    out
}

/// The name of a `call void @f(...)` line `t` of no production (no
/// `tail`, `@f` no intrinsic) by its first argument of no production:
/// `` a call argument `A` ``, `A` as LLVM prints it. recant-smt names it
/// in the same words (`llvm_gate_call::refused`).
pub(crate) fn refused(t: &[Tok], target: Target) -> Option<String> {
    let mut c = Cur { t, i: 0, target };
    let callee = |t: &Tok| matches!(t, Tok::Global(n) if !n.starts_with("llvm."));
    if !(c.w("call void") && c.next(callee) && c.p('(')) {
        return None;
    }
    split(t)
        .into_iter()
        .filter(|a| !a.is_empty())
        .find_map(|a| {
            let mut c = Cur { t: a, i: 0, target };
            let ok = argument(&mut c) && c.end();
            (!ok).then(|| format!("a call argument `{}`", crate::gate::printed("", a, false)))
        })
}

/// Each argument of a `call` line's tokens `t` the inliner substitutes:
/// its value token (a local, an integer, `true` or `false`) and its first
/// token's word (`ptr`, `i32`, `i1`, ...).
pub(crate) fn arguments(t: &[Tok]) -> Vec<(Tok, String)> {
    let word = |a: &[Tok]| match a.first() {
        Some(Tok::Word(w)) => w.clone(),
        _ => String::new(),
    };
    split(t)
        .into_iter()
        .filter_map(|a| match a.last() {
            Some(v @ (Tok::Local(_) | Tok::Int(_))) => Some((v.clone(), word(a))),
            Some(v @ Tok::Word(w)) if w == "true" || w == "false" => Some((v.clone(), word(a))),
            _ => None,
        })
        .collect()
}

/// `[tail] call [fastcc] void @f(P, ...) #N` (module doc; `fastcc` requires a
/// pointer argument, and `tail` requires `fastcc`).
pub(crate) fn call(c: &mut Cur) -> bool {
    let tail = c.attempt(|c| c.w("tail"));
    if !c.w("call") {
        return false;
    }
    let fast = c.attempt(|c| c.w("fastcc"));
    let callee = c.w("void")
        && c.next(|t| {
            matches!(t, Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality")
        });
    if !(callee && c.p('(')) {
        return false;
    }
    let mut has_ptr = false;
    let mut arg = |c: &mut Cur| {
        if c.attempt(pointer) {
            has_ptr = true;
            true
        } else {
            argument(c)
        }
    };
    let mut more = arg(c);
    while more && c.p(',') {
        more = arg(c);
    }
    (!tail || fast)
        && (!fast || has_ptr)
        && more
        && c.p(')')
        && c.next(|t| matches!(t, Tok::Group(_)))
}

/// `%v = [tail] call [fastcc] [noundef] [zeroext] iW @f(P, ...) #N` with at
/// least one pointer argument (#507).
pub(crate) fn call_arr(c: &mut Cur) -> bool {
    if !(c.def() && c.opt("tail") && c.w("call")) {
        return false;
    }
    c.opt("fastcc");
    c.opt("noundef");
    let ext = c.attempt(|c| c.w("zeroext"));
    let Some(w @ (1 | 8 | 16 | 32 | 64)) = c.ty_int() else {
        return false;
    };
    if w >= 32 && ext {
        return false;
    }
    let callee = c.next(
        |t| matches!(t, Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality"),
    );
    if !(callee && c.p('(')) {
        return false;
    }
    let mut has_ptr = false;
    let mut arg = |c: &mut Cur| {
        if c.attempt(pointer) {
            has_ptr = true;
            true
        } else {
            argument(c)
        }
    };
    let mut more = arg(c);
    while more && c.p(',') {
        more = arg(c);
    }
    has_ptr && more && c.p(')') && c.next(|t| matches!(t, Tok::Group(_)))
}

/// The local names a `call` line uses, each at its argument's first token
/// (`ptr` or `i32`: an attribute's `[N x i8]` names no argument's type).
pub(crate) fn uses(t: &[Tok]) -> Vec<(String, String)> {
    let (mut depth, mut first, mut out) = (0, None::<String>, Vec::new());
    let open = t.iter().position(|x| *x == Tok::Punct('('));
    for x in open.map_or(&t[..0], |o| &t[o + 1..]) {
        match x {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') if depth == 0 => break,
            Tok::Punct(')') => depth -= 1,
            Tok::Punct(',') if depth == 0 => first = None,
            Tok::Word(w) if first.is_none() => first = Some(w.clone()),
            Tok::Local(n) if depth == 0 => out.push((n.clone(), first.clone().unwrap_or_default())),
            _ => {}
        }
    }
    out
}

/// The callee a gated `call` line names.
pub(crate) fn callee(t: &[Tok]) -> Option<&str> {
    t.iter().find_map(|x| match x {
        Tok::Global(n) => Some(n.as_str()),
        _ => None,
    })
}

/// The module check of the `call` lines of `gated` (the first is module
/// line `first`) in module lines `lines` of `target` (module doc); with
/// `calls` false, any `call` line is refused ([`LEFT`]). `Err`: the line
/// and why.
pub(crate) fn check(
    index: &ModuleIndex<'_>,
    first: usize,
    gated: &[Gated],
    target: Target,
    calls: bool,
) -> Result<(), (usize, String)> {
    let lines = index.lines();
    let mut seen_groups: HashSet<&str> = HashSet::new();
    for (k, (p, toks)) in gated.iter().enumerate() {
        if *p != "call" && *p != "call_arr" && *p != "scall" {
            continue;
        }
        let at = first + k;
        let f = callee(toks).unwrap_or_default();
        if !calls && (*p == "call" || *p == "call_arr") {
            return Err((at, format!("{LEFT}: `@{f}`")));
        }
        if !index.has_define_named(f) {
            return Err((
                at,
                format!("the callee `@{f}` is no function the module defines"),
            ));
        }
        let g_num = toks.iter().rev().find_map(|x| match x {
            Tok::Group(n) => Some(n.as_str()),
            _ => None,
        });
        if let Some(n) = g_num
            && seen_groups.contains(n)
        {
            continue;
        }
        let g = g_num.map_or_else(String::new, |n| format!("#{n}"));
        let what = format!("the attribute group `{g}` of the call to `@{f}`");
        let Some(gk) = g_num.and_then(|n| index.attr(n)) else {
            return Err((at, format!("{what} has no definition in the module")));
        };
        let gl = lines[gk];
        if crate::gate_meta::has_tail(gl) {
            return Err((gk + 1, format!("{what}: a metadata attachment on its line")));
        }
        let t = crate::line::text(gl).map_err(|e| (gk + 1, format!("{what}: {e}")))?;
        let (_, toks) = crate::gate::matched(t, &crate::gate_module::MODULE, target)
            .map_err(|e| (gk + 1, format!("{what}: {e}")))?;
        let inner = toks.iter().skip_while(|x| **x != Tok::Punct('{')).skip(1);
        let words: Vec<&Tok> = inner.take_while(|x| **x != Tok::Punct('}')).collect();
        if !matches!(words.as_slice(), [Tok::Word(w)] if w == "nounwind") {
            return Err((gk + 1, format!("{what}: not `{{ nounwind }}` alone")));
        }
        if let Some(n) = g_num {
            seen_groups.insert(n);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::gate::gate;
    use crate::target::Target;

    const CALL: &str = "  call void @f(ptr noalias nofree noundef sret([64 x i8]) align 4 captures(none) dereferenceable(64) %_10, ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(32) %key, i32 noundef %counter) #17";

    #[test]
    fn the_two_real_calls_and_their_near_misses() {
        let r = Target::Riscv32;
        assert_eq!(gate(CALL, r).map(|g| g.0), Ok("call"));
        let rounds =
            "  call void @g(ptr noalias nofree noundef align 4 dereferenceable(64) %s) #17";
        assert_eq!(gate(rounds, r).map(|g| g.0), Ok("call"));
        // the whole `recant_workloads` crate's `sret` slot
        let whole = CALL.replacen("captures(none)", "captures(address)", 1);
        assert_eq!(gate(&whole, r).map(|g| g.0), Ok("call"));
        // `poly1305::key_gen`'s counter (#970) and the ends of `i32`
        for v in ["0", "7", "-1", "2147483647", "-2147483648"] {
            let line = CALL.replacen("%counter)", &format!("{v})"), 1);
            assert_eq!(gate(&line, r).map(|g| g.0), Ok("call"), "{line}");
        }
        // `aes128::encrypt_block`'s calls of `round(.., last)` (#1025)
        for to in ["false", "true", "%last"] {
            let line = CALL.replacen(
                "i32 noundef %counter",
                &format!("i1 noundef zeroext {to}"),
                1,
            );
            assert_eq!(gate(&line, r).map(|g| g.0), Ok("call"), "{line}");
        }
        // `poly1305::mac`'s calls of `limbs(v, 0)` (#1017)
        for to in ["i64 noundef 0", "i64 noundef %top", "i128 noundef %v"] {
            let line = CALL.replacen("i32 noundef %counter", to, 1);
            assert_eq!(gate(&line, r).map(|g| g.0), Ok("call"), "{line}");
        }
        for (from, to) in [
            ("  call void", "  tail call void"),
            ("%counter)", "poison)"),
            ("%counter)", "undef)"),
            ("%counter)", "2147483648)"),
            ("%counter)", "-2147483649)"),
            ("%counter)", "07)"),
            ("%counter)", "-0)"),
            ("i32 noundef %counter", "i64 noundef poison"),
            ("i32 noundef %counter", "i64 noundef 9223372036854775808"),
            ("i32 noundef %counter", "i128 noundef 0"),
            ("i32 noundef %counter", "i128 %v"),
            ("i32 noundef %counter", "ptr null"),
            ("i32 noundef %counter", "i16 noundef %counter"),
            ("i32 noundef %counter", "i1 noundef zeroext 1"),
            ("i32 noundef %counter", "i1 noundef zeroext undef"),
            ("i32 noundef %counter", "i1 noundef %last"),
            ("i32 noundef %counter", "i1 zeroext %last"),
            ("align 4 captures(none)", "captures(none) align 4"),
            ("noundef sret", "noundef writeonly sret"),
            ("noundef sret", "noundef byval([64 x i8]) sret"),
            ("dereferenceable(64) %_10", "%_10"),
            ("#17", ""),
            ("#17", "#17 [ \"x\"() ]"),
            ("call void @f(", "call i32 @f("),
            ("call void @f(", "call void @llvm.f("),
        ] {
            let line = CALL.replacen(from, to, 1);
            assert_ne!(gate(&line, r).map(|g| g.0), Ok("call"), "{line}");
        }
        // no argument: the `panic` production's (taken only for `noreturn`)
        assert_eq!(gate("  call void @f() #17", r).map(|g| g.0), Ok("panic"));
    }
}
