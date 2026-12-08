//! Derived-pointer use discipline and CFG bounds-guard verification for
//! struct-embedded read-only 1-byte field slices (`crate::slice_field`, #1458).

use crate::error::Error;
use crate::parse::{Reader, parts};
use std::collections::{HashMap, HashSet};

pub(super) struct RawBlk<'a> {
    pub(super) label: String,
    pub(super) insts: Vec<(usize, &'a str)>,
    pub(super) term: Option<(usize, &'a str)>,
}

pub(super) fn strip_gep_flags(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(r) = s
            .strip_prefix("inbounds ")
            .or_else(|| s.strip_prefix("nuw "))
        {
            s = r;
        } else {
            return s;
        }
    }
}

pub(super) fn ptr_local(s: &str) -> Option<&str> {
    s.trim()
        .strip_prefix("ptr")?
        .trim()
        .strip_prefix('%')
        .map(|n| n.trim_matches('"'))
}

pub(super) fn split_blocks<'a>(cleaned: &[(usize, &'a str)]) -> Vec<RawBlk<'a>> {
    let mut blocks: Vec<RawBlk<'a>> = Vec::new();
    for &(ln, raw) in cleaned {
        if raw == "}" {
            break;
        }
        let t = raw.trim();
        if t.is_empty() || t.starts_with("#dbg_") {
            continue;
        }
        if !raw.starts_with(char::is_whitespace) {
            let label = t.trim_end_matches(':').trim_matches('"').to_string();
            blocks.push(RawBlk {
                label,
                insts: Vec::new(),
                term: None,
            });
            continue;
        }
        if blocks.is_empty() {
            blocks.push(RawBlk {
                label: String::new(),
                insts: Vec::new(),
                term: None,
            });
        }
        let cur = blocks.last_mut().expect("block");
        if t.starts_with("br ") || t.starts_with("ret ") || t == "unreachable" {
            cur.term = Some((ln, t));
        } else {
            cur.insts.push((ln, t));
        }
    }
    blocks
}

pub(super) fn is_panic_block(blk: &RawBlk<'_>, noreturn: &[String]) -> bool {
    if !matches!(blk.term, Some((_, "unreachable"))) {
        return false;
    }
    let Some(&(_, last)) = blk.insts.last() else {
        return false;
    };
    let call = last.strip_prefix("tail ").unwrap_or(last);
    let Some(after) = call.strip_prefix("call void @") else {
        return false;
    };
    let callee = after
        .split('(')
        .next()
        .unwrap_or_default()
        .trim_matches('"');
    noreturn.iter().any(|n| n == callee)
}

pub(super) fn parse_icmp(rhs: &str) -> Option<(&str, &str, &str, &str)> {
    let after = rhs.strip_prefix("icmp ")?;
    let after = after.strip_prefix("samesign ").unwrap_or(after);
    let (pred, ops) = after.split_once(' ')?;
    let [a, b] = parts(ops)[..] else {
        return None;
    };
    let (ty, lhs) = a.split_once(' ')?;
    Some((pred, ty.trim(), lhs.trim(), b.trim()))
}

pub(super) fn parse_cond_br(term: &str) -> Option<(Option<&str>, &str, &str)> {
    let rest = term.strip_prefix("br ")?;
    let [c, t, f] = parts(rest)[..] else {
        return None;
    };
    let cond = c.strip_prefix("i1 ")?;
    let cond_local = cond.strip_prefix('%').map(|n| n.trim_matches('"'));
    if cond_local.is_none() && !matches!(cond, "true" | "false") {
        return None;
    }
    Some((
        cond_local,
        t.strip_prefix("label %")?.trim_matches('"'),
        f.strip_prefix("label %")?.trim_matches('"'),
    ))
}

pub(super) fn canon_tok(tok: &str) -> String {
    match tok.strip_prefix('%') {
        Some(n) => format!("%{}", n.trim_matches('"')),
        None => tok.trim().to_string(),
    }
}

fn guard_matches(
    (pred, ty, lhs, rhs): (&str, &str, &str, &str),
    panic_on: bool,
    idx_tok: &str,
    len_tok: &str,
) -> bool {
    if ty != "i32" {
        return false;
    }
    let (lhs, rhs) = (canon_tok(lhs), canon_tok(rhs));
    if !panic_on {
        (pred == "ult" && lhs == idx_tok && rhs == len_tok)
            || (pred == "ugt" && lhs == len_tok && rhs == idx_tok)
    } else {
        (pred == "uge" && lhs == idx_tok && rhs == len_tok)
            || (pred == "ule" && lhs == len_tok && rhs == idx_tok)
    }
}

fn check_bounds_guard(
    r: &Reader,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    load: (usize, usize, &str, u32, Option<&str>),
    (key, l_off, len_ssa): (&str, u32, &str),
) -> Result<(), Error> {
    let (load_blk, ln, dst, const_off, opt_idx) = load;
    if panic_set.contains(&load_blk) {
        return Err(r.unsupported(
            ln,
            format!("field-slice load `%{dst}` inside a panic block"),
        ));
    }
    let idx_tok = match (const_off, opt_idx) {
        (0, Some(ix)) => format!("%{ix}"),
        (k, None) => k.to_string(),
        (k, Some(_)) => {
            return Err(r.unsupported(
                ln,
                format!(
                    "field-slice load `%{dst}` of `%{key}` combines non-zero offset {k} with run-time index"
                ),
            ));
        }
    };
    let len_tok = format!("%{len_ssa}");
    let label_to_idx: HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
    let mut guard_edges: HashSet<(usize, usize)> = HashSet::new();
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        if let Some((cond, t_lbl, f_lbl)) = parse_cond_br(term) {
            let (Some(&ti), Some(&fi)) = (label_to_idx.get(t_lbl), label_to_idx.get(f_lbl)) else {
                continue;
            };
            if !panic_set.contains(&ti) {
                succs[bi].push(ti);
            }
            if !panic_set.contains(&fi) {
                succs[bi].push(fi);
            }
            let guard_target = match (panic_set.contains(&ti), panic_set.contains(&fi)) {
                (false, true) => Some((false, ti)),
                (true, false) => Some((true, fi)),
                _ => None,
            };
            if let (Some(cond_name), Some((panic_on, ok_i))) = (cond, guard_target)
                && let Some(&cmp) = icmps.get(cond_name)
                && guard_matches(cmp, panic_on, &idx_tok, &len_tok)
            {
                guard_edges.insert((bi, ok_i));
            }
        } else if let Some(lbl) = term.strip_prefix("br label %").map(|l| l.trim_matches('"'))
            && let Some(&ti) = label_to_idx.get(lbl)
            && !panic_set.contains(&ti)
        {
            succs[bi].push(ti);
        }
    }
    let reachable = |skip_guards: bool| -> bool {
        let mut seen = HashSet::new();
        let mut stack = vec![0usize];
        while let Some(u) = stack.pop() {
            if u == load_blk {
                return true;
            }
            if seen.insert(u) {
                for &v in &succs[u] {
                    if !skip_guards || !guard_edges.contains(&(u, v)) {
                        stack.push(v);
                    }
                }
            }
        }
        false
    };
    if !reachable(false) || reachable(true) {
        return Err(r.unsupported(
            ln,
            format!(
                "field-slice load `%{dst}` of `%{key}` is not guarded by unsigned bounds check `{idx_tok} < %{len_ssa}` against declared length at byte {l_off}"
            ),
        ));
    }
    Ok(())
}

/// Verify that `ptr_ssa` and every GEP derived from it are used strictly as
/// 1-byte `i8` GEP/load bases, and that every `load i8` through them is
/// strictly guarded by an unsigned bounds check `< len_ssa`.
pub(super) fn check_uses_and_guards(
    r: &Reader,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    (key, l_off, ptr_ssa, len_ssa): (&str, u32, &str, &str),
) -> Result<(), Error> {
    let mut derived: HashMap<String, (u32, Option<String>)> =
        HashMap::from([(ptr_ssa.to_string(), (0, None))]);
    loop {
        let before = derived.len();
        for blk in blocks {
            for &(ln, t) in &blk.insts {
                let Some((lhs, rhs)) = t.split_once(" = ") else {
                    continue;
                };
                let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"')) else {
                    continue;
                };
                if derived.contains_key(name) {
                    continue;
                }
                let Some(rest) = rhs.strip_prefix("getelementptr ") else {
                    continue;
                };
                let ps = parts(strip_gep_flags(rest));
                let [ty, base, idx] = ps.as_slice() else {
                    continue;
                };
                let Some(b) = ptr_local(base) else {
                    continue;
                };
                let Some((const_off, opt_ix)) = derived.get(b).cloned() else {
                    continue;
                };
                if ty.trim() != "i8" {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "non-1-byte `getelementptr` (`{}`) on field slice `%{key}`: only 1-byte `i8` elements are supported",
                            ty.trim()
                        ),
                    ));
                }
                let Some(k) = idx.trim().strip_prefix("i32 ").map(str::trim) else {
                    return Err(r.unsupported(
                        ln,
                        format!("non-`i32` `getelementptr` index on field slice `%{key}`"),
                    ));
                };
                let next = if let Some(ix) = k.strip_prefix('%').map(|n| n.trim_matches('"')) {
                    if opt_ix.is_some() {
                        return Err(r.unsupported(
                            ln,
                            format!("two run-time indexes on field slice `%{key}`"),
                        ));
                    }
                    (const_off, Some(ix.to_string()))
                } else if let Ok(c) = k.parse::<u32>() {
                    let sum = const_off.checked_add(c).ok_or_else(|| {
                        r.unsupported(ln, format!("offset overflow on field slice `%{key}`"))
                    })?;
                    (sum, opt_ix)
                } else {
                    return Err(r.unsupported(
                        ln,
                        format!("unsupported `getelementptr` index `{k}` on field slice `%{key}`"),
                    ));
                };
                derived.insert(name.to_string(), next);
            }
        }
        if derived.len() == before {
            break;
        }
    }
    let mut slice_loads: Vec<(usize, usize, &str, u32, Option<String>)> = Vec::new();
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, t) in blk.insts.iter().chain(blk.term.iter()) {
            let names = crate::line::names(t).map_err(|e| r.unsupported(ln, e))?;
            let mentioned: Vec<&str> = names
                .iter()
                .filter(|(sig, n)| *sig == '%' && derived.contains_key(n.as_str()))
                .map(|(_, n)| n.as_str())
                .collect();
            if mentioned.is_empty() {
                continue;
            }
            if let Some((lhs, rhs)) = t.split_once(" = ") {
                let def_name = lhs.strip_prefix('%').map(|n| n.trim_matches('"'));
                if def_name == Some(ptr_ssa) && rhs.starts_with("load ptr,") {
                    continue;
                }
                if let Some(dn) = def_name
                    && derived.contains_key(dn)
                    && rhs.starts_with("getelementptr ")
                {
                    let ps = parts(strip_gep_flags(rhs.trim_start_matches("getelementptr ")));
                    let idx_mentions_derived = ps.get(2).is_some_and(|i| {
                        crate::line::names(i).ok().is_some_and(|ns| {
                            ns.iter()
                                .any(|(sig, n)| *sig == '%' && derived.contains_key(n.as_str()))
                        })
                    });
                    if !idx_mentions_derived {
                        continue;
                    }
                }
                if let Some(dn) = def_name
                    && let Some(rest) = rhs.strip_prefix("load ")
                {
                    let ps = parts(rest);
                    if let [ty, src, ..] = ps.as_slice()
                        && let Some(q) = ptr_local(src)
                        && let Some((off, opt_ix)) = derived.get(q)
                    {
                        if ty.trim() != "i8" {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "non-1-byte load (`load {}`) through field slice `%{key}`: only 1-byte `i8` elements are supported",
                                    ty.trim()
                                ),
                            ));
                        }
                        if ps.get(2).map(|a| a.trim()) != Some("align 1") {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "over-aligned byte load `%{dn}` through field slice `%{key}` (expected `align 1`)"
                                ),
                            ));
                        }
                        slice_loads.push((bi, ln, dn, *off, opt_ix.clone()));
                        continue;
                    }
                }
            }
            return Err(r.unsupported(
                ln,
                format!(
                    "disallowed use of field-slice pointer `%{}`: loaded pointer may only base `i8` `getelementptr`/`load`",
                    mentioned[0]
                ),
            ));
        }
    }
    for (bi, ln, dst, off, opt_ix) in slice_loads {
        check_bounds_guard(
            r,
            blocks,
            panic_set,
            icmps,
            (bi, ln, dst, off, opt_ix.as_deref()),
            (key, l_off, len_ssa),
        )?;
    }
    Ok(())
}
