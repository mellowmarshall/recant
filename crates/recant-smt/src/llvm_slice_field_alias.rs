//! Independent checker validation of field-slice declarations, `memory(...)`
//! heap writability, and `!alias.scope` / `!noalias` isolation for multi-slice
//! and mutable struct-embedded field slices (`crate::llvm_slice_field`, #1825).
//!
//! Written apart from `recant_lift::slice_field_alias` (zero shared code).

use crate::llvm_mem::Reader;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct FieldDecl<'a> {
    pub(super) key: &'a str,
    pub(super) param: &'a str,
    pub(super) arr_idx: usize,
    pub(super) ptr_off: u32,
    pub(super) len_off: u32,
    pub(super) capacity: u32,
    pub(super) mutable: bool,
    pub(super) ptr_loads: Vec<(usize, String)>,
    pub(super) ptr_lines: Vec<usize>,
    pub(super) len_val: Option<String>,
    pub(super) len_blk: Option<usize>,
    pub(super) len_line: Option<usize>,
}

fn decimal_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse::<u32>().ok()
}

fn split_field_key(key: &str) -> Option<(&str, u32, u32, bool)> {
    let (param, tail) = key.split_once('@')?;
    if param.is_empty()
        || param.contains(':')
        || param.contains(char::is_whitespace)
        || tail.contains('@')
    {
        return None;
    }
    let parts: Vec<&str> = tail.split(':').collect();
    match parts.as_slice() {
        [p_tok, l_tok] => Some((param, decimal_u32(p_tok)?, decimal_u32(l_tok)?, false)),
        [p_tok, l_tok, "mut"] => Some((param, decimal_u32(p_tok)?, decimal_u32(l_tok)?, true)),
        _ => None,
    }
}

fn slot_overlaps(a: u32, b: u32) -> bool {
    a < b + 4 && b < a + 4
}

/// Parse and validate `<param>@<ptr_off>:<len_off>[:mut]` field-slice options
/// against `mem`, enforcing `readonly` fixed-size struct regions and pairwise
/// disjoint 4-byte slot offsets per struct parameter.
pub(super) fn parse_decls<'a>(
    field_opts: &[(&'a str, u32)],
    mem: &Reader<'a>,
) -> Result<Vec<FieldDecl<'a>>, String> {
    let mut seen_keys: BTreeSet<&str> = BTreeSet::new();
    let mut decls: Vec<FieldDecl<'a>> = Vec::new();
    for &(key, cap) in field_opts {
        let Some((param, ptr_off, len_off, mutable)) = split_field_key(key) else {
            return Err(format!(
                "malformed field-slice option `{key}` (expected `<param>@<ptr_off>:<len_off>[:mut]`)"
            ));
        };
        if !seen_keys.insert(key) {
            return Err(format!("duplicate field-slice capacity for `%{key}`"));
        }
        if cap == 0 {
            return Err(format!(
                "field-slice capacity 0 for `%{key}`: capacity must be at least 1"
            ));
        }
        let Some(arr_idx) = mem
            .arrays
            .iter()
            .position(|a| a.0 == param)
            .filter(|&i| !mem.is_slice(i))
        else {
            return Err(format!(
                "field-slice region `%{param}` is not a fixed-size `noalias` `dereferenceable` pointer parameter"
            ));
        };
        if !mem.readonly_arrays.contains(&arr_idx) {
            return Err(format!("field-slice region `%{param}` is not `readonly`"));
        }
        let bytes = mem.arrays[arr_idx].1;
        if !ptr_off.is_multiple_of(4) || ptr_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(format!(
                "field-slice pointer offset {ptr_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
            ));
        }
        if !len_off.is_multiple_of(4) || len_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(format!(
                "field-slice length offset {len_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
            ));
        }
        if slot_overlaps(ptr_off, len_off) {
            return Err(format!(
                "overlapping field-slice pointer offset {ptr_off} and length offset {len_off} in `%{param}`"
            ));
        }
        if decls.iter().any(|prev| {
            prev.arr_idx == arr_idx
                && (slot_overlaps(prev.ptr_off, ptr_off)
                    || slot_overlaps(prev.ptr_off, len_off)
                    || slot_overlaps(prev.len_off, ptr_off)
                    || slot_overlaps(prev.len_off, len_off))
        }) {
            return Err(format!(
                "multiple field-slice declarations with overlapping offsets for region `%{param}`"
            ));
        }
        decls.push(FieldDecl {
            key,
            param,
            arr_idx,
            ptr_off,
            len_off,
            capacity: cap,
            mutable,
            ptr_loads: Vec::new(),
            ptr_lines: Vec::new(),
            len_val: None,
            len_blk: None,
            len_line: None,
        });
    }
    Ok(decls)
}

/// Whether `head`'s `attributes #N` group allows default (non-argmem) heap writes.
fn heap_writable(ir: &str, head: &str) -> bool {
    let Ok((_, toks)) = crate::llvm_tail::text(head).and_then(crate::llvm_lex::tokens) else {
        return false;
    };
    let Some(sym_at) = toks.iter().position(|t| t.0.starts_with('@')) else {
        return false;
    };
    let (mut depth, mut after) = (0usize, toks.len());
    for (i, tok) in toks.iter().enumerate().skip(sym_at + 1) {
        match tok.0.as_str() {
            "(" => depth += 1,
            ")" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    after = i + 1;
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
        return true;
    };
    let key = crate::llvm_gate_text::symbol_key(grp);
    let Some(attr_line) = ir.lines().find(|l| {
        crate::llvm_gate_text::module_key(l)
            .is_some_and(|(kind, k)| kind == "attributes" && k == key)
    }) else {
        return true;
    };
    let Ok((_, atoks)) = crate::llvm_tail::text(attr_line).and_then(crate::llvm_lex::tokens) else {
        return false;
    };
    let words: Vec<&str> = atoks.iter().map(|t| t.0.as_str()).collect();
    let Some(m_pos) = words.iter().position(|&w| w == "memory") else {
        return true;
    };
    if words.get(m_pos + 1) != Some(&"(") {
        return false;
    }
    let rest = &words[m_pos + 2..];
    let close = rest.iter().position(|&w| w == ")").unwrap_or(rest.len());
    let mut default_mode = "none";
    for item in rest[..close].split(|&w| w == ",") {
        if let [m] = item {
            default_mode = m;
        }
    }
    matches!(default_mode, "write" | "readwrite")
}

/// Strip a `;` comment outside quoted strings.
fn strip_comment(line: &str) -> &str {
    let mut in_q = false;
    for (i, b) in line.bytes().enumerate() {
        if b == b'"' {
            in_q = !in_q;
        } else if b == b';' && !in_q {
            return &line[..i];
        }
    }
    line
}

/// Parse module metadata scope lists `!ID = !{!a, !b, ...}`.
pub(super) fn parse_scope_lists(ir: &str) -> BTreeMap<u32, BTreeSet<u32>> {
    let mut out = BTreeMap::new();
    for line in ir.lines() {
        let s = strip_comment(line).trim();
        let Some((lhs, rhs)) = s.split_once('=') else {
            continue;
        };
        let Some(id_s) = lhs.trim().strip_prefix('!') else {
            continue;
        };
        let Ok(id) = id_s.parse::<u32>() else {
            continue;
        };
        let Some(inner) = rhs
            .trim()
            .strip_prefix("!{")
            .and_then(|r| r.strip_suffix('}'))
        else {
            continue;
        };
        let mut set = BTreeSet::new();
        let mut ok = true;
        for part in inner.split(',') {
            let Some(m) = part.trim().strip_prefix('!') else {
                ok = false;
                break;
            };
            let Ok(v) = m.parse::<u32>() else {
                ok = false;
                break;
            };
            set.insert(v);
        }
        if ok && !set.is_empty() {
            out.insert(id, set);
        }
    }
    out
}

/// Extract expanded metadata scope IDs for attachment `!{kind} !N` on `raw`.
pub(super) fn attach_scopes(
    raw: &str,
    kind: &str,
    lists: &BTreeMap<u32, BTreeSet<u32>>,
) -> Option<BTreeSet<u32>> {
    let line = strip_comment(raw);
    let mut in_q = false;
    let mut depth = 0i32;
    let mut tail_at = None;
    for (i, b) in line.bytes().enumerate() {
        if b == b'"' {
            in_q = !in_q;
            continue;
        }
        if in_q {
            continue;
        }
        depth += match b {
            b'(' | b'[' | b'{' | b'<' => 1,
            b')' | b']' | b'}' | b'>' => -1,
            _ => 0,
        };
        if b == b',' && depth == 0 && line[i + 1..].trim_start().starts_with('!') {
            tail_at = Some(i);
            break;
        }
    }
    let tail = &line[tail_at?..];
    let prefix = format!("!{kind} !");
    for seg in tail.split(',') {
        if let Some(id_s) = seg.trim().strip_prefix(&prefix) {
            let id = id_s.trim().parse::<u32>().ok()?;
            return lists.get(&id).cloned();
        }
    }
    None
}

/// Enforce `memory(...)` heap writability and `!alias.scope` / `!noalias`
/// separation across declarations on any multi-slice or mutable struct region.
/// Returns, per declaration key, the union of every OTHER declaration's
/// `!alias.scope` IDs on the same struct region.
pub(super) type ScopeMaps<'a> = (
    BTreeMap<&'a str, BTreeSet<u32>>,
    BTreeMap<&'a str, BTreeSet<u32>>,
);

pub(super) fn check_isolation<'a>(
    ir: &str,
    head: &str,
    raw_by_line: &BTreeMap<usize, &str>,
    scope_lists: &BTreeMap<u32, BTreeSet<u32>>,
    decls: &[FieldDecl<'a>],
    clear_keys: &BTreeSet<&str>,
) -> Result<ScopeMaps<'a>, String> {
    if let Some(m) = decls.iter().find(|d| d.mutable)
        && !heap_writable(ir, head)
    {
        return Err(format!(
            "mutable field slice `%{}` requires `memory(readwrite, ...)` heap write permission",
            m.key
        ));
    }
    let mut by_arr: BTreeMap<usize, Vec<&FieldDecl<'a>>> = BTreeMap::new();
    for d in decls {
        by_arr.entry(d.arr_idx).or_default().push(d);
    }
    let mut other_scopes: BTreeMap<&'a str, BTreeSet<u32>> = BTreeMap::new();
    let mut own_scopes: BTreeMap<&'a str, BTreeSet<u32>> = BTreeMap::new();
    for group in by_arr.values() {
        if group.len() <= 1 && !group.iter().any(|d| d.mutable) {
            continue;
        }
        let mut decl_scopes: Vec<(&'a str, BTreeSet<u32>)> = Vec::new();
        for d in group {
            let need_noalias = d.mutable && (group.len() > 1 || !clear_keys.contains(d.key));
            let mut ptr_sc = BTreeSet::new();
            for &ln in &d.ptr_lines {
                let raw = raw_by_line.get(&ln).copied().unwrap_or("");
                let Some(sc) = attach_scopes(raw, "alias.scope", scope_lists) else {
                    return Err(format!(
                        "line {ln}: missing `!alias.scope` metadata on field slice `%{}` pointer load",
                        d.key
                    ));
                };
                if need_noalias {
                    let na =
                        attach_scopes(raw, "noalias", scope_lists).filter(|na| sc.is_disjoint(na));
                    if na.is_none() {
                        return Err(format!(
                            "line {ln}: missing `!noalias` separation on mutable field slice `%{}`",
                            d.key
                        ));
                    }
                } else if d.mutable
                    && let Some(na) = attach_scopes(raw, "noalias", scope_lists)
                    && !sc.is_disjoint(&na)
                {
                    return Err(format!(
                        "line {ln}: missing `!noalias` separation on mutable field slice `%{}`",
                        d.key
                    ));
                }
                ptr_sc.extend(sc);
            }
            if let Some(lln) = d.len_line {
                let raw = raw_by_line.get(&lln).copied().unwrap_or("");
                let Some(lsc) = attach_scopes(raw, "alias.scope", scope_lists) else {
                    return Err(format!(
                        "line {lln}: missing `!alias.scope` metadata on field slice `%{}` length load",
                        d.key
                    ));
                };
                if ptr_sc.is_disjoint(&lsc) {
                    return Err(format!(
                        "line {lln}: mismatched `!alias.scope` between pointer and length loads of field slice `%{}`",
                        d.key
                    ));
                }
                if need_noalias {
                    let lna =
                        attach_scopes(raw, "noalias", scope_lists).filter(|na| lsc.is_disjoint(na));
                    if lna.is_none() {
                        return Err(format!(
                            "line {lln}: missing `!noalias` separation on mutable field slice `%{}` length load",
                            d.key
                        ));
                    }
                } else if d.mutable
                    && let Some(lna) = attach_scopes(raw, "noalias", scope_lists)
                    && !lsc.is_disjoint(&lna)
                {
                    return Err(format!(
                        "line {lln}: missing `!noalias` separation on mutable field slice `%{}` length load",
                        d.key
                    ));
                }
                ptr_sc.extend(lsc);
            }
            own_scopes.insert(d.key, ptr_sc.clone());
            decl_scopes.push((d.key, ptr_sc));
        }
        for (i, (k1, s1)) in decl_scopes.iter().enumerate() {
            let mut others = BTreeSet::new();
            for (j, (k2, s2)) in decl_scopes.iter().enumerate() {
                if i == j {
                    continue;
                }
                if !s1.is_disjoint(s2) {
                    return Err(format!(
                        "overlapping `!alias.scope` between field slices `%{k1}` and `%{k2}`"
                    ));
                }
                others.extend(s2.iter().copied());
            }
            other_scopes.insert(*k1, others);
        }
    }
    Ok((other_scopes, own_scopes))
}
