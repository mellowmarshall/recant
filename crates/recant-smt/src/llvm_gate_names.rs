//! The type of each local name (#566), trusted: after every line of a
//! function has passed the gate ([`crate::llvm_gate`]), each local name is
//! defined once in the function, and each use of it is at the type of its
//! definition. LLVM's parser rejects every other text (a name used at
//! another type than its definition's, a name defined twice, a use of a
//! name no line defines); before this rule the reader read such text, the
//! lifter lifted a `select` whose condition is an `i32`, and the
//! structural check passed it.
//!
//! The table holds each name's type, from two passes over the gated
//! lines (a `phi` uses a value its loop defines later):
//!
//! 1. **Definitions.** A parameter of the `define` line at its first word
//!    (an attribute after it may name other types: `sret([N x i8])`,
//!    `range(iK lo, hi)`); a label as `label`; a `%v =` at the result
//!    type of its production: `icmp` `i1`; `getelementptr` and `alloca`
//!    `ptr`; `insertvalue` `{ i32, i32 }`; a cast the type after `to`;
//!    `select` its second type word (the chosen values'); an intrinsic
//!    call the type just before the callee; `binary`, `load` and `phi`
//!    their first type word.
//! 2. **Uses.** A local name is used at the type word nearest before it
//!    on its line (`}` ends `{ i32, i32 }`); a `phi`'s block slot (`, %b
//!    ]`) is a `label`; a `call`'s argument is at its first word
//!    (`crate::llvm_gate_call::uses`). Where an operand has no type word of its own (the
//!    second operand of `binary` and `icmp`, a `phi`'s value), the
//!    production gives it the type of the one before it.
//!
//! A global is a `ptr`, and no production takes one where another type
//! goes; constants are typed by the productions. Not covered (no name is
//! used at another type): two names of one type swapped, and the `ret`
//! type against the function's result type. The lifter has the same rule,
//! written apart (`recant_lift`'s `gate_names`).

use crate::llvm_lex::Token;
use std::collections::HashMap;

/// Why a use at another type than its definition's is refused.
const OTHER_TYPE: &str = "a local name used at another type than its definition's";
/// Why a name defined twice in one function is refused.
const TWICE: &str = "a local name defined twice in the function";
/// Why a use of a name the function does not define is refused.
const UNDEFINED: &str = "a local name with no definition in the function";
/// Why a numbered local value or label out of LLVM's slot order is refused.
const OUT_OF_ORDER: &str = "a local name numbered out of order";

/// The slot number if `name` is `%N` for an all-digit `N`.
fn slot_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix('%')?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse::<u32>().ok().map(u64::from))
        .flatten()
}

/// The value type word `w` names, if any (`}` ends `{ i32, i32 }`).
fn type_of(w: &str) -> Option<&str> {
    match w {
        "i1" | "i8" | "i16" | "i32" | "i64" | "i128" | "ptr" | "label" => Some(w),
        "}" => Some("{ i32, i32 }"),
        _ => None,
    }
}

/// The aggregate type closed by `}` at index `close`.
fn brace_type(w: &[&str], close: usize) -> &'static str {
    if w.get(close.wrapping_sub(1)) == Some(&"i1") {
        "{ i32, i1 }"
    } else {
        "{ i32, i32 }"
    }
}

/// Each name the words `w` of a line of production `p` define, with its
/// type.
fn definitions(p: &str, w: &[&str]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if p == "label" {
        if let Some(l) = w.first().and_then(|l| l.strip_suffix(':')) {
            out.push((format!("%{l}"), "label".to_string()));
        }
    } else if p == "define" {
        // the parameters: from `@f (` to its `)`, cut at the commas
        // outside an attribute's parentheses
        let start = w
            .iter()
            .position(|s| s.starts_with('@'))
            .map_or(w.len(), |g| g + 2);
        let (mut depth, mut first): (usize, Option<&str>) = (0, None);
        for s in w.iter().skip(start) {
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
    } else if w.len() > 2 && w[0].starts_with('%') && w[1] == "=" {
        let rest = &w[2..];
        let types: Vec<&str> = rest.iter().filter_map(|s| type_of(s)).collect();
        let result = match p {
            "icmp" => Some("i1"),
            "getelementptr" | "alloca" => Some("ptr"),
            "insertvalue" => Some("{ i32, i32 }"),
            "extractvalue" => match rest.last().copied() {
                Some("0") => Some("i32"),
                Some("1") => Some("i1"),
                _ => None,
            },
            "cast" => types.last().copied(),
            "select" => types.get(1).copied(),
            "intrinsic" => rest
                .iter()
                .position(|s| s.starts_with('@'))
                .and_then(|c| c.checked_sub(1))
                .and_then(|k| {
                    if rest[k] == "}" {
                        Some(brace_type(rest, k))
                    } else {
                        type_of(rest[k])
                    }
                }),
            _ => types.first().copied(),
        };
        out.push((w[0].to_string(), result.unwrap_or_default().to_string()));
    }
    out
}

/// Each local name the words `w` of a line of production `p` use, at its
/// type.
fn uses(p: &str, w: &[&str]) -> Vec<(String, String)> {
    if p == "define" || p == "label" {
        return Vec::new();
    }
    if p == "call" {
        return crate::llvm_gate_call::uses(w);
    }
    let skip = if w.len() > 1 && w[0].starts_with('%') && w[1] == "=" {
        2
    } else {
        0
    };
    let (mut at, mut bracket, mut out) = ("", false, Vec::new());
    for k in skip..w.len() {
        match w[k] {
            "[" => bracket = true,
            "]" => bracket = false,
            s if s.starts_with('%') => {
                let block = p == "phi" && bracket && w[k - 1] == ",";
                out.push((s.to_string(), if block { "label" } else { at }.to_string()));
            }
            "}" => at = brace_type(w, k),
            s => at = type_of(s).unwrap_or(at),
        }
    }
    out
}

/// The rule of the module doc on the lines `read` the gate took of one
/// function (the first is line `first`): `Err` naming the line and the
/// name at the first name defined twice, else at the first use at another
/// type or of an undefined name, in line order.
pub(crate) fn check(first: usize, read: &[(&'static str, Vec<Token>)]) -> Result<(), String> {
    let lines: Vec<(usize, &str, Vec<&str>)> = (first..)
        .zip(read)
        .map(|(n, (p, toks))| (n, *p, toks.iter().map(|t| t.0.as_str()).collect()))
        .collect();
    let mut table: HashMap<String, String> = HashMap::new();
    let (mut expected, mut open_block) = (0u64, false);
    for (n, p, w) in &lines {
        if matches!(*p, "blank" | "end" | "debug") {
            continue;
        }
        if *p == "label" {
            open_block = true;
        } else if *p != "define" && !open_block {
            // An unnamed basic block consumes the next slot without adding a
            // targetable label to `table`.
            expected += 1;
            open_block = true;
        }
        for (name, ty) in definitions(p, w) {
            if let Some(num) = slot_number(&name) {
                if num == u64::from(u32::MAX) {
                    return Err(format!(
                        "line {n}: {OUT_OF_ORDER}: `{name}` (reserved slot)"
                    ));
                }
                if num < expected {
                    return Err(format!(
                        "line {n}: {OUT_OF_ORDER}: `{name}` (expected `%{expected}` or greater)"
                    ));
                }
                expected = num + 1;
            }
            if table.contains_key(&name) {
                return Err(format!("line {n}: {TWICE}: `{name}`"));
            }
            table.insert(name, ty);
        }
        if matches!(*p, "br" | "ret" | "unreachable" | "switch_end") {
            open_block = false;
        }
    }
    for (n, p, w) in &lines {
        for (name, at) in uses(p, w) {
            match table.get(&name) {
                Some(d) if *d == at => {}
                Some(d) => {
                    return Err(format!(
                        "line {n}: {OTHER_TYPE}: `{name}` is `{d}`, used as `{at}`"
                    ));
                }
                None => {
                    return Err(format!("line {n}: {UNDEFINED}: `{name}` (used as `{at}`)"));
                }
            }
        }
    }
    Ok(())
}
