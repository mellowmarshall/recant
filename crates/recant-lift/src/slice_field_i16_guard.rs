//! Classification and use-discipline verification for multi-field `i16`
//! struct-embedded field slices (`crate::slice_field_i16`, #1825).

use crate::error::Error;
use crate::parse::{Reader, parts};
use crate::slice_field_alias::attach_scopes;
use crate::slice_field_guard::{RawBlk, ptr_local, strip_gep_flags};
use crate::slice_field_i16::{I16State, PtrInfo, PtrKind};
use crate::slice_field_i16_loop::{check_loop_guard, collect_loop_info, reaches_without};
use crate::slice_field_wide::parse_phi_ptr;
use crate::slice_field_wide_guard::dominates;
use std::collections::{HashMap, HashSet};

/// Classify whether field-slice pointer loads `ptr_loads` belong to a
/// multi-field `i16` (`[10 x i8]` or `[8 x i8]`) struct-element field slice.
pub(super) fn classify_i16(
    blocks: &[RawBlk<'_>],
    ptr_loads: &[(usize, String)],
    mutable: bool,
) -> bool {
    if mutable {
        return true;
    }
    let mut seen: HashSet<&str> = ptr_loads.iter().map(|(_, n)| n.as_str()).collect();
    let (mut has_10, mut has_8, mut has_phi_ptr) = (false, false, false);
    loop {
        let before = seen.len();
        for blk in blocks {
            for &(_, t) in &blk.insts {
                let Some((lhs, rhs)) = t.split_once(" = ") else {
                    continue;
                };
                let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"')) else {
                    continue;
                };
                if seen.contains(name) {
                    continue;
                }
                if let Some(rest) = rhs.strip_prefix("getelementptr ") {
                    let ps = parts(strip_gep_flags(rest));
                    if let [ty, base, _] = ps.as_slice()
                        && let Some(b) = ptr_local(base)
                        && seen.contains(b)
                    {
                        match ty.trim() {
                            "[10 x i8]" => {
                                has_10 = true;
                                seen.insert(name);
                            }
                            "[8 x i8]" => {
                                has_8 = true;
                                seen.insert(name);
                            }
                            "i8" => {
                                seen.insert(name);
                            }
                            _ => {}
                        }
                    }
                } else if let Some(pairs) = parse_phi_ptr(rhs)
                    && pairs.iter().any(|(v, _)| {
                        v.strip_prefix('%')
                            .map(|n| n.trim_matches('"'))
                            .is_some_and(|n| seen.contains(n))
                    })
                {
                    has_phi_ptr = true;
                    seen.insert(name);
                }
            }
        }
        if seen.len() == before {
            break;
        }
    }
    if has_10 {
        return true;
    }
    if !has_8 || has_phi_ptr {
        return false;
    }
    let (mut has_i16, mut has_i32) = (false, false);
    for blk in blocks {
        for &(_, t) in &blk.insts {
            if let Some((_, rhs)) = t.split_once(" = ")
                && let Some(rest) = rhs.strip_prefix("load ")
            {
                let ps = parts(rest);
                if let [ty, src, ..] = ps.as_slice()
                    && let Some(q) = ptr_local(src)
                    && seen.contains(q)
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
    has_i16 && !has_i32
}

/// Verify strict use discipline, `i16`/`align 2` accesses, store alias-scope
/// isolation, and loop-indexed `0..umin(len_a, len_b)` bounds guards.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_i16(
    r: &Reader,
    def_line: usize,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    label_to_idx: &HashMap<&str, usize>,
    succs: &[Vec<usize>],
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    raw_by_line: &HashMap<usize, &str>,
    scope_lists: &HashMap<&str, Vec<&str>>,
    other_scopes: &HashSet<String>,
    derived: &HashMap<String, PtrInfo>,
    (key, l_off, len_ssa, len_blk, stride, mutable): (&str, u32, &str, usize, u32, bool),
) -> Result<(), Error> {
    let li = collect_loop_info(blocks);
    let (mut loads, mut stores) = (Vec::new(), Vec::new());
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
            if let Some(rest) = t.strip_prefix("store ") {
                let ps = parts(rest);
                if let [val_s, dst_s, ..] = ps.as_slice()
                    && let Some(q) = ptr_local(dst_s)
                    && let Some(info) = derived.get(q)
                {
                    let val_uses_ptr = crate::line::names(val_s).ok().is_some_and(|ns| {
                        ns.iter()
                            .any(|(sig, n)| *sig == '%' && derived.contains_key(n.as_str()))
                    });
                    if val_uses_ptr {
                        return Err(r.unsupported(
                            ln,
                            format!("disallowed use of field-slice pointer `%{}`", mentioned[0]),
                        ));
                    }
                    if !mutable {
                        return Err(r.unsupported(
                            ln,
                            format!("a `store` into read-only field slice `%{key}`"),
                        ));
                    }
                    if panic_set.contains(&bi) {
                        return Err(r.unsupported(
                            ln,
                            format!("field-slice store in `%{key}` inside a panic block"),
                        ));
                    }
                    let val_ty = val_s.split_whitespace().next().unwrap_or("");
                    if val_ty != "i16" {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "unsupported store (`store {val_ty}`) through i16 field slice `%{key}`: only `i16` fields are supported"
                            ),
                        ));
                    }
                    if ps.get(2).map(|a| a.trim()) != Some("align 2") {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "misaligned or over-aligned store through i16 field slice `%{key}` (expected `align 2`)"
                            ),
                        ));
                    }
                    if !info.byte_off.is_multiple_of(2) || info.byte_off >= stride {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "misaligned or out-of-range field offset {} for store on i16 field slice `%{key}`",
                                info.byte_off
                            ),
                        ));
                    }
                    let raw = raw_by_line.get(&ln).copied().unwrap_or("");
                    let Some(st_sc) = attach_scopes(raw, "alias.scope", scope_lists) else {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "missing `!alias.scope` metadata on store into mutable field slice `%{key}`"
                            ),
                        ));
                    };
                    if !st_sc.is_disjoint(other_scopes) {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "overlapping `!alias.scope` on store into mutable field slice `%{key}`"
                            ),
                        ));
                    }
                    stores.push((bi, ln, q.to_string()));
                    continue;
                }
            }
            if let Some((lhs, rhs)) = t.split_once(" = ") {
                let def_name = lhs.strip_prefix('%').map(|n| n.trim_matches('"'));
                if let Some(dn) = def_name
                    && let Some(info) = derived.get(dn)
                {
                    if matches!(info.kind, PtrKind::Base) && rhs.starts_with("load ptr,") {
                        continue;
                    }
                    if matches!(info.kind, PtrKind::Elem { .. } | PtrKind::Field { .. })
                        && rhs.starts_with("getelementptr ")
                    {
                        let ps = parts(strip_gep_flags(rhs.trim_start_matches("getelementptr ")));
                        let idx_uses = ps.get(2).is_some_and(|i| {
                            crate::line::names(i).ok().is_some_and(|ns| {
                                ns.iter()
                                    .any(|(sig, n)| *sig == '%' && derived.contains_key(n.as_str()))
                            })
                        });
                        if !idx_uses {
                            continue;
                        }
                    }
                }
                if let Some(dn) = def_name
                    && let Some(rest) = rhs.strip_prefix("load ")
                {
                    let ps = parts(rest);
                    if let [ty, src, ..] = ps.as_slice()
                        && let Some(q) = ptr_local(src)
                        && let Some(info) = derived.get(q)
                    {
                        if panic_set.contains(&bi) {
                            return Err(r.unsupported(
                                ln,
                                format!("field-slice load `%{dn}` inside a panic block"),
                            ));
                        }
                        if ty.trim() != "i16" {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "unsupported load (`load {}`) through i16 field slice `%{key}`: only `i16` fields are supported",
                                    ty.trim()
                                ),
                            ));
                        }
                        if ps.get(2).map(|a| a.trim()) != Some("align 2") {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "misaligned or over-aligned load `%{dn}` through i16 field slice `%{key}` (expected `align 2`)"
                                ),
                            ));
                        }
                        if !info.byte_off.is_multiple_of(2) || info.byte_off >= stride {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "misaligned or out-of-range field offset {} for load `%{dn}` on i16 field slice `%{key}`",
                                    info.byte_off
                                ),
                            ));
                        }
                        loads.push((bi, ln, q.to_string()));
                        continue;
                    }
                }
            }
            return Err(r.unsupported(
                ln,
                format!(
                    "disallowed use of field-slice pointer `%{}`: loaded pointer may only base `[8 x i8]`/`[10 x i8]`/`i8` `getelementptr` or `i16` memory access",
                    mentioned[0]
                ),
            ));
        }
    }
    if loads.is_empty() {
        return Err(r.unsupported(
            def_line,
            format!("declared i16 field slice `%{key}` has no `i16` loads"),
        ));
    }
    if mutable && stores.is_empty() {
        return Err(r.unsupported(
            def_line,
            format!("declared mutable field slice `%{key}` has no `store`"),
        ));
    }
    let empty = HashSet::new();
    for (bi, ln, q) in loads.iter().chain(&stores) {
        let info = &derived[q];
        if !reaches_without(succs, *bi, &empty) || !dominates(succs, info.def_blk, *bi) {
            return Err(r.unsupported(
                *ln,
                format!("field-slice access in `%{key}` is not dominated by pointer `%{q}`"),
            ));
        }
        if !check_loop_guard(
            blocks,
            panic_set,
            label_to_idx,
            succs,
            icmps,
            &li,
            info,
            (*bi, len_ssa, len_blk),
        ) {
            return Err(r.unsupported(
                *ln,
                format!(
                    "field-slice access in `%{key}` is not guarded by unsigned bounds check `0..%{len_ssa}` against declared length at byte {l_off}"
                ),
            ));
        }
    }
    Ok(())
}

/// Ensure every `store` in a function with mutable field slices targets a
/// validated mutable field-slice pointer.
pub(super) fn verify_stores_owned(
    r: &Reader,
    cleaned: &[(usize, &str)],
    i16s: &I16State,
) -> Result<(), Error> {
    for &(ln, raw) in cleaned {
        let Some(rest) = raw.trim().strip_prefix("store ") else {
            continue;
        };
        let owned = parts(rest)
            .get(1)
            .and_then(|p| ptr_local(p))
            .is_some_and(|q| i16s.owns_mut_ptr(q));
        if !owned {
            return Err(r.unsupported(ln, "a `store` outside declared mutable field slices".into()));
        }
    }
    Ok(())
}
