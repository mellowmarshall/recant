//! The checker's `call` production (`crate::llvm_gate`, #766), written
//! apart from the lifter's (`recant_lift::gate_call`). Trusted code: a
//! line of it is replaced by its callee's lines (`crate::llvm_inline`)
//! before any reading. This module uses `std` alone (the gates'
//! differential fuzzer compiles it as it is).
//!
//! `call void @f(` P (`, ` P)* `) #N`: no `tail`, no result, no operand
//! bundle, one argument or more. P is `ptr noalias nofree noundef`, then
//! in LLVM's order and each at most once `readonly`, `sret([N x i8])`,
//! `align A`, `captures(none)`, `captures(address)` or `captures(address,
//! read_provenance)` (the whole `recant_workloads` crate passes `block`'s
//! `sret` slot with `captures(address)`),
//! then `dereferenceable(N) %v`; or `i32 noundef V`, `V` a local or an
//! `i32` as LLVM prints it (`crate::llvm_gate::int_of`; #970: the counter
//! `0` `poly1305::key_gen` passes); or `i64 noundef V` (`V` a local or an
//! `i64` as LLVM prints it) or `i128 noundef %v` (a local alone), #1017:
//! `poly1305::mac` calls `limbs(v, 0)`; or `i1 noundef zeroext V`, `V` a
//! local, `true` or `false` (#1025: `aes128::encrypt_block` passes
//! `round` its `last` flag, `false` and computed). No `poison`, `undef` or pointer
//! constant (`ptr null`), no other width, no `byval`, `inalloca`,
//! `preallocated`, `writeonly` or `musttail`, no indirect callee; a line
//! refused for an argument is named by it ([`refused`]). The module rule
//! ([`check`]): `@f` is a `define` of the module, never a `declare`; the
//! group `#N` is `{ nounwind }` alone (`crate::llvm_gate_decl`'s
//! `GroupRule::Call`). After the inliner no `call` line is taken.

use crate::llvm_gate::{lit, local, nat, one, pow2, value, whole};
use crate::llvm_target::Target;

/// Why a `call` line is refused after the inliner.
pub(crate) const LEFT: &str = "a call of a function of the module left after inlining";

/// The optional pointer attributes after `noundef`, in LLVM's order.
const OPTIONAL: [&str; 4] = [
    "readonly",
    "sret ( [ N x i8 ] )",
    "align A",
    "captures ( none )|captures ( address , read_provenance )|captures ( address )",
];

/// `t` after pattern `p`: literal words, `N` a count, `A` an alignment.
fn pattern<'a, 'b>(t: &'a [&'b str], p: &str) -> Option<&'a [&'b str]> {
    p.split(' ').try_fold(t, |t, w| match w {
        "N" => one(t, nat),
        "A" => one(t, pow2),
        _ => lit(t, w),
    })
}

fn argument<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    if let Some(t) = lit(t, "i32 noundef") {
        return value(t, 32);
    }
    if let Some(t) = lit(t, "i64 noundef") {
        return value(t, 64);
    }
    if let Some(t) = lit(t, "i128 noundef") {
        return one(t, local);
    }
    if let Some(t) = lit(t, "i1 noundef zeroext") {
        return one(t, |s| local(s) || matches!(s, "true" | "false"));
    }
    let mut t = lit(t, "ptr noalias nofree noundef")?;
    for a in OPTIONAL {
        if let Some(rest) = a.split('|').find_map(|alt| pattern(t, alt)) {
            t = rest;
        }
    }
    one(pattern(t, "dereferenceable ( N )")?, local)
}

/// `call void @f(P, ...) #N` (module doc).
pub(crate) fn call(t: &[&str], _: Target) -> bool {
    let read = || {
        let callee = |s: &str| {
            s.strip_prefix('@')
                .is_some_and(|n| !n.starts_with("llvm.") && n != "rust_eh_personality")
        };
        let mut t = argument(lit(one(lit(t, "call void")?, callee)?, "(")?)?;
        while let Some(rest) = lit(t, ",") {
            t = argument(rest)?;
        }
        one(lit(t, ")")?, crate::llvm_gate::group)
    };
    whole(read())
}

/// The arguments of a `call` line's words `w`: each one's words, cut at
/// the commas outside brackets, up to the `)` that ends the list.
fn cut<'a, 'b>(w: &'a [&'b str]) -> Vec<&'a [&'b str]> {
    let Some(open) = w.iter().position(|s| *s == "(") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let (mut depth, mut start) = (0usize, open + 1);
    for k in open + 1..w.len() {
        match w[k] {
            ")" if depth == 0 => {
                out.push(&w[start..k]);
                return out;
            }
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            "," if depth == 0 => {
                out.push(&w[start..k]);
                start = k + 1;
            }
            _ => {}
        }
    }
    out
}

/// The name of the `call void @f(...)` line of words `w` that no
/// production takes (no `tail`, `@f` no intrinsic), by its first argument
/// no production takes: `` a call argument `A` ``, `A` as LLVM prints it.
/// The lifter's gate names it in the same words
/// (`recant_lift::gate_call::refused`).
pub(crate) fn refused(w: &[&str]) -> Option<String> {
    let head = lit(w, "call void")?;
    one(head, |s| s.starts_with('@') && !s.starts_with("@llvm."))?;
    let bad = cut(w)
        .into_iter()
        .find(|a| !a.is_empty() && !matches!(argument(a), Some(rest) if rest.is_empty()))?;
    let text = crate::llvm_gate::llvm_printed(false, false, bad, false);
    Some(format!("a call argument `{text}`"))
}

/// The value word (a local or an integer) and first word (`ptr`, `i32`)
/// of each argument of the `call` line's words `w`: what the inliner puts
/// for each parameter.
pub(crate) fn arguments(w: &[&str]) -> Vec<(String, String)> {
    cut(w)
        .into_iter()
        .filter_map(|a| {
            let (first, last) = (a.first()?, a.last()?);
            let flag = matches!(*last, "true" | "false");
            (local(last) || flag || crate::llvm_gate::int_of(last, 64))
                .then(|| (last.to_string(), first.to_string()))
        })
        .collect()
}

/// Each local name the words `w` of a `call` line use, at its argument's
/// first word (`ptr` or `i32`).
pub(crate) fn uses(w: &[&str]) -> Vec<(String, String)> {
    let open = w.iter().position(|s| *s == "(").map_or(w.len(), |o| o + 1);
    let (mut depth, mut first, mut out) = (0usize, None::<&str>, Vec::new());
    for s in &w[open..] {
        match *s {
            "(" => depth += 1,
            ")" if depth == 0 => break,
            ")" => depth -= 1,
            "," if depth == 0 => first = None,
            _ if s.starts_with('%') && depth == 0 => {
                out.push((s.to_string(), first.unwrap_or_default().to_string()));
            }
            _ if first.is_none() => first = Some(s),
            _ => {}
        }
    }
    out
}

/// The module rule on the `call` lines of `read` (the first is line
/// `first`) in module lines `lines`; with `calls` false every `call` line
/// is refused ([`LEFT`]). The group rule is `crate::llvm_gate_decl`'s.
pub(crate) fn check(
    lines: &[&str],
    first: usize,
    read: &[(&str, Vec<crate::llvm_lex::Token>)],
    calls: bool,
) -> Result<(), String> {
    for (n, (p, toks)) in (first..).zip(read) {
        // a pure scalar call (`crate::llvm_gate_scall`, #1026): the same
        // rule, and it stays after the inliner
        if !matches!(*p, "call" | "scall") {
            continue;
        }
        let f = toks
            .iter()
            .find(|t| t.0.starts_with('@'))
            .map_or("", |t| t.0.as_str());
        if !calls && *p == "call" {
            return Err(format!("line {n}: {LEFT}: `{f}`"));
        }
        let head = format!("{f}(");
        let defined = lines.iter().any(|l| {
            l.split_once(' ')
                .is_some_and(|(k, rest)| k == "define" && rest.contains(&head))
        });
        if !defined {
            return Err(format!(
                "line {n}: the callee `{f}` is no function the module defines"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::llvm_gate::gate;
    use crate::llvm_target::Target;

    const CALL: &str = "  call void @f(ptr noalias nofree noundef sret([64 x i8]) align 4 captures(none) dereferenceable(64) %_10, ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(32) %key, i32 noundef %counter) #17";

    #[test]
    fn the_two_real_calls_and_no_near_miss() {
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
        // `aes128::encrypt_block`'s `round(.., last)` (#1025)
        for v in ["false", "true", "%last"] {
            let line = CALL.replacen(
                "i32 noundef %counter",
                &format!("i1 noundef zeroext {v}"),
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
            ("i32 noundef %counter", "i8 noundef %counter"),
            ("i32 noundef %counter", "i1 noundef zeroext 0"),
            ("i32 noundef %counter", "i1 noundef zeroext poison"),
            ("i32 noundef %counter", "i1 noundef %last"),
            ("i32 noundef %counter", "i1 zeroext %last"),
            ("align 4 captures(none)", "captures(none) align 4"),
            ("noundef sret", "noundef writeonly sret"),
            ("noundef sret", "noundef inalloca([64 x i8]) sret"),
            ("dereferenceable(64) %_10", "%_10"),
            ("#17", ""),
            ("call void @f(", "call i32 @f("),
            ("call void @f(", "call void @llvm.f("),
            ("captures(none)", "captures(none) captures(none)"),
        ] {
            let line = CALL.replacen(from, to, 1);
            assert_ne!(gate(&line, r).map(|g| g.0), Ok("call"), "{line}");
        }
        assert_eq!(gate("  call void @f() #17", r).map(|g| g.0), Ok("panic"));
    }
}
