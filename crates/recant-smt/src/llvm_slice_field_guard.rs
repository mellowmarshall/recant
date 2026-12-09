//! Independent checker verification of derived-pointer use discipline and
//! CFG bounds guards for struct-embedded read-only 1-byte field slices
//! (`crate::llvm_slice_field`, #1458).

use crate::llvm_ir::split_top;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Block<'a> {
    pub(super) label: String,
    pub(super) body: Vec<(usize, &'a str)>,
    pub(super) term: Option<(usize, &'a str)>,
}

#[derive(Clone, Debug)]
pub(super) struct Cmp<'a> {
    pub(super) pred: &'a str,
    pub(super) ty: &'a str,
    pub(super) lhs: String,
    pub(super) rhs: String,
}

pub(super) fn bare_local(tok: &str) -> Option<&str> {
    tok.trim().strip_prefix('%').map(|s| s.trim_matches('"'))
}

pub(super) fn ptr_operand(tok: &str) -> Option<&str> {
    bare_local(tok.trim().strip_prefix("ptr ")?)
}

pub(super) fn gep_body(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s
            .strip_prefix("inbounds ")
            .or_else(|| s.strip_prefix("nuw "))
        {
            s = rest;
        } else {
            return s;
        }
    }
}

pub(super) fn local_mentions(text: &str) -> Vec<String> {
    let Ok((_, toks)) = crate::llvm_lex::tokens(text) else {
        return Vec::new();
    };
    toks.into_iter()
        .filter_map(|t| {
            t.0.strip_prefix('%')
                .map(|n| n.trim_matches('"').to_string())
        })
        .collect()
}

pub(super) fn collect_blocks<'a>(cleaned: &[(usize, &'a str)]) -> Vec<Block<'a>> {
    let mut out: Vec<Block<'a>> = Vec::new();
    for &(ln, raw) in cleaned {
        if raw.starts_with('}') {
            break;
        }
        let s = raw.trim();
        if s.is_empty() || s.starts_with("#dbg_") {
            continue;
        }
        if !raw.starts_with(char::is_whitespace) {
            let lbl = s.trim_end_matches(':').trim_matches('"').to_string();
            out.push(Block {
                label: lbl,
                body: Vec::new(),
                term: None,
            });
            continue;
        }
        if out.is_empty() {
            out.push(Block {
                label: String::new(),
                body: Vec::new(),
                term: None,
            });
        }
        let b = out.last_mut().expect("active block");
        if s.starts_with("br ") || s.starts_with("ret ") || s == "unreachable" {
            b.term = Some((ln, s));
        } else {
            b.body.push((ln, s));
        }
    }
    out
}

pub(super) fn block_panics(blk: &Block<'_>, noreturn: &[String]) -> bool {
    if !matches!(blk.term, Some((_, "unreachable"))) {
        return false;
    }
    let Some(&(_, call_line)) = blk.body.last() else {
        return false;
    };
    let rest = call_line.strip_prefix("tail ").unwrap_or(call_line);
    let Some(after) = rest.strip_prefix("call void @") else {
        return false;
    };
    let callee = after
        .split('(')
        .next()
        .unwrap_or_default()
        .trim_matches('"');
    noreturn.iter().any(|f| f == callee)
}

pub(super) fn read_icmp(rhs: &str) -> Option<Cmp<'_>> {
    let s = rhs.strip_prefix("icmp ")?;
    let s = s.strip_prefix("samesign ").unwrap_or(s);
    let (pred, rest) = s.split_once(' ')?;
    let ps = split_top(rest);
    let [a, b] = ps.as_slice() else {
        return None;
    };
    let (ty, lhs) = a.split_once(' ')?;
    let norm = |v: &str| match bare_local(v) {
        Some(n) => format!("%{n}"),
        None => v.trim().to_string(),
    };
    Some(Cmp {
        pred,
        ty: ty.trim(),
        lhs: norm(lhs),
        rhs: norm(b),
    })
}

pub(super) fn read_cond_br(term: &str) -> Option<(Option<&str>, &str, &str)> {
    let ps = split_top(term.strip_prefix("br ")?);
    let [cond, t, f] = ps.as_slice() else {
        return None;
    };
    let c = cond.strip_prefix("i1 ")?.trim();
    let cond_local = bare_local(c);
    if cond_local.is_none() && !matches!(c, "true" | "false") {
        return None;
    }
    Some((
        cond_local,
        bare_local(t.strip_prefix("label ")?)?,
        bare_local(f.strip_prefix("label ")?)?,
    ))
}

fn valid_guard(cmp: &Cmp<'_>, panic_on_true: bool, idx_tok: &str, len_tok: &str) -> bool {
    if cmp.ty != "i32" {
        return false;
    }
    if !panic_on_true {
        (cmp.pred == "ult" && cmp.lhs == idx_tok && cmp.rhs == len_tok)
            || (cmp.pred == "ugt" && cmp.lhs == len_tok && cmp.rhs == idx_tok)
    } else {
        (cmp.pred == "uge" && cmp.lhs == idx_tok && cmp.rhs == len_tok)
            || (cmp.pred == "ule" && cmp.lhs == len_tok && cmp.rhs == idx_tok)
    }
}

fn verify_guarded(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    cmps: &BTreeMap<String, Cmp<'_>>,
    load: (usize, usize, &str, u32, Option<&str>),
    (key, len_off, len_ssa): (&str, u32, &str),
) -> Result<(), String> {
    let (target_blk, ln, dst, const_off, dyn_ix) = load;
    if panics.contains(&target_blk) {
        return Err(format!(
            "line {ln}: field-slice load `%{dst}` inside a panic block"
        ));
    }
    let idx_tok = match (const_off, dyn_ix) {
        (0, Some(ix)) => format!("%{ix}"),
        (k, None) => k.to_string(),
        (k, Some(_)) => {
            return Err(format!(
                "line {ln}: field-slice load `%{dst}` of `%{key}` combines non-zero offset {k} with run-time index"
            ));
        }
    };
    let len_tok = format!("%{len_ssa}");
    let idx_of: BTreeMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
    let mut guarded_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        if let Some((c_name, t_lbl, f_lbl)) = read_cond_br(term) {
            let (Some(&ti), Some(&fi)) = (idx_of.get(t_lbl), idx_of.get(f_lbl)) else {
                continue;
            };
            if !panics.contains(&ti) {
                adj[bi].push(ti);
            }
            if !panics.contains(&fi) {
                adj[bi].push(fi);
            }
            let edge = match (panics.contains(&ti), panics.contains(&fi)) {
                (false, true) => Some((false, ti)),
                (true, false) => Some((true, fi)),
                _ => None,
            };
            if let (Some(name), Some((panic_on_true, ok_blk))) = (c_name, edge)
                && let Some(cmp) = cmps.get(name)
                && valid_guard(cmp, panic_on_true, &idx_tok, &len_tok)
            {
                guarded_edges.insert((bi, ok_blk));
            }
        } else if let Some(lbl) = term.strip_prefix("br label ").and_then(bare_local)
            && let Some(&ti) = idx_of.get(lbl)
            && !panics.contains(&ti)
        {
            adj[bi].push(ti);
        }
    }
    let reaches = |drop_guards: bool| -> bool {
        let mut vis = BTreeSet::new();
        let mut work = vec![0usize];
        while let Some(u) = work.pop() {
            if u == target_blk {
                return true;
            }
            if vis.insert(u) {
                for &v in &adj[u] {
                    if !drop_guards || !guarded_edges.contains(&(u, v)) {
                        work.push(v);
                    }
                }
            }
        }
        false
    };
    if !reaches(false) || reaches(true) {
        return Err(format!(
            "line {ln}: field-slice load `%{dst}` of `%{key}` is not guarded by unsigned bounds check `{idx_tok} < %{len_ssa}` against declared length at byte {len_off}"
        ));
    }
    Ok(())
}

/// Verify that `ptr_ssa` and every GEP derived from it are used strictly as
/// 1-byte `i8` GEP/load bases, and that every `load i8` through them is
/// strictly guarded by an unsigned bounds check `< len_ssa`.
pub(super) fn verify_uses_and_guards(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    cmps: &BTreeMap<String, Cmp<'_>>,
    (key, len_off, ptr_ssa, len_ssa): (&str, u32, &str, &str),
) -> Result<(), String> {
    let mut derived: BTreeMap<String, (u32, Option<String>)> =
        BTreeMap::from([(ptr_ssa.to_string(), (0, None))]);
    loop {
        let count = derived.len();
        for blk in blocks {
            for &(ln, s) in &blk.body {
                let Some((lhs, rhs)) = s.split_once(" = ") else {
                    continue;
                };
                let Some(def) = bare_local(lhs) else {
                    continue;
                };
                if derived.contains_key(def) {
                    continue;
                }
                let Some(tail) = rhs.strip_prefix("getelementptr ") else {
                    continue;
                };
                let ps = split_top(gep_body(tail));
                let [ty, base, idx] = ps.as_slice() else {
                    continue;
                };
                let Some(b) = ptr_operand(base) else {
                    continue;
                };
                let Some((off, opt_ix)) = derived.get(b).cloned() else {
                    continue;
                };
                if ty.trim() != "i8" {
                    return Err(format!(
                        "line {ln}: non-1-byte `getelementptr` (`{}`) on field slice `%{key}`: only 1-byte `i8` elements are supported",
                        ty.trim()
                    ));
                }
                let Some(ix_str) = idx.trim().strip_prefix("i32 ").map(str::trim) else {
                    return Err(format!(
                        "line {ln}: non-`i32` `getelementptr` index on field slice `%{key}`"
                    ));
                };
                let step = if let Some(loc) = bare_local(ix_str) {
                    if opt_ix.is_some() {
                        return Err(format!(
                            "line {ln}: two run-time indexes on field slice `%{key}`"
                        ));
                    }
                    (off, Some(loc.to_string()))
                } else if let Ok(c) = ix_str.parse::<u32>() {
                    let sum = off.checked_add(c).ok_or_else(|| {
                        format!("line {ln}: offset overflow on field slice `%{key}`")
                    })?;
                    (sum, opt_ix)
                } else {
                    return Err(format!(
                        "line {ln}: unsupported `getelementptr` index `{ix_str}` on field slice `%{key}`"
                    ));
                };
                derived.insert(def.to_string(), step);
            }
        }
        if derived.len() == count {
            break;
        }
    }
    let mut loads: Vec<(usize, usize, &str, u32, Option<String>)> = Vec::new();
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, s) in blk.body.iter().chain(blk.term.iter()) {
            let hits: Vec<String> = local_mentions(s)
                .into_iter()
                .filter(|n| derived.contains_key(n.as_str()))
                .collect();
            if hits.is_empty() {
                continue;
            }
            if let Some((lhs, rhs)) = s.split_once(" = ") {
                let def = bare_local(lhs);
                if def == Some(ptr_ssa) && rhs.starts_with("load ptr,") {
                    continue;
                }
                if let Some(dn) = def
                    && derived.contains_key(dn)
                    && let Some(tail) = rhs.strip_prefix("getelementptr ")
                {
                    let ps = split_top(gep_body(tail));
                    let idx_uses_derived = ps.get(2).is_some_and(|i| {
                        local_mentions(i)
                            .iter()
                            .any(|n| derived.contains_key(n.as_str()))
                    });
                    if !idx_uses_derived {
                        continue;
                    }
                }
                if let Some(dn) = def
                    && let Some(tail) = rhs.strip_prefix("load ")
                {
                    let ps = split_top(tail);
                    if let [ty, src, ..] = ps.as_slice()
                        && let Some(q) = ptr_operand(src)
                        && let Some((off, opt_ix)) = derived.get(q)
                    {
                        if ty.trim() != "i8" {
                            return Err(format!(
                                "line {ln}: non-1-byte load (`load {}`) through field slice `%{key}`: only 1-byte `i8` elements are supported",
                                ty.trim()
                            ));
                        }
                        if ps.get(2).map(|a| a.trim()) != Some("align 1") {
                            return Err(format!(
                                "line {ln}: over-aligned byte load `%{dn}` through field slice `%{key}` (expected `align 1`)"
                            ));
                        }
                        loads.push((bi, ln, dn, *off, opt_ix.clone()));
                        continue;
                    }
                }
            }
            return Err(format!(
                "line {ln}: disallowed use of field-slice pointer `%{}`: loaded pointer may only base `i8` `getelementptr`/`load`",
                hits[0]
            ));
        }
    }
    for (bi, ln, dst, off, opt_ix) in loads {
        verify_guarded(
            blocks,
            panics,
            cmps,
            (bi, ln, dst, off, opt_ix.as_deref()),
            (key, len_off, len_ssa),
        )?;
    }
    Ok(())
}
