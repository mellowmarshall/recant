//! Alias-scope / `!noalias` isolation and `memory(...)` heap-write checks for
//! multi-slice and mutable struct-embedded field slices (`crate::slice_field`,
//! #1825).

use crate::error::Error;
use crate::lex::Tok;
use crate::memory::Reading;
use crate::parse::Reader;
use std::collections::{HashMap, HashSet};

pub(super) struct Decl<'a> {
    pub(super) key: &'a str,
    pub(super) param: &'a str,
    pub(super) self_arr: usize,
    pub(super) p_off: u32,
    pub(super) l_off: u32,
    pub(super) cap: u32,
    pub(super) mutable: bool,
    pub(super) ptr_loads: Vec<(usize, String)>,
    pub(super) ptr_lines: Vec<usize>,
    pub(super) len_ssa: Option<String>,
    pub(super) len_blk: Option<usize>,
    pub(super) len_line: Option<usize>,
}

fn canon_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse::<u32>().ok()
}

fn parse_spec(key: &str) -> Option<(&str, u32, u32, bool)> {
    let (param, rest) = key.split_once('@')?;
    if param.is_empty()
        || param.contains(':')
        || param.contains(char::is_whitespace)
        || rest.contains('@')
    {
        return None;
    }
    let segs: Vec<&str> = rest.split(':').collect();
    match segs.as_slice() {
        [p_s, l_s] => Some((param, canon_u32(p_s)?, canon_u32(l_s)?, false)),
        [p_s, l_s, "mut"] => Some((param, canon_u32(p_s)?, canon_u32(l_s)?, true)),
        _ => None,
    }
}

/// Parse and validate caller `<param>@<ptr_off>:<len_off>[:mut]` field-slice
/// options, enforcing `readonly` struct regions, aligned in-range offsets, and
/// pairwise disjoint byte offsets on each struct region.
pub(super) fn parse_decls<'a>(
    r: &Reader,
    def_line: usize,
    field_opts: &[(&'a str, u32)],
    mem: &Reading<'a>,
) -> Result<Vec<Decl<'a>>, Error> {
    let mut seen_keys: HashSet<&str> = HashSet::new();
    let mut decls: Vec<Decl<'a>> = Vec::new();
    let overlaps = |a: u32, b: u32| a < b + 4 && b < a + 4;
    for &(key, cap) in field_opts {
        let Some((param, p_off, l_off, mutable)) = parse_spec(key) else {
            return Err(r.unsupported(
                def_line,
                format!(
                    "malformed field-slice option `{key}` (expected `<param>@<ptr_off>:<len_off>[:mut]`)"
                ),
            ));
        };
        if !seen_keys.insert(key) {
            return Err(r.unsupported(
                def_line,
                format!("duplicate field-slice capacity for `%{key}`"),
            ));
        }
        if cap == 0 {
            return Err(r.unsupported(
                def_line,
                format!("field-slice capacity 0 for `%{key}`: capacity must be at least 1"),
            ));
        }
        let Some(self_arr) = mem
            .arrays
            .iter()
            .position(|a| a.0 == param)
            .filter(|&a| !mem.is_slice(a))
        else {
            return Err(r.unsupported(
                def_line,
                format!(
                    "field-slice region `%{param}` is not a fixed-size `noalias` `dereferenceable` pointer parameter"
                ),
            ));
        };
        if !mem.readonly_arrays.contains(&self_arr) {
            return Err(r.unsupported(
                def_line,
                format!("field-slice region `%{param}` is not `readonly`"),
            ));
        }
        let bytes = mem.arrays[self_arr].1;
        if !p_off.is_multiple_of(4) || p_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(r.unsupported(
                def_line,
                format!(
                    "field-slice pointer offset {p_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
                ),
            ));
        }
        if !l_off.is_multiple_of(4) || l_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(r.unsupported(
                def_line,
                format!(
                    "field-slice length offset {l_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
                ),
            ));
        }
        if overlaps(p_off, l_off) {
            return Err(r.unsupported(
                def_line,
                format!(
                    "overlapping field-slice pointer offset {p_off} and length offset {l_off} in `%{param}`"
                ),
            ));
        }
        if decls.iter().any(|prev| {
            prev.self_arr == self_arr
                && (overlaps(prev.p_off, p_off)
                    || overlaps(prev.p_off, l_off)
                    || overlaps(prev.l_off, p_off)
                    || overlaps(prev.l_off, l_off))
        }) {
            return Err(r.unsupported(
                def_line,
                format!(
                    "multiple field-slice declarations with overlapping offsets for region `%{param}`"
                ),
            ));
        }
        decls.push(Decl {
            key,
            param,
            self_arr,
            p_off,
            l_off,
            cap,
            mutable,
            ptr_loads: Vec::new(),
            ptr_lines: Vec::new(),
            len_ssa: None,
            len_blk: None,
            len_line: None,
        });
    }
    Ok(decls)
}

/// Whether `def_text`'s attribute group permits non-argmem (heap) writes.
fn heap_writable(ir: &str, def_text: &str) -> bool {
    let Ok((_, toks)) = crate::line::text(def_text).and_then(crate::lex::lex) else {
        return false;
    };
    let Some(gpos) = toks.iter().position(|t| matches!(t, Tok::Global(_))) else {
        return false;
    };
    let (mut depth, mut after) = (0usize, toks.len());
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
        return true;
    };
    let Some(attr_line) = ir
        .lines()
        .find(|l| crate::gate_text::module_def_is(l, "attributes", &grp))
    else {
        return true;
    };
    let Ok((_, atoks)) = crate::line::text(attr_line).and_then(crate::lex::lex) else {
        return false;
    };
    let Some(mi) = atoks
        .iter()
        .position(|t| matches!(t, Tok::Word(w) if w == "memory"))
    else {
        return true;
    };
    if atoks.get(mi + 1) != Some(&Tok::Punct('(')) {
        return false;
    }
    let rest = &atoks[mi + 2..];
    let end = rest
        .iter()
        .position(|t| *t == Tok::Punct(')'))
        .unwrap_or(rest.len());
    let mut default_mode = "none";
    for seg in rest[..end].split(|t| *t == Tok::Punct(',')) {
        if let [Tok::Word(m)] = seg {
            default_mode = m.as_str();
        }
    }
    matches!(default_mode, "write" | "readwrite")
}

/// Parse module metadata scope lists `!ID = !{!s1, !s2, ...}`.
pub(super) fn parse_scope_lists(ir: &str) -> HashMap<&str, Vec<&str>> {
    let mut out = HashMap::new();
    for line in ir.lines() {
        let s = crate::gate_text::uncommented(line).trim();
        let Some((lhs, rhs)) = s.split_once('=') else {
            continue;
        };
        let Some(id) = lhs.trim().strip_prefix('!') else {
            continue;
        };
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Some(inner) = rhs
            .trim()
            .strip_prefix("!{")
            .and_then(|r| r.strip_suffix('}'))
        else {
            continue;
        };
        let elems: Option<Vec<&str>> = inner
            .split(',')
            .map(|p| {
                let m = p.trim().strip_prefix('!')?;
                (!m.is_empty() && m.bytes().all(|b| b.is_ascii_digit())).then_some(m)
            })
            .collect();
        if let Some(elems) = elems
            && !elems.is_empty()
        {
            out.insert(id, elems);
        }
    }
    out
}

/// Extract expanded scope IDs for metadata attachment `kind` (`"alias.scope"` or
/// `"noalias"`) on raw instruction line `raw`.
pub(super) fn attach_scopes<'a>(
    raw: &str,
    kind: &str,
    lists: &HashMap<&'a str, Vec<&'a str>>,
) -> Option<HashSet<String>> {
    let tail = crate::gate_meta::tail_of(raw)?;
    let prefix = format!("!{kind} !");
    for seg in tail.split(',') {
        if let Some(id) = seg.trim().strip_prefix(&prefix) {
            let elems = lists.get(id.trim())?;
            return Some(elems.iter().map(|s| (*s).to_string()).collect());
        }
    }
    None
}

/// Enforce `memory(...)` heap write permission and `!alias.scope` / `!noalias`
/// separation across declarations on any multi-slice or mutable struct region.
/// Returns, per declaration key, the union of all OTHER declarations'
/// `!alias.scope` IDs on the same struct region.
pub(super) type Isolation<'a> = (
    HashMap<&'a str, HashSet<String>>,
    HashMap<&'a str, HashSet<String>>,
);

pub(super) fn check_isolation<'a>(
    r: &Reader,
    (def_line, def_text): (usize, &str),
    ir: &'a str,
    raw_by_line: &HashMap<usize, &str>,
    scope_lists: &HashMap<&'a str, Vec<&'a str>>,
    decls: &[Decl<'a>],
    clear_keys: &HashSet<&str>,
) -> Result<Isolation<'a>, Error> {
    if let Some(m) = decls.iter().find(|d| d.mutable)
        && !heap_writable(ir, def_text)
    {
        return Err(r.unsupported(
            def_line,
            format!(
                "mutable field slice `%{}` requires `memory(readwrite, ...)` heap write permission",
                m.key
            ),
        ));
    }
    let mut by_arr: HashMap<usize, Vec<&Decl<'a>>> = HashMap::new();
    for d in decls {
        by_arr.entry(d.self_arr).or_default().push(d);
    }
    let mut other_scopes: HashMap<&'a str, HashSet<String>> = HashMap::new();
    let mut own_scopes: HashMap<&'a str, HashSet<String>> = HashMap::new();
    for group in by_arr.values() {
        if group.len() <= 1 && !group.iter().any(|d| d.mutable) {
            continue;
        }
        let mut decl_scopes: Vec<(&'a str, HashSet<String>)> = Vec::new();
        for d in group {
            let need_noalias = d.mutable && (group.len() > 1 || !clear_keys.contains(d.key));
            let mut ptr_sc = HashSet::new();
            for &ln in &d.ptr_lines {
                let raw = raw_by_line.get(&ln).copied().unwrap_or("");
                let Some(sc) = attach_scopes(raw, "alias.scope", scope_lists) else {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "missing `!alias.scope` metadata on field slice `%{}` pointer load",
                            d.key
                        ),
                    ));
                };
                if need_noalias {
                    let na =
                        attach_scopes(raw, "noalias", scope_lists).filter(|na| sc.is_disjoint(na));
                    if na.is_none() {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "missing `!noalias` separation on mutable field slice `%{}`",
                                d.key
                            ),
                        ));
                    }
                } else if d.mutable
                    && let Some(na) = attach_scopes(raw, "noalias", scope_lists)
                    && !sc.is_disjoint(&na)
                {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "missing `!noalias` separation on mutable field slice `%{}`",
                            d.key
                        ),
                    ));
                }
                ptr_sc.extend(sc);
            }
            if let Some(lln) = d.len_line {
                let raw = raw_by_line.get(&lln).copied().unwrap_or("");
                let Some(lsc) = attach_scopes(raw, "alias.scope", scope_lists) else {
                    return Err(r.unsupported(
                        lln,
                        format!(
                            "missing `!alias.scope` metadata on field slice `%{}` length load",
                            d.key
                        ),
                    ));
                };
                if ptr_sc.is_disjoint(&lsc) {
                    return Err(r.unsupported(
                        lln,
                        format!(
                            "mismatched `!alias.scope` between pointer and length loads of field slice `%{}`",
                            d.key
                        ),
                    ));
                }
                if need_noalias {
                    let lna =
                        attach_scopes(raw, "noalias", scope_lists).filter(|na| lsc.is_disjoint(na));
                    if lna.is_none() {
                        return Err(r.unsupported(
                            lln,
                            format!(
                                "missing `!noalias` separation on mutable field slice `%{}` length load",
                                d.key
                            ),
                        ));
                    }
                } else if d.mutable
                    && let Some(lna) = attach_scopes(raw, "noalias", scope_lists)
                    && !lsc.is_disjoint(&lna)
                {
                    return Err(r.unsupported(
                        lln,
                        format!(
                            "missing `!noalias` separation on mutable field slice `%{}` length load",
                            d.key
                        ),
                    ));
                }
                ptr_sc.extend(lsc);
            }
            own_scopes.insert(d.key, ptr_sc.clone());
            decl_scopes.push((d.key, ptr_sc));
        }
        for (i, (k1, s1)) in decl_scopes.iter().enumerate() {
            let mut others = HashSet::new();
            for (j, (k2, s2)) in decl_scopes.iter().enumerate() {
                if i == j {
                    continue;
                }
                if !s1.is_disjoint(s2) {
                    return Err(r.unsupported(
                        def_line,
                        format!(
                            "overlapping `!alias.scope` between field slices `%{k1}` and `%{k2}`"
                        ),
                    ));
                }
                others.extend(s2.iter().cloned());
            }
            other_scopes.insert(*k1, others);
        }
    }
    Ok((other_scopes, own_scopes))
}
