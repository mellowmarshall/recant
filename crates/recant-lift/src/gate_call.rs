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
//! - `i32 noundef %v`.
//!
//! A constant argument, another width, `byval`, `inalloca`,
//! `preallocated`, `writeonly`, `musttail` and an indirect callee match
//! no production. The module check ([`check`]): `@f` is a `define` of the
//! module (never a `declare`), and group `#N` is `{ nounwind }` alone.
//! After the inliner, a `call` line left is refused ([`LEFT`]).

use crate::gate::{Cur, Gated};
use crate::lex::Tok;
use crate::target::Target;

/// Why a `call` line is refused where calls are not taken (the text after
/// the inliner).
pub(crate) const LEFT: &str = "a call of a function of the module left after inlining";

/// A pointer argument's optional attributes after `noundef`, in LLVM's
/// order: each at most once.
fn pointer(c: &mut Cur) -> bool {
    if !c.w("ptr noalias nofree noundef") {
        return false;
    }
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
    c.attempt(pointer) || c.attempt(|c| c.w("i32 noundef") && c.local())
}

/// `call void @f(P, ...) #N` (module doc).
pub(crate) fn call(c: &mut Cur) -> bool {
    let callee = c.w("call void")
        && c.next(|t| {
            matches!(t, Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality")
        });
    let mut more = callee && c.p('(') && argument(c);
    while more && c.p(',') {
        more = argument(c);
    }
    more && c.p(')') && c.next(|t| matches!(t, Tok::Group(_)))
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
    lines: &[&str],
    first: usize,
    gated: &[Gated],
    target: Target,
    calls: bool,
) -> Result<(), (usize, String)> {
    for (k, (p, toks)) in gated.iter().enumerate() {
        if *p != "call" {
            continue;
        }
        let at = first + k;
        let f = callee(toks).unwrap_or_default();
        if !calls {
            return Err((at, format!("{LEFT}: `@{f}`")));
        }
        let head = format!("@{f}(");
        if !lines
            .iter()
            .any(|l| l.starts_with("define ") && l.contains(&head))
        {
            return Err((
                at,
                format!("the callee `@{f}` is no function the module defines"),
            ));
        }
        let g = toks.iter().rev().find_map(|x| match x {
            Tok::Group(n) => Some(format!("#{n}")),
            _ => None,
        });
        let g = g.unwrap_or_default();
        let what = format!("the attribute group `{g}` of the call to `@{f}`");
        let found = lines
            .iter()
            .enumerate()
            .find(|(_, l)| crate::gate_text::module_def_is(l, "attributes", &g));
        let Some((gk, gl)) = found else {
            return Err((at, format!("{what} has no definition in the module")));
        };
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
        for (from, to) in [
            ("  call void", "  tail call void"),
            ("%counter)", "7)"),
            ("i32 noundef %counter", "i16 noundef %counter"),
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
