//! Independent checker verification of classification, use discipline,
//! dominance, and CFG bounds guards for 8-byte (`2 x i32`) read-only struct
//! field slices (`crate::llvm_slice_field_wide`, #1488).

use crate::llvm_ir::split_top;
use crate::llvm_slice_field_guard::{
    Block, Cmp, bare_local, gep_body, local_mentions, ptr_operand, read_cond_br,
};
use crate::llvm_slice_field_wide::{ElemOrigin, IndexExpr, NodeKind, PtrNode, read_phi_ptr};
use std::collections::{BTreeMap, BTreeSet};

/// Classify whether field-slice pointer loads `ptr_loads` belong to an 8-byte
/// (`2 x i32`) struct-element slice rather than a 1-byte `i8` slice.
pub(super) fn classify_wide(blocks: &[Block<'_>], ptr_loads: &[(usize, String)]) -> bool {
    let mut seen: BTreeSet<&str> = ptr_loads.iter().map(|(_, n)| n.as_str()).collect();
    let (mut has_wide_gep, mut has_byte_dyn_gep) = (false, false);
    loop {
        let count = seen.len();
        for blk in blocks {
            for &(_, s) in &blk.body {
                let Some((lhs, rhs)) = s.split_once(" = ") else {
                    continue;
                };
                let Some(def) = bare_local(lhs) else {
                    continue;
                };
                if seen.contains(def) {
                    continue;
                }
                if let Some(tail) = rhs.strip_prefix("getelementptr ") {
                    let ps = split_top(gep_body(tail));
                    if let [ty, base, idx] = ps.as_slice()
                        && let Some(b) = ptr_operand(base)
                        && seen.contains(b)
                    {
                        match ty.trim() {
                            "[8 x i8]" => {
                                has_wide_gep = true;
                                seen.insert(def);
                            }
                            "i8" => {
                                if idx
                                    .trim()
                                    .strip_prefix("i32 ")
                                    .is_some_and(|k| k.trim().starts_with('%'))
                                {
                                    has_byte_dyn_gep = true;
                                }
                                seen.insert(def);
                            }
                            _ => {}
                        }
                    }
                } else if let Some(edges) = read_phi_ptr(rhs)
                    && edges
                        .iter()
                        .any(|(v, _)| bare_local(v).is_some_and(|n| seen.contains(n)))
                {
                    seen.insert(def);
                }
            }
        }
        if seen.len() == count {
            break;
        }
    }
    if has_wide_gep {
        return true;
    }
    let (mut has_i32_load, mut has_i8_load) = (false, false);
    for blk in blocks {
        for &(_, s) in &blk.body {
            if let Some((_, rhs)) = s.split_once(" = ")
                && let Some(tail) = rhs.strip_prefix("load ")
            {
                let ps = split_top(tail);
                if let [ty, src, ..] = ps.as_slice()
                    && let Some(q) = ptr_operand(src)
                    && seen.contains(q)
                {
                    match ty.trim() {
                        "i32" => has_i32_load = true,
                        "i8" => has_i8_load = true,
                        _ => {}
                    }
                }
            }
        }
    }
    if has_byte_dyn_gep || has_i8_load {
        return false;
    }
    has_i32_load
}

pub(super) fn non_panic_graph<'a>(
    blocks: &'a [Block<'a>],
    panics: &BTreeSet<usize>,
) -> (BTreeMap<&'a str, usize>, Vec<Vec<usize>>) {
    let idx_of: BTreeMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        if let Some((_, t_lbl, f_lbl)) = read_cond_br(term) {
            if let Some(&ti) = idx_of.get(t_lbl)
                && !panics.contains(&ti)
            {
                adj[bi].push(ti);
            }
            if let Some(&fi) = idx_of.get(f_lbl)
                && !panics.contains(&fi)
            {
                adj[bi].push(fi);
            }
        } else if let Some(lbl) = term.strip_prefix("br label ").and_then(bare_local)
            && let Some(&ti) = idx_of.get(lbl)
            && !panics.contains(&ti)
        {
            adj[bi].push(ti);
        }
    }
    (idx_of, adj)
}

pub(super) fn path_exists(adj: &[Vec<usize>], start: usize, goal: usize) -> bool {
    let mut vis = BTreeSet::new();
    let mut work = vec![start];
    while let Some(u) = work.pop() {
        if u == goal {
            return true;
        }
        if vis.insert(u) {
            work.extend(adj[u].iter().copied());
        }
    }
    false
}

pub(super) fn block_dominates(adj: &[Vec<usize>], dom: usize, goal: usize) -> bool {
    if dom == goal {
        return true;
    }
    let mut vis = BTreeSet::new();
    let mut work = vec![0usize];
    while let Some(u) = work.pop() {
        if u == dom {
            continue;
        }
        if u == goal {
            return false;
        }
        if vis.insert(u) {
            work.extend(adj[u].iter().copied());
        }
    }
    true
}

fn edge_guards(
    cmp: &Cmp<'_>,
    taken_true: bool,
    const_idx: Option<u32>,
    idx_tok: &str,
    len_tok: &str,
) -> bool {
    if cmp.ty != "i32" {
        return false;
    }
    let dyn_ok = if taken_true {
        (cmp.pred == "ult" && cmp.lhs == idx_tok && cmp.rhs == len_tok)
            || (cmp.pred == "ugt" && cmp.lhs == len_tok && cmp.rhs == idx_tok)
    } else {
        (cmp.pred == "uge" && cmp.lhs == idx_tok && cmp.rhs == len_tok)
            || (cmp.pred == "ule" && cmp.lhs == len_tok && cmp.rhs == idx_tok)
    };
    if dyn_ok {
        return true;
    }
    let Some(k) = const_idx else {
        return false;
    };
    let const_against_len = |side_len: &str, side_c: &str| -> Option<u32> {
        (side_len == len_tok && side_c.bytes().all(|b| b.is_ascii_digit()))
            .then(|| side_c.parse::<u32>().ok())
            .flatten()
    };
    let eq_c =
        const_against_len(&cmp.lhs, &cmp.rhs).or_else(|| const_against_len(&cmp.rhs, &cmp.lhs));
    if taken_true {
        (cmp.pred == "eq" && eq_c.is_some_and(|c| k < c))
            || (cmp.pred == "ne" && k == 0 && eq_c == Some(0))
            || (cmp.pred == "ugt" && const_against_len(&cmp.lhs, &cmp.rhs).is_some_and(|c| k <= c))
            || (cmp.pred == "uge" && const_against_len(&cmp.lhs, &cmp.rhs).is_some_and(|c| k < c))
            || (cmp.pred == "ult" && const_against_len(&cmp.rhs, &cmp.lhs).is_some_and(|c| k <= c))
            || (cmp.pred == "ule" && const_against_len(&cmp.rhs, &cmp.lhs).is_some_and(|c| k < c))
    } else {
        (cmp.pred == "ne" && eq_c.is_some_and(|c| k < c))
            || (cmp.pred == "eq" && k == 0 && eq_c == Some(0))
            || (cmp.pred == "ule" && const_against_len(&cmp.lhs, &cmp.rhs).is_some_and(|c| k <= c))
            || (cmp.pred == "ult" && const_against_len(&cmp.lhs, &cmp.rhs).is_some_and(|c| k < c))
            || (cmp.pred == "uge" && const_against_len(&cmp.rhs, &cmp.lhs).is_some_and(|c| k <= c))
            || (cmp.pred == "ugt" && const_against_len(&cmp.rhs, &cmp.lhs).is_some_and(|c| k < c))
    }
}

fn guarded_edges_for(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    idx_of: &BTreeMap<&str, usize>,
    cmps: &BTreeMap<String, Cmp<'_>>,
    expr: &IndexExpr,
    len_ssa: &str,
) -> BTreeSet<(usize, usize)> {
    let (const_idx, idx_tok) = match expr {
        IndexExpr::Const(k) => (Some(*k), k.to_string()),
        IndexExpr::Dyn(ix) => (None, format!("%{ix}")),
    };
    let len_tok = format!("%{len_ssa}");
    let mut out = BTreeSet::new();
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        let Some((Some(cond_name), t_lbl, f_lbl)) = read_cond_br(term) else {
            continue;
        };
        let (Some(&ti), Some(&fi)) = (idx_of.get(t_lbl), idx_of.get(f_lbl)) else {
            continue;
        };
        if ti == fi {
            continue;
        }
        let Some(cmp) = cmps.get(cond_name) else {
            continue;
        };
        if !panics.contains(&ti) && edge_guards(cmp, true, const_idx, &idx_tok, &len_tok) {
            out.insert((bi, ti));
        }
        if !panics.contains(&fi) && edge_guards(cmp, false, const_idx, &idx_tok, &len_tok) {
            out.insert((bi, fi));
        }
    }
    out
}

fn reaches_without(adj: &[Vec<usize>], goal: usize, cut: &BTreeSet<(usize, usize)>) -> bool {
    let mut vis = BTreeSet::new();
    let mut work = vec![0usize];
    while let Some(u) = work.pop() {
        if u == goal {
            return true;
        }
        if vis.insert(u) {
            for &v in &adj[u] {
                if !cut.contains(&(u, v)) {
                    work.push(v);
                }
            }
        }
    }
    false
}

/// Verify strict use discipline, `load i32, align 4`, `phi ptr` incoming
/// dominance, and unsigned CFG bounds guards on every derived wide pointer.
pub(super) fn verify_wide(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    idx_of: &BTreeMap<&str, usize>,
    adj: &[Vec<usize>],
    cmps: &BTreeMap<String, Cmp<'_>>,
    nodes: &BTreeMap<String, PtrNode>,
    (key, len_off, len_ssa): (&str, u32, &str),
) -> Result<(), String> {
    let mut loads: Vec<(usize, usize, &str, String)> = Vec::new();
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, s) in blk.body.iter().chain(blk.term.iter()) {
            let hits: Vec<String> = local_mentions(s)
                .into_iter()
                .filter(|n| nodes.contains_key(n.as_str()))
                .collect();
            if hits.is_empty() {
                continue;
            }
            if let Some((lhs, rhs)) = s.split_once(" = ") {
                let def = bare_local(lhs);
                if let Some(dn) = def
                    && let Some(node) = nodes.get(dn)
                {
                    if matches!(node.kind, NodeKind::Base) && rhs.starts_with("load ptr,") {
                        continue;
                    }
                    if matches!(node.kind, NodeKind::Elem(_) | NodeKind::Field { .. })
                        && let Some(tail) = rhs.strip_prefix("getelementptr ")
                    {
                        let ps = split_top(gep_body(tail));
                        let idx_uses = ps.get(2).is_some_and(|i| {
                            local_mentions(i)
                                .iter()
                                .any(|n| nodes.contains_key(n.as_str()))
                        });
                        if !idx_uses {
                            continue;
                        }
                    }
                    if matches!(node.kind, NodeKind::Phi(_)) && read_phi_ptr(rhs).is_some() {
                        continue;
                    }
                }
                if let Some(dn) = def
                    && read_phi_ptr(rhs).is_some()
                {
                    return Err(format!(
                        "line {ln}: invalid `phi ptr` `%{dn}` on 8-byte field slice `%{key}`: every incoming pointer must be a base or `[8 x i8]` element pointer of `%{key}`"
                    ));
                }
                if let Some(dn) = def
                    && let Some(tail) = rhs.strip_prefix("load ")
                {
                    let ps = split_top(tail);
                    if let [ty, src, ..] = ps.as_slice()
                        && let Some(q) = ptr_operand(src)
                        && let Some(node) = nodes.get(q)
                    {
                        if panics.contains(&bi) {
                            return Err(format!(
                                "line {ln}: field-slice load `%{dn}` inside a panic block"
                            ));
                        }
                        if ty.trim() != "i32" {
                            return Err(format!(
                                "line {ln}: unsupported load (`load {}`) through 8-byte field slice `%{key}`: only `i32` fields are supported",
                                ty.trim()
                            ));
                        }
                        if ps.get(2).map(|a| a.trim()) != Some("align 4") {
                            return Err(format!(
                                "line {ln}: misaligned or over-aligned load `%{dn}` through 8-byte field slice `%{key}` (expected `align 4`)"
                            ));
                        }
                        if !matches!(node.byte_off, 0 | 4) {
                            return Err(format!(
                                "line {ln}: misaligned or out-of-range field offset {} for load `%{dn}` on 8-byte field slice `%{key}`",
                                node.byte_off
                            ));
                        }
                        loads.push((bi, ln, dn, q.to_string()));
                        continue;
                    }
                }
            }
            return Err(format!(
                "line {ln}: disallowed use of field-slice pointer `%{}`: loaded pointer may only base `[8 x i8]`/`i8` `getelementptr`, `phi ptr`, or `i32` `load`",
                hits[0]
            ));
        }
    }
    if loads.is_empty() {
        return Err(format!(
            "declared 8-byte field slice `%{key}` has no `i32` loads"
        ));
    }

    let no_cut = BTreeSet::new();
    for (phi_name, node) in nodes {
        let NodeKind::Phi(arms) = &node.kind else {
            continue;
        };
        let phi_blk = node.blk;
        if !reaches_without(adj, phi_blk, &no_cut) {
            return Err(format!("`phi ptr` `%{phi_name}` in unreachable block"));
        }
        for (vn, lbl, expr, val_blk, pred_bi) in arms {
            if !reaches_without(adj, *pred_bi, &no_cut) || !block_dominates(adj, *val_blk, *pred_bi)
            {
                return Err(format!(
                    "`phi ptr` `%{phi_name}` incoming pointer `%{vn}` does not dominate predecessor `%{lbl}`"
                ));
            }
            let guards = guarded_edges_for(blocks, panics, idx_of, cmps, expr, len_ssa);
            let direct = guards.contains(&(*pred_bi, phi_blk));
            if !direct && reaches_without(adj, *pred_bi, &guards) {
                return Err(format!(
                    "field-slice `phi ptr` `%{phi_name}` arm `[ %{vn}, %{lbl} ]` of `%{key}` is not guarded by unsigned bounds check `< %{len_ssa}` against declared length at byte {len_off}"
                ));
            }
        }
    }
    for (load_blk, ln, dst, ptr_name) in loads {
        let node = &nodes[&ptr_name];
        if !reaches_without(adj, load_blk, &no_cut) || !block_dominates(adj, node.blk, load_blk) {
            return Err(format!(
                "line {ln}: field-slice load `%{dst}` of `%{key}` is not dominated by pointer `%{ptr_name}`"
            ));
        }
        match &node.origin {
            ElemOrigin::Direct(expr) => {
                let guards = guarded_edges_for(blocks, panics, idx_of, cmps, expr, len_ssa);
                if reaches_without(adj, load_blk, &guards) {
                    return Err(format!(
                        "line {ln}: field-slice load `%{dst}` of `%{key}` is not guarded by unsigned bounds check `< %{len_ssa}` against declared length at byte {len_off}"
                    ));
                }
            }
            ElemOrigin::Phi(phi_name) => {
                let phi_blk = nodes[phi_name].blk;
                if !block_dominates(adj, phi_blk, load_blk) {
                    return Err(format!(
                        "line {ln}: field-slice load `%{dst}` of `%{key}` is not dominated by `phi ptr` `%{phi_name}`"
                    ));
                }
            }
        }
    }
    Ok(())
}
