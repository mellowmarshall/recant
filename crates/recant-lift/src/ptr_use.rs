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
//! A `getelementptr` inherits its base parameter. A slice iterator's
//! `phi ptr` inherits the unique slice parameter of its incoming values.
//! A known entry seeds the cycle, then every incoming edge must agree
//! after propagation. Copies and fills are already expanded into accesses
//! by `crate::local` and `crate::fixed`. Field slices have their own
//! validated joins in `crate::slice_field_wide`. Their bases are loaded
//! from memory inside the function.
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
    Phi(&'a str, Vec<&'a str>),
    /// A `store` through `p`.
    Store(&'a str),
    /// A `load` through `p`.
    Load(&'a str),
}

fn phi_locals(rhs: &str) -> Option<Vec<&str>> {
    crate::slice_field_wide::parse_phi_ptr(rhs)?
        .into_iter()
        .map(|(value, _)| Some(value.strip_prefix('%')?.trim_matches('"')))
        .collect()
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
        let i = text.rfind(", ptr %")?;
        return first_ptr(&text[i + 2..]).map(Use::Store);
    }
    let (lhs, rhs) = text.split_once(" = ")?;
    let q = lhs.trim().strip_prefix('%')?.trim_matches('"');
    if rhs.starts_with("load ") {
        first_ptr(rhs).map(Use::Load)
    } else if rhs.starts_with("getelementptr ") {
        first_ptr(rhs).map(|p| Use::Step(q, p))
    } else if rhs.starts_with("phi ptr ") {
        Some(Use::Phi(q, phi_locals(rhs).unwrap_or_default()))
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
    slices: &[crate::slice::Slice],
    fields: &crate::slice_field::FieldState,
) -> Result<(), (usize, String)> {
    let ps = params(def, sym);
    let (can_read, can_write) = argmem_access(module_lines, def);
    let uses: Vec<(usize, Use)> = lines
        .iter()
        .filter_map(|(n, raw)| Some((*n, classify(crate::line::text(raw).ok()?)?)))
        .collect();
    let mut root: HashMap<&str, usize> = ps
        .iter()
        .enumerate()
        .map(|(k, p)| (p.0.as_str(), k))
        .collect();
    loop {
        let before = root.len();
        for (_, u) in &uses {
            let (q, k) = match u {
                Use::Step(q, p) => (q, root.get(p)),
                Use::Phi(q, incoming) => (q, incoming.iter().find_map(|p| root.get(p))),
                _ => continue,
            };
            if let Some(&k) = k {
                root.entry(q).or_insert(k);
            }
        }
        if root.len() == before {
            break;
        }
    }
    for (n, u) in &uses {
        if let Use::Phi(q, incoming) = u
            && !fields.owns_phi(q)
            && !root.get(q).is_some_and(|k| {
                slices.iter().any(|s| s.ptr == ps[*k].0)
                    && incoming.iter().all(|p| root.get(p) == Some(k))
            })
        {
            return Err((
                *n,
                format!("pointer `phi` `%{q}` lacks a unique slice parameter"),
            ));
        }
    }
    for (n, u) in &uses {
        match *u {
            Use::Step(..) | Use::Phi(..) => {}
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

#[test]
fn phi_requires_one_placed_parameter_after_propagation() {
    let def = "define void @f(ptr %a, ptr %b, ptr %fixed) {";
    let slices = ["a", "b"].map(|ptr| crate::slice::Slice {
        ptr: ptr.into(),
        len: format!("{ptr}.len"),
        capacity: 4,
    });
    let check_join = |entry: &str, step: &str| {
        let lines = [
            (
                2,
                format!("  %p = phi ptr [ %next, %back ], [ {entry}, %entry ]"),
            ),
            (3, format!("  %next = getelementptr i8, ptr {step}, i64 1")),
        ];
        check(&[], def, "f", &lines, &slices, &Default::default())
    };
    assert_eq!(check_join("%a", "%p"), Ok(()));
    for (entry, step) in [
        ("%a", "%b"),
        ("%a", "%fixed"),
        ("%fixed", "%p"),
        ("%a", "%unknown"),
        ("null", "%p"),
        ("%next", "%p"),
    ] {
        let (line, why) = check_join(entry, step).unwrap_err();
        assert_eq!(line, 2);
        assert!(why.contains("lacks a unique slice parameter"), "{why}");
    }
}

/// Follow stack provenance in use-def order, including a back edge whose
/// definition is printed after the phi. One witness per value suffices to
/// refuse an escape. Every edge is visited at most once, even in cycles.
/// The fixed-array walk may resolve a pointer join exactly. A join still
/// present afterward cannot become an ordinary scalar or a slice iterator.
pub(crate) fn check_stack<'a>(
    lines: impl Iterator<Item = (usize, &'a str)> + Clone,
) -> Result<bool, (usize, String)> {
    if !lines.clone().any(|(_, raw)| raw.contains(" alloca ")) {
        return Ok(false);
    }
    let mut roots = HashMap::new();
    let mut work = Vec::new();
    let mut next = HashMap::<String, Vec<String>>::new();
    let mut sinks = Vec::new();
    let mut joins = Vec::new();
    let mut accesses = Vec::new();
    for (line, raw) in lines {
        let Ok(text) = crate::line::text(raw) else {
            continue;
        };
        let text = text.trim();
        let def = crate::line::assignment(text);
        let rhs = def.as_ref().map_or(text, |(_, rhs)| *rhs);
        let locals = || {
            crate::line::names(rhs)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(sigil, name)| (sigil == '%').then_some(name))
        };
        if let Some((name, rhs)) = &def {
            if rhs.starts_with("alloca ") {
                work.push(name.clone());
                roots.insert(name.clone(), name.clone());
                continue;
            }
            let join = rhs.starts_with("phi ptr ")
                || rhs.starts_with("select i1 ") && rhs.contains(", ptr ");
            let cast = rhs.starts_with("bitcast ptr ");
            if join || cast || rhs.starts_with("getelementptr ") {
                for src in locals() {
                    next.entry(src).or_default().push(name.clone());
                }
                if join || cast {
                    joins.push((line, name.clone(), *rhs));
                }
                continue;
            }
        }
        if let Some(Use::Load(ptr) | Use::Store(ptr)) = classify(text) {
            accesses.push(ptr);
        }
        let call = rhs.strip_prefix("tail ").unwrap_or(rhs);
        let intrinsic = call
            .split_once('@')
            .is_some_and(|(_, callee)| callee.starts_with("llvm."));
        if call.starts_with("call ") && !intrinsic
            || rhs.starts_with("store ptr ")
            || rhs.starts_with("ret ptr ")
            || rhs.starts_with("ptrtoint ")
            || rhs.starts_with("store double ")
            || rhs.starts_with("load ptr,")
        {
            sinks.extend(locals().map(|n| (line, n, rhs)));
        }
    }
    while let Some(src) = work.pop() {
        for name in next.remove(&src).unwrap_or_default() {
            if !roots.contains_key(&name) {
                roots.insert(name.clone(), roots[&src].clone());
                work.push(name);
            }
        }
    }
    for (line, name, rhs) in sinks.into_iter().chain(joins) {
        if let Some(root) = roots.get(&name) {
            let why = format!(
                "stack alloca `%{root}` escapes or has an unsupported pointer use through `%{name}` in `{rhs}`"
            );
            return Err((line, why));
        }
    }
    Ok(accesses.into_iter().any(|ptr| roots.contains_key(ptr)))
}
