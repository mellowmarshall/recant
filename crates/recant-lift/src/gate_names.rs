//! The type of each local name (#566): after every line of a function
//! has passed the gate (`crate::gate`), each local name must be defined
//! once in the function, and each use of it must be at the type of its
//! definition. LLVM's parser rejects every other text (a name defined
//! with one type and used at another, a name defined twice, a use of a
//! name no line defines), and the readers read such text: a `select`
//! whose condition is an `i32` was lifted, and the structural check
//! passed it (#566's finding on main).
//!
//! A table of each name's type, in two passes over the gated lines (a
//! `phi` uses a value its loop defines later):
//!
//! 1. **Definitions.** Each parameter of the `define` line at its first
//!    token (its attributes may hold other type words: `sret([N x i8])`,
//!    `range(iK lo, hi)`); each label as `label`; each `%v =` at its
//!    production's result type: `i1` for `icmp`, `ptr` for
//!    `getelementptr` and `alloca`, `{ i32, i32 }` for `insertvalue`, the
//!    type after `to` for a cast, the type of the chosen values for
//!    `select`, the type before the callee for an intrinsic call, and the
//!    line's first type word for `binary`, `load` and `phi`.
//! 2. **Uses.** A local name at the type word nearest before it on its
//!    line (`}` closes `{ i32, i32 }`), but a `phi`'s block slot (`, %b ]`)
//!    is a `label`. In every production the operand that has no type word
//!    of its own (the second operand of `binary` and `icmp`, a `phi`'s
//!    value) has the type of the one before it.
//!
//! Globals need no entry: each is a `ptr`, and the productions take one
//! only where a `ptr` goes. Constants are typed by the productions
//! themselves. Not covered (no name is used at another type): two names of
//! one type swapped, and the `ret` type against the function's result type.
//! recant-smt has the same rule, written apart (`llvm_gate_names`).

use crate::gate::Gated;
use crate::lex::Tok;
use std::collections::HashMap;

/// Why a use at another type than its definition's is refused.
pub(crate) const OTHER_TYPE: &str = "a local name used at another type than its definition's";
/// Why a name defined twice in one function is refused.
pub(crate) const TWICE: &str = "a local name defined twice in the function";
/// Why a use of a name no line of the function defines is refused.
pub(crate) const UNDEFINED: &str = "a local name with no definition in the function";

/// The type a word names, if it is one of the gate's value types.
fn ty(t: &Tok) -> Option<&str> {
    match t {
        Tok::Word(w) if ["i1", "i8", "i16", "i32", "i64", "ptr", "label"].contains(&w.as_str()) => {
            Some(w)
        }
        Tok::Punct('}') => Some("{ i32, i32 }"),
        _ => None,
    }
}

/// The names line `t` of production `p` defines, each with its type.
fn defined(p: &str, t: &[Tok]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match (p, t) {
        ("label", [Tok::Label(n)]) => out.push((n.clone(), "label".to_string())),
        ("define", _) => {
            // the parameters: after `@f(`, split at the commas outside
            // their attributes' parentheses, to the list's `)`
            let at = t.iter().position(|x| matches!(x, Tok::Global(_)));
            let (mut depth, mut first) = (0, None);
            for x in at.map_or(&t[..0], |g| &t[g + 2..]) {
                match x {
                    Tok::Punct('(') => depth += 1,
                    Tok::Punct(')') if depth == 0 => break,
                    Tok::Punct(')') => depth -= 1,
                    Tok::Punct(',') if depth == 0 => first = None,
                    Tok::Word(w) if first.is_none() => first = Some(w.clone()),
                    Tok::Local(n) if depth == 0 => {
                        out.push((n.clone(), first.clone().unwrap_or_default()))
                    }
                    _ => {}
                }
            }
        }
        (_, [Tok::Local(n), Tok::Punct('='), rest @ ..]) => {
            let types: Vec<&str> = rest.iter().filter_map(ty).collect();
            let callee = rest.iter().position(|x| matches!(x, Tok::Global(_)));
            let result = match p {
                "icmp" => Some("i1"),
                "getelementptr" | "alloca" => Some("ptr"),
                "insertvalue" => Some("{ i32, i32 }"),
                "cast" => types.last().copied(),
                "select" => types.get(1).copied(),
                "intrinsic" => callee
                    .and_then(|c| c.checked_sub(1))
                    .and_then(|k| ty(&rest[k])),
                _ => types.first().copied(),
            };
            out.push((n.clone(), result.unwrap_or_default().to_string()));
        }
        _ => {}
    }
    out
}

/// The local names line `t` of production `p` uses, each at its type.
fn used(p: &str, t: &[Tok]) -> Vec<(String, String)> {
    let from = match t {
        [Tok::Local(_), Tok::Punct('='), ..] => 2,
        _ if p == "define" || p == "label" => t.len(),
        _ => 0,
    };
    let (mut at, mut bracket, mut out) = (String::new(), false, Vec::new());
    for (k, x) in t.iter().enumerate().skip(from) {
        match x {
            Tok::Punct('[') => bracket = true,
            Tok::Punct(']') => bracket = false,
            Tok::Local(n) => {
                let block = p == "phi" && bracket && t[k - 1] == Tok::Punct(',');
                let here = if block { "label" } else { at.as_str() };
                out.push((n.clone(), here.to_string()));
            }
            _ => {
                if let Some(w) = ty(x) {
                    at = w.to_string();
                }
            }
        }
    }
    out
}

/// The rule of the module doc on the gated lines `gated` of one function
/// (the first is module line `first`, 1-based): `Err` (the line, and why
/// with the name) at the first name defined twice, else at the first use
/// at another type or of an undefined name, in line order.
pub(crate) fn check(first: usize, gated: &[Gated]) -> Result<(), (usize, String)> {
    let mut table: HashMap<String, String> = HashMap::new();
    for (k, (p, t)) in gated.iter().enumerate() {
        for (n, ty) in defined(p, t) {
            if table.insert(n.clone(), ty).is_some() {
                return Err((first + k, format!("{TWICE}: `%{n}`")));
            }
        }
    }
    for (k, (p, t)) in gated.iter().enumerate() {
        for (n, at) in used(p, t) {
            match table.get(&n) {
                Some(d) if *d == at => {}
                Some(d) => {
                    let why = format!("{OTHER_TYPE}: `%{n}` is `{d}`, used as `{at}`");
                    return Err((first + k, why));
                }
                None => return Err((first + k, format!("{UNDEFINED}: `%{n}` (used as `{at}`)"))),
            }
        }
    }
    Ok(())
}
