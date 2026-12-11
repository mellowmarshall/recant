//! Independent checker classification, use-discipline, alias-scope, and bounds
//! verification for multi-field `i16` struct-element field slices
//! (`crate::llvm_slice_field_i16`, #1825).
//!
//! Written apart from `recant_lift::slice_field_i16_guard` (zero shared code).

use crate::llvm_ir::split_top;
use crate::llvm_slice_field_alias::attach_scopes;
use crate::llvm_slice_field_guard::{
    Block, Cmp, bare_local, gep_body, local_mentions, ptr_operand,
};
use crate::llvm_slice_field_i16::{I16Node, I16Stride, IndexExpr, NodeKind};
use crate::llvm_slice_field_i16_loop::{check_loop_guard, collect_loop_info, reaches_without};
use crate::llvm_slice_field_wide::read_phi_ptr;
use crate::llvm_slice_field_wide_guard::block_dominates;
use std::collections::{BTreeMap, BTreeSet};

/// Classify whether `ptr_loads` belong to a multi-field `i16` struct-element
/// field slice (`[10 x i8]` RO or `[8 x i8]` RW/RO without `i32` loads or
/// `phi ptr`). Returns `Some(I16Stride)` when matched.
pub(super) fn classify_i16(
    blocks: &[Block<'_>],
    ptr_loads: &[(usize, String)],
    mutable: bool,
) -> Option<I16Stride> {
    let mut seen: BTreeSet<&str> = ptr_loads.iter().map(|(_, n)| n.as_str()).collect();
    let (mut has_10, mut has_8, mut has_phi_ptr) = (false, false, false);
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
                    if let [ty, base, _] = ps.as_slice()
                        && let Some(b) = ptr_operand(base)
                        && seen.contains(b)
                    {
                        match ty.trim() {
                            "[10 x i8]" => {
                                has_10 = true;
                                seen.insert(def);
                            }
                            "[8 x i8]" => {
                                has_8 = true;
                                seen.insert(def);
                            }
                            "i8" => {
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
                    has_phi_ptr = true;
                    seen.insert(def);
                }
            }
        }
        if seen.len() == count {
            break;
        }
    }
    let (mut has_i16, mut has_i32) = (false, false);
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
                        "i16" => has_i16 = true,
                        "i32" => has_i32 = true,
                        _ => {}
                    }
                }
            } else if let Some(tail) = s.strip_prefix("store ") {
                let ps = split_top(tail);
                if let [val, dst, ..] = ps.as_slice()
                    && let Some(q) = ptr_operand(dst)
                    && seen.contains(q)
                    && let Some((ty, _)) = val.trim().split_once(' ')
                {
                    match ty.trim() {
                        "i16" => has_i16 = true,
                        "i32" => has_i32 = true,
                        _ => {}
                    }
                }
            }
        }
    }
    if mutable {
        return Some(if has_10 && !has_8 {
            I16Stride::Five
        } else {
            I16Stride::Four
        });
    }
    if has_10 && !has_8 {
        return Some(I16Stride::Five);
    }
    if has_8 && has_i16 && !has_i32 && !has_phi_ptr {
        return Some(I16Stride::Four);
    }
    None
}

/// Verify strict pointer use discipline, `load i16, align 2` / `store i16,
/// align 2`, store `!alias.scope` disjointness, dominance, and `0..umin` loop
/// bounds guards on every derived `i16` struct-element pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_i16(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    (idx_of, adj): (&BTreeMap<&str, usize>, &[Vec<usize>]),
    cmps: &BTreeMap<String, Cmp<'_>>,
    raw_by_line: &BTreeMap<usize, &str>,
    scope_lists: &BTreeMap<u32, BTreeSet<u32>>,
    other_scopes: &BTreeSet<u32>,
    nodes: &BTreeMap<String, I16Node>,
    (key, len_off, len_ssa, stride, mutable): (&str, u32, &str, I16Stride, bool),
    claimed_stores: &mut BTreeSet<usize>,
) -> Result<(), String> {
    let stride_bytes = stride.bytes();
    let mut accesses: Vec<(usize, usize, String, String)> = Vec::new();
    let (mut load_count, mut store_count) = (0usize, 0usize);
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
                        if ty.trim() != "i16" {
                            return Err(format!(
                                "line {ln}: unsupported load (`load {}`) through {stride_bytes}-byte `i16` field slice `%{key}`: only `i16` fields are supported",
                                ty.trim()
                            ));
                        }
                        if ps.get(2).map(|a| a.trim()) != Some("align 2") {
                            return Err(format!(
                                "line {ln}: misaligned or over-aligned `i16` load `%{dn}` through field slice `%{key}` (expected `align 2`)"
                            ));
                        }
                        if !node.byte_off.is_multiple_of(2) || node.byte_off >= stride_bytes {
                            return Err(format!(
                                "line {ln}: misaligned or out-of-range field offset {} for load `%{dn}` on {stride_bytes}-byte `i16` field slice `%{key}`",
                                node.byte_off
                            ));
                        }
                        load_count += 1;
                        accesses.push((bi, ln, format!("load `%{dn}`"), q.to_string()));
                        continue;
                    }
                }
            } else if let Some(tail) = s.strip_prefix("store ") {
                let ps = split_top(tail);
                if let [val, dst, ..] = ps.as_slice()
                    && let Some(q) = ptr_operand(dst)
                    && let Some(node) = nodes.get(q)
                {
                    let val_uses_ptr = local_mentions(val)
                        .iter()
                        .any(|n| nodes.contains_key(n.as_str()));
                    if val_uses_ptr {
                        return Err(format!(
                            "line {ln}: disallowed use of field-slice pointer `%{}` as stored value",
                            hits[0]
                        ));
                    }
                    if !mutable {
                        return Err(format!(
                            "line {ln}: store into read-only field slice `%{key}`"
                        ));
                    }
                    if panics.contains(&bi) {
                        return Err(format!(
                            "line {ln}: field-slice store into `%{key}` inside a panic block"
                        ));
                    }
                    let Some((ty, _)) = val.trim().split_once(' ') else {
                        return Err(format!("line {ln}: malformed store into `%{key}`"));
                    };
                    if ty.trim() != "i16" {
                        return Err(format!(
                            "line {ln}: unsupported store (`store {}`) into {stride_bytes}-byte `i16` field slice `%{key}`: only `i16` fields are supported",
                            ty.trim()
                        ));
                    }
                    if ps.get(2).map(|a| a.trim()) != Some("align 2") {
                        return Err(format!(
                            "line {ln}: misaligned or over-aligned `i16` store into field slice `%{key}` (expected `align 2`)"
                        ));
                    }
                    if !node.byte_off.is_multiple_of(2) || node.byte_off >= stride_bytes {
                        return Err(format!(
                            "line {ln}: misaligned or out-of-range field offset {} for store into {stride_bytes}-byte `i16` field slice `%{key}`",
                            node.byte_off
                        ));
                    }
                    if !other_scopes.is_empty() {
                        let raw = raw_by_line.get(&ln).copied().unwrap_or("");
                        let Some(sc) = attach_scopes(raw, "alias.scope", scope_lists) else {
                            return Err(format!(
                                "line {ln}: missing `!alias.scope` metadata on store into mutable field slice `%{key}`"
                            ));
                        };
                        if !sc.is_disjoint(other_scopes) {
                            return Err(format!(
                                "line {ln}: store into mutable field slice `%{key}` has `!alias.scope` overlapping another declared field slice"
                            ));
                        }
                    }
                    claimed_stores.insert(ln);
                    store_count += 1;
                    accesses.push((bi, ln, "store".to_string(), q.to_string()));
                    continue;
                }
            }
            return Err(format!(
                "line {ln}: disallowed use of field-slice pointer `%{}`: loaded pointer may only base `[{stride_bytes} x i8]`/`i8` `getelementptr` or `i16` `load`/`store`",
                hits[0]
            ));
        }
    }
    if mutable && store_count == 0 {
        return Err(format!(
            "declared mutable `i16` field slice `%{key}` has no `i16` stores"
        ));
    }
    if !mutable && load_count == 0 {
        return Err(format!(
            "declared {stride_bytes}-byte `i16` field slice `%{key}` has no `i16` loads"
        ));
    }
    let no_cut = BTreeSet::new();
    let loop_info = collect_loop_info(blocks);
    for (acc_blk, ln, what, ptr_name) in accesses {
        let node = &nodes[&ptr_name];
        if !reaches_without(adj, acc_blk, &no_cut) || !block_dominates(adj, node.blk, acc_blk) {
            return Err(format!(
                "line {ln}: field-slice {what} of `%{key}` is not dominated by pointer `%{ptr_name}`"
            ));
        }
        let guarded = match &node.elem {
            IndexExpr::Dyn(ix) => check_loop_guard(
                blocks,
                panics,
                (idx_of, adj),
                cmps,
                &loop_info,
                (ix, len_ssa, acc_blk),
            ),
            IndexExpr::Const => false,
        };
        if !guarded {
            return Err(format!(
                "line {ln}: field-slice {what} of `%{key}` is not guarded by unsigned bounds check `< %{len_ssa}` against declared length at byte {len_off}"
            ));
        }
    }
    Ok(())
}

/// Confirm that every `store` in the function belongs to a declared mutable
/// field slice when mutable field slices are present.
pub(super) fn verify_stores_owned(
    cleaned: &[(usize, &str)],
    claimed_stores: &BTreeSet<usize>,
) -> Result<(), String> {
    for &(ln, raw) in cleaned {
        if raw.trim().starts_with("store ") && !claimed_stores.contains(&ln) {
            return Err(format!(
                "line {ln}: a `store` outside declared mutable field slices"
            ));
        }
    }
    Ok(())
}
