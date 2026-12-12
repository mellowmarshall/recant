//! What a function does through its pointer parameters, against what
//! their attributes and the function's `memory(...)` attribute promise
//! (#51, #1368: results written through `&mut` scalars, `&mut [T; N]`
//! arrays and C's `T p[static restrict N]`).
//!
//! The memory reading (`crate::memory`) holds a `noalias`
//! `dereferenceable` pointer parameter as an array only this function
//! reaches: its loaded words are inputs and its stored words results.
//! LLVM makes a store through a `readonly` pointer parameter or under a
//! function `memory(...)` clause that forbids `argmem: write`, and a load
//! through a `writeonly` pointer parameter or under a `memory(...)` clause
//! that forbids `argmem: read`, undefined behaviour: a reading of such a
//! function would give meaning to code that has none. Each is refused by
//! name, on the lines the reading reads:
//!
//! - a `store` through a pointer that reaches a `readonly` parameter, or
//!   any pointer parameter when the function's `memory(...)` forbids
//!   `argmem: write`;
//! - a `load` through a pointer that reaches a `writeonly` parameter, or
//!   any pointer parameter when the function's `memory(...)` forbids
//!   `argmem: read`.
//!
//! A pointer reaches the parameter its `getelementptr` chain starts from.
//! No other pointer value reaches these lines: a copy or a fill
//! (`@llvm.memcpy`, `@llvm.memset`) is already its loads and stores
//! through `getelementptr`s (`crate::local`, `crate::fixed`), and a
//! pointer `phi` or `select` is refused (type `ptr` is outside the
//! subset). The checker reads the same rules on its own (recant-smt
//! `llvm_ptr_use`).
//!
//! **Escapes are refused by use, not by attribute.** A pointer outlives
//! the call only through a use: stored as a value (`store ptr`),
//! converted (`ptrtoint`), compared or selected as a value, or passed to
//! a call. The gate and the readers refuse each such line by name, so no
//! lifted function lets a parameter escape. `captures(none)` is not
//! required: rustc leaves it off `aes128::round`'s `%state` (#1031),
//! whose every use is a load or a store.

use crate::lex::Tok;
use crate::parse::{group, parts};
use std::collections::HashMap;

/// A pointer parameter: its name, `readonly` and `writeonly`.
type Param = (String, bool, bool);

/// Whether the function's attribute group's `memory(...)` clause allows
/// `(argmem read, argmem write)` (default `(true, true)` when no `memory`
/// clause restricts argument memory).
fn argmem_access(module_lines: &[&str], def: &str) -> (bool, bool) {
    let Ok((_, toks)) = crate::line::text(def).and_then(crate::lex::lex) else {
        return (true, true);
    };
    let Some(gpos) = toks.iter().position(|t| matches!(t, Tok::Global(_))) else {
        return (true, true);
    };
    let mut depth = 0usize;
    let mut after = toks.len();
    for (i, t) in toks.iter().enumerate().skip(gpos + 1) {
        match t {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    after = i + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(grp) = toks[after..].iter().find_map(|t| match t {
        Tok::Group(n) => Some(format!("#{n}")),
        _ => None,
    }) else {
        return (true, true);
    };
    let Some(attr_line) = module_lines
        .iter()
        .find(|l| crate::gate_text::module_def_is(l, "attributes", &grp))
    else {
        return (true, true);
    };
    let Ok((_, atoks)) = crate::line::text(attr_line).and_then(crate::lex::lex) else {
        return (true, true);
    };
    let Some(mi) = atoks
        .iter()
        .position(|t| matches!(t, Tok::Word(w) if w == "memory"))
    else {
        return (true, true);
    };
    if atoks.get(mi + 1) != Some(&Tok::Punct('(')) {
        return (true, true);
    }
    let rest = &atoks[mi + 2..];
    let end = rest
        .iter()
        .position(|t| *t == Tok::Punct(')'))
        .unwrap_or(rest.len());
    let mut default_mode = "none";
    let mut argmem_mode = None;
    for seg in rest[..end].split(|t| *t == Tok::Punct(',')) {
        match seg {
            [Tok::Word(m)] => default_mode = m.as_str(),
            [Tok::Word(loc), Tok::Punct(':'), Tok::Word(m)] if loc == "argmem" => {
                argmem_mode = Some(m.as_str());
            }
            _ => {}
        }
    }
    let eff = argmem_mode.unwrap_or(default_mode);
    (
        matches!(eff, "read" | "readwrite"),
        matches!(eff, "write" | "readwrite"),
    )
}

/// The pointer parameters of `def`, the `define` line of `@sym`.
fn params(def: &str, sym: &str) -> Vec<Param> {
    let Some(at) = def.find(&format!("@{sym}(")) else {
        return Vec::new();
    };
    let Some((args, _)) = group(def, at + sym.len() + 1) else {
        return Vec::new();
    };
    parts(args)
        .into_iter()
        .filter(|p| p.starts_with("ptr "))
        .filter_map(|p| {
            let words: Vec<&str> = p.split_whitespace().collect();
            let name = words.last()?.strip_prefix('%')?.trim_matches('"');
            Some((
                name.to_string(),
                words.contains(&"readonly"),
                words.contains(&"writeonly"),
            ))
        })
        .collect()
}

/// The first `ptr %name` operand of `text`.
fn first_ptr(text: &str) -> Option<&str> {
    let (i, m) = text.match_indices("ptr %").next()?;
    let t = &text[i + m.len()..];
    let end = t.find([',', ' ', ')']).unwrap_or(t.len());
    Some(t[..end].trim_matches('"'))
}

/// How an instruction uses a pointer.
enum Use<'a> {
    /// `%q = getelementptr ..., ptr %p, ...`: `q` from `p`.
    Step(&'a str, &'a str),
    /// A `store` through `p`.
    Store(&'a str),
    /// A `load` through `p`.
    Load(&'a str),
}

fn classify(text: &str) -> Option<Use<'_>> {
    let text = text.trim();
    if let Some(after) = text
        .strip_prefix("tail ")
        .unwrap_or(text)
        .strip_prefix("call void @llvm.memset.")
        && let Some((_, args)) = after.split_once('(')
        && let Some(first) = args.split(',').next()
        && let Some(p) = first
            .split_whitespace()
            .last()
            .and_then(|t| t.strip_prefix('%'))
    {
        return Some(Use::Store(p.trim_matches('"')));
    }
    if text.starts_with("store ") {
        // the pointer stored through is the last operand
        let i = text.rfind(", ptr %")?;
        return first_ptr(&text[i + 2..]).map(Use::Store);
    }
    let (lhs, rhs) = text.split_once(" = ")?;
    if rhs.starts_with("load ") {
        first_ptr(rhs).map(Use::Load)
    } else if rhs.starts_with("getelementptr ") {
        let q = lhs.trim().strip_prefix('%')?.trim_matches('"');
        first_ptr(rhs).map(|p| Use::Step(q, p))
    } else {
        None
    }
}

/// Check the pointer parameters of `def` (the `define` line of `@sym`)
/// and its attribute group's `memory(...)` clause against the body `lines`
/// that the reading reads: the line and construct of the first refusal.
pub(crate) fn check(
    module_lines: &[&str],
    def: &str,
    sym: &str,
    lines: &[(usize, String)],
) -> Result<(), (usize, String)> {
    let ps = params(def, sym);
    let (can_read, can_write) = argmem_access(module_lines, def);
    let uses: Vec<(usize, Use)> = lines
        .iter()
        .filter_map(|(n, raw)| Some((*n, classify(crate::line::text(raw).ok()?)?)))
        .collect();
    // each pointer's parameter (an index of `ps`), to a fixed point: a
    // block that defines a step may be printed after one that uses it
    let mut root: HashMap<&str, usize> = ps
        .iter()
        .enumerate()
        .map(|(k, p)| (p.0.as_str(), k))
        .collect();
    let mut grew = true;
    while grew {
        grew = false;
        for (_, u) in &uses {
            if let Use::Step(q, p) = u
                && !root.contains_key(q)
                && let Some(&k) = root.get(p)
            {
                root.insert(q, k);
                grew = true;
            }
        }
    }
    for (n, u) in &uses {
        match *u {
            Use::Step(..) => {}
            Use::Store(p) => {
                if let Some(&k) = root.get(p) {
                    let p = &ps[k].0;
                    if ps[k].1 {
                        return Err((
                            *n,
                            format!("a store through `readonly` pointer parameter `%{p}`"),
                        ));
                    }
                    if !can_write {
                        return Err((
                            *n,
                            format!(
                                "a store through pointer parameter `%{p}` under `memory` without `argmem: write`"
                            ),
                        ));
                    }
                }
            }
            Use::Load(p) => {
                if let Some(&k) = root.get(p) {
                    let p = &ps[k].0;
                    if ps[k].2 {
                        return Err((
                            *n,
                            format!("a load through `writeonly` pointer parameter `%{p}`"),
                        ));
                    }
                    if !can_read {
                        return Err((
                            *n,
                            format!(
                                "a load through pointer parameter `%{p}` under `memory` without `argmem: read`"
                            ),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}
