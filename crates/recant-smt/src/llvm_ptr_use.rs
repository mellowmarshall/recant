//! The checker's own reading of what a function does through its pointer
//! parameters (#51, #1368), independent of the lifter's (`recant_lift`'s
//! `ptr_use`): a reading both share would let one misreading pass both.
//!
//! `crate::llvm_mem` reads a `noalias` `dereferenceable` pointer
//! parameter (rustc's `&mut u32`, `&mut [T; N]`) as words only this
//! function reaches, loaded words inputs and stored words results. That
//! reading is the function's meaning only if the parameter and the
//! function's `memory(...)` attribute keep their promises: LLVM leaves a
//! store through a `readonly` parameter or without `argmem: write`, and a
//! load through a `writeonly` parameter or without `argmem: read`,
//! undefined. So the checker refuses, on the lines it reads:
//!
//! - a `store` whose pointer is derived from a `readonly` parameter, or
//!   any pointer parameter when the function's `memory(...)` forbids
//!   `argmem: write`;
//! - a `load` whose pointer is derived from a `writeonly` parameter, or
//!   any pointer parameter when the function's `memory(...)` forbids
//!   `argmem: read`.
//!
//! "Derived" follows `getelementptr` bases, to a fixed point (a block may
//! be printed before the block that defines a pointer it uses). By the
//! time these lines are read a copy or fill is its loads and stores
//! (`crate::llvm_alloca`, `crate::llvm_fixed`), and a `ptr` value of a
//! `phi` or `select` is refused as a type outside the subset; so no other
//! pointer reaches a parameter here.
//!
//! A parameter that escapes does so through a use (`store ptr`,
//! `ptrtoint`, a pointer compared, selected or passed to a call), and the
//! checker's gate refuses each such line by name; so `captures(none)`
//! itself is not asked for (rustc leaves it off `aes128::round`'s
//! `%state`, whose uses are loads and stores only).

use std::collections::BTreeMap;

/// The local name right after the first `ptr %` at or after byte `from`
/// of `s`.
fn ptr_name(s: &str, from: usize) -> Option<String> {
    let i = from + s.get(from..)?.find("ptr %")? + 5;
    let tail = &s[i..];
    let len = tail
        .char_indices()
        .find(|&(_, c)| matches!(c, ',' | ' ' | ')'))
        .map_or(tail.len(), |(j, _)| j);
    Some(tail[..len].trim_matches('"').to_string())
}

/// A pointer parameter as `(name, readonly, writeonly)`.
fn pointer_param(p: &str) -> Option<(String, bool, bool)> {
    let ws: Vec<&str> = p.split_whitespace().collect();
    if ws.first() != Some(&"ptr") {
        return None;
    }
    let name = ws.last()?.strip_prefix('%')?.trim_matches('"').to_string();
    let has = |a: &str| ws.contains(&a);
    Some((name, has("readonly"), has("writeonly")))
}

/// Effective `(argmem_read, argmem_write)` permissions of the function whose
/// `define` line is `head` in module `ir`.
fn fn_argmem_access(ir: &str, head: &str) -> (bool, bool) {
    let Ok((_, toks)) = crate::llvm_tail::text(head).and_then(crate::llvm_lex::tokens) else {
        return (true, true);
    };
    let Some(sym_at) = toks.iter().position(|t| t.0.starts_with('@')) else {
        return (true, true);
    };
    let mut depth = 0usize;
    let mut after = toks.len();
    for (idx, tok) in toks.iter().enumerate().skip(sym_at + 1) {
        match tok.0.as_str() {
            "(" => depth += 1,
            ")" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    after = idx + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(grp) = toks[after..]
        .iter()
        .map(|t| t.0.as_str())
        .find(|s| crate::llvm_gate::group(s))
    else {
        return (true, true);
    };
    let key = crate::llvm_gate_text::symbol_key(grp);
    let Some(attr_line) = ir.lines().find(|l| {
        crate::llvm_gate_text::module_key(l)
            .is_some_and(|(kind, k)| kind == "attributes" && k == key)
    }) else {
        return (true, true);
    };
    let Ok((_, atoks)) = crate::llvm_tail::text(attr_line).and_then(crate::llvm_lex::tokens) else {
        return (true, true);
    };
    crate::llvm_gate_attr::effective_argmem_access(&atoks)
}

/// Check `params` (the `define` line's parameter texts) and the function's
/// `memory(...)` attribute against the function's read `lines`.
pub(crate) fn check(
    ir: &str,
    head: &str,
    params: &[&str],
    lines: &[(usize, String)],
) -> Result<(), String> {
    let ps: Vec<_> = params.iter().filter_map(|p| pointer_param(p)).collect();
    let (can_read, can_write) = fn_argmem_access(ir, head);
    // each pointer value's parameter (an index of `ps`)
    let mut base: BTreeMap<String, usize> = BTreeMap::new();
    for (k, p) in ps.iter().enumerate() {
        base.insert(p.0.clone(), k);
    }
    let texts: Vec<(usize, &str)> = lines
        .iter()
        .filter_map(|(n, raw)| Some((*n, crate::llvm_tail::text(raw).ok()?.trim())))
        .collect();
    let steps: Vec<(String, String)> = texts
        .iter()
        .filter_map(|(_, t)| {
            let (def, rhs) = t.split_once(" = ")?;
            if !rhs.starts_with("getelementptr ") {
                return None;
            }
            let def = def.strip_prefix('%')?.trim_matches('"').to_string();
            Some((def, ptr_name(rhs, 0)?))
        })
        .collect();
    loop {
        let before = base.len();
        for (def, from) in &steps {
            if let Some(&k) = base.get(from) {
                base.entry(def.clone()).or_insert(k);
            }
        }
        if base.len() == before {
            break;
        }
    }
    for (n, t) in &texts {
        let (k, store) = if let Some(after) = t
            .strip_prefix("tail ")
            .unwrap_or(t)
            .strip_prefix("call void @llvm.memset.")
        {
            let dst = after
                .split_once('(')
                .and_then(|(_, args)| args.split(',').next())
                .and_then(|a| a.split_whitespace().last())
                .and_then(|tok| tok.strip_prefix('%'))
                .map(|p| p.trim_matches('"'));
            match dst.and_then(|p| base.get(p).copied()) {
                Some(k) => (k, true),
                None => continue,
            }
        } else if t.starts_with("store ") {
            let Some(at) = t.rfind(", ptr %") else {
                continue;
            };
            match ptr_name(t, at).and_then(|p| base.get(&p).copied()) {
                Some(k) => (k, true),
                None => continue,
            }
        } else if t
            .split_once(" = ")
            .is_some_and(|(_, r)| r.starts_with("load "))
        {
            match ptr_name(t, 0).and_then(|p| base.get(&p).copied()) {
                Some(k) => (k, false),
                None => continue,
            }
        } else {
            continue;
        };
        let (name, readonly, writeonly) = &ps[k];
        if store && *readonly {
            return Err(format!(
                "line {n}: a store through `readonly` pointer parameter `%{name}`"
            ));
        }
        if store && !can_write {
            return Err(format!(
                "line {n}: a store through pointer parameter `%{name}` under `memory` without `argmem: write`"
            ));
        }
        if !store && *writeonly {
            return Err(format!(
                "line {n}: a load through `writeonly` pointer parameter `%{name}`"
            ));
        }
        if !store && !can_read {
            return Err(format!(
                "line {n}: a load through pointer parameter `%{name}` under `memory` without `argmem: read`"
            ));
        }
    }
    Ok(())
}
