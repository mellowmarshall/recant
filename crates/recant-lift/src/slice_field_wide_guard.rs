//! Use-discipline, CFG dominance, and unsigned bounds-guard verification for
//! 8-byte (`2 x i32`) read-only struct field slices (`crate::slice_field_wide`,
//! #1488).

use crate::error::Error;
use crate::parse::{Reader, parts};
use crate::slice_field_guard::{RawBlk, canon_tok, parse_cond_br, ptr_local, strip_gep_flags};
use crate::slice_field_wide::{ArmIdx, PtrElem, PtrInfo, PtrKind, parse_phi_ptr};
use std::collections::{HashMap, HashSet};

/// Classify whether field-slice pointer loads `ptr_loads` belong to an 8-byte
/// (`2 x i32`) struct-element field slice rather than a 1-byte `i8` slice.
pub(super) fn is_wide(blocks: &[RawBlk<'_>], ptr_loads: &[(usize, String)]) -> bool {
    let mut seen: HashSet<&str> = ptr_loads.iter().map(|(_, n)| n.as_str()).collect();
    let (mut has_wide_gep, mut has_byte_dyn_gep) = (false, false);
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
                    if let [ty, base, idx] = ps.as_slice()
                        && let Some(b) = ptr_local(base)
                        && seen.contains(b)
                    {
                        match ty.trim() {
                            "[8 x i8]" => {
                                has_wide_gep = true;
                                seen.insert(name);
                            }
                            "i8" => {
                                if idx
                                    .trim()
                                    .strip_prefix("i32 ")
                                    .is_some_and(|k| k.trim().starts_with('%'))
                                {
                                    has_byte_dyn_gep = true;
                                }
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
                    seen.insert(name);
                }
            }
        }
        if seen.len() == before {
            break;
        }
    }
    if has_wide_gep {
        return true;
    }
    let (mut has_i32_load, mut has_i8_load) = (false, false);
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

pub(super) fn build_non_panic_cfg<'a>(
    blocks: &'a [RawBlk<'a>],
    panic_set: &HashSet<usize>,
) -> (HashMap<&'a str, usize>, Vec<Vec<usize>>) {
    let label_to_idx: HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); blocks.len()];
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        if let Some((_, t_lbl, f_lbl)) = parse_cond_br(term) {
            if let Some(&ti) = label_to_idx.get(t_lbl)
                && !panic_set.contains(&ti)
            {
                succs[bi].push(ti);
            }
            if let Some(&fi) = label_to_idx.get(f_lbl)
                && !panic_set.contains(&fi)
            {
                succs[bi].push(fi);
            }
        } else if let Some(lbl) = term.strip_prefix("br label %").map(|l| l.trim_matches('"'))
            && let Some(&ti) = label_to_idx.get(lbl)
            && !panic_set.contains(&ti)
        {
            succs[bi].push(ti);
        }
    }
    (label_to_idx, succs)
}

pub(super) fn can_reach(succs: &[Vec<usize>], from: usize, target: usize) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![from];
    while let Some(u) = stack.pop() {
        if u == target {
            return true;
        }
        if seen.insert(u) {
            stack.extend(succs[u].iter().copied());
        }
    }
    false
}

pub(super) fn dominates(succs: &[Vec<usize>], dom: usize, target: usize) -> bool {
    if dom == target {
        return true;
    }
    let mut seen = HashSet::new();
    let mut stack = vec![0usize];
    while let Some(u) = stack.pop() {
        if u == dom {
            continue;
        }
        if u == target {
            return false;
        }
        if seen.insert(u) {
            stack.extend(succs[u].iter().copied());
        }
    }
    true
}

fn is_guarded_edge(
    (pred, ty, lhs, rhs): (&str, &str, &str, &str),
    taken_true: bool,
    const_idx: Option<u32>,
    idx_tok: &str,
    len_tok: &str,
) -> bool {
    if ty != "i32" {
        return false;
    }
    let (lhs, rhs) = (canon_tok(lhs), canon_tok(rhs));
    let dyn_ok = if taken_true {
        (pred == "ult" && lhs == idx_tok && rhs == len_tok)
            || (pred == "ugt" && lhs == len_tok && rhs == idx_tok)
    } else {
        (pred == "uge" && lhs == idx_tok && rhs == len_tok)
            || (pred == "ule" && lhs == len_tok && rhs == idx_tok)
    };
    if dyn_ok {
        return true;
    }
    let Some(k) = const_idx else {
        return false;
    };
    let cmp_const = |side_len: &str, side_c: &str| -> Option<u32> {
        (side_len == len_tok && side_c.bytes().all(|b| b.is_ascii_digit()))
            .then(|| side_c.parse::<u32>().ok())
            .flatten()
    };
    let eq_c = cmp_const(&lhs, &rhs).or_else(|| cmp_const(&rhs, &lhs));
    if taken_true {
        (pred == "eq" && eq_c.is_some_and(|c| k < c))
            || (pred == "ne" && k == 0 && eq_c == Some(0))
            || (pred == "ugt" && cmp_const(&lhs, &rhs).is_some_and(|c| k <= c))
            || (pred == "uge" && cmp_const(&lhs, &rhs).is_some_and(|c| k < c))
            || (pred == "ult" && cmp_const(&rhs, &lhs).is_some_and(|c| k <= c))
            || (pred == "ule" && cmp_const(&rhs, &lhs).is_some_and(|c| k < c))
    } else {
        (pred == "ne" && eq_c.is_some_and(|c| k < c))
            || (pred == "eq" && k == 0 && eq_c == Some(0))
            || (pred == "ule" && cmp_const(&lhs, &rhs).is_some_and(|c| k <= c))
            || (pred == "ult" && cmp_const(&lhs, &rhs).is_some_and(|c| k < c))
            || (pred == "uge" && cmp_const(&rhs, &lhs).is_some_and(|c| k <= c))
            || (pred == "ugt" && cmp_const(&rhs, &lhs).is_some_and(|c| k < c))
    }
}

fn guard_edges_for(
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    label_to_idx: &HashMap<&str, usize>,
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    arm: &ArmIdx,
    len_ssa: &str,
) -> HashSet<(usize, usize)> {
    let (const_idx, idx_tok) = match arm {
        ArmIdx::Const(k) => (Some(*k), k.to_string()),
        ArmIdx::Dyn(ix) => (None, format!("%{ix}")),
    };
    let len_tok = format!("%{len_ssa}");
    let mut edges = HashSet::new();
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        let Some((Some(cond_name), t_lbl, f_lbl)) = parse_cond_br(term) else {
            continue;
        };
        let (Some(&ti), Some(&fi)) = (label_to_idx.get(t_lbl), label_to_idx.get(f_lbl)) else {
            continue;
        };
        if ti == fi {
            continue;
        }
        let Some(&cmp) = icmps.get(cond_name) else {
            continue;
        };
        if !panic_set.contains(&ti) && is_guarded_edge(cmp, true, const_idx, &idx_tok, &len_tok) {
            edges.insert((bi, ti));
        }
        if !panic_set.contains(&fi) && is_guarded_edge(cmp, false, const_idx, &idx_tok, &len_tok) {
            edges.insert((bi, fi));
        }
    }
    edges
}

fn reachable_without(succs: &[Vec<usize>], target: usize, skip: &HashSet<(usize, usize)>) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![0usize];
    while let Some(u) = stack.pop() {
        if u == target {
            return true;
        }
        if seen.insert(u) {
            for &v in &succs[u] {
                if !skip.contains(&(u, v)) {
                    stack.push(v);
                }
            }
        }
    }
    false
}

/// Verify strict use discipline, `load i32, align 4` field alignment,
/// `phi ptr` incoming dominance, and CFG bounds guards for every derived
/// pointer of an 8-byte field slice.
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_wide_uses_and_guards(
    r: &Reader,
    def_line: usize,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    label_to_idx: &HashMap<&str, usize>,
    succs: &[Vec<usize>],
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    derived: &HashMap<String, PtrInfo>,
    (key, l_off, len_ssa): (&str, u32, &str),
) -> Result<(), Error> {
    let mut wide_loads: Vec<(usize, usize, &str, String)> = Vec::new();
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
                if let Some(dn) = def_name
                    && let Some(info) = derived.get(dn)
                {
                    if matches!(info.kind, PtrKind::Base) && rhs.starts_with("load ptr,") {
                        continue;
                    }
                    if matches!(info.kind, PtrKind::Elem(_) | PtrKind::Field { .. })
                        && rhs.starts_with("getelementptr ")
                    {
                        let ps = parts(strip_gep_flags(rhs.trim_start_matches("getelementptr ")));
                        let idx_mentions = ps.get(2).is_some_and(|i| {
                            crate::line::names(i).ok().is_some_and(|ns| {
                                ns.iter()
                                    .any(|(sig, n)| *sig == '%' && derived.contains_key(n.as_str()))
                            })
                        });
                        if !idx_mentions {
                            continue;
                        }
                    }
                    if matches!(info.kind, PtrKind::Phi(_)) && parse_phi_ptr(rhs).is_some() {
                        continue;
                    }
                }
                if let Some(dn) = def_name
                    && parse_phi_ptr(rhs).is_some()
                {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "invalid `phi ptr` `%{dn}` on 8-byte field slice `%{key}`: every incoming pointer must be a base or `[8 x i8]` element pointer of `%{key}`"
                        ),
                    ));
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
                        if ty.trim() != "i32" {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "unsupported load (`load {}`) through 8-byte field slice `%{key}`: only `i32` fields are supported",
                                    ty.trim()
                                ),
                            ));
                        }
                        if ps.get(2).map(|a| a.trim()) != Some("align 4") {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "misaligned or over-aligned load `%{dn}` through 8-byte field slice `%{key}` (expected `align 4`)"
                                ),
                            ));
                        }
                        if !matches!(info.byte_off, 0 | 4) {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "misaligned or out-of-range field offset {} for load `%{dn}` on 8-byte field slice `%{key}`",
                                    info.byte_off
                                ),
                            ));
                        }
                        wide_loads.push((bi, ln, dn, q.to_string()));
                        continue;
                    }
                }
            }
            return Err(r.unsupported(
                ln,
                format!(
                    "disallowed use of field-slice pointer `%{}`: loaded pointer may only base `[8 x i8]`/`i8` `getelementptr`, `phi ptr`, or `i32` `load`",
                    mentioned[0]
                ),
            ));
        }
    }
    if wide_loads.is_empty() {
        return Err(r.unsupported(
            def_line,
            format!("declared 8-byte field slice `%{key}` has no `i32` loads"),
        ));
    }

    let empty_skip = HashSet::new();
    for (phi_name, info) in derived {
        let PtrKind::Phi(arms) = &info.kind else {
            continue;
        };
        let phi_blk = info.def_blk;
        if !reachable_without(succs, phi_blk, &empty_skip) {
            return Err(r.unsupported(
                def_line,
                format!("`phi ptr` `%{phi_name}` in unreachable block"),
            ));
        }
        for (vn, lbl, arm_idx, val_def_blk, pred_bi) in arms {
            if !reachable_without(succs, *pred_bi, &empty_skip)
                || !dominates(succs, *val_def_blk, *pred_bi)
            {
                return Err(r.unsupported(
                    def_line,
                    format!(
                        "`phi ptr` `%{phi_name}` incoming pointer `%{vn}` does not dominate predecessor `%{lbl}`"
                    ),
                ));
            }
            let guards = guard_edges_for(blocks, panic_set, label_to_idx, icmps, arm_idx, len_ssa);
            let direct_edge = guards.contains(&(*pred_bi, phi_blk));
            if !direct_edge && reachable_without(succs, *pred_bi, &guards) {
                return Err(r.unsupported(
                    def_line,
                    format!(
                        "field-slice `phi ptr` `%{phi_name}` arm `[ %{vn}, %{lbl} ]` of `%{key}` is not guarded by unsigned bounds check `< %{len_ssa}` against declared length at byte {l_off}"
                    ),
                ));
            }
        }
    }
    for (load_blk, ln, dst, ptr_name) in wide_loads {
        let info = &derived[&ptr_name];
        if !reachable_without(succs, load_blk, &empty_skip)
            || !dominates(succs, info.def_blk, load_blk)
        {
            return Err(r.unsupported(
                ln,
                format!(
                    "field-slice load `%{dst}` of `%{key}` is not dominated by pointer `%{ptr_name}`"
                ),
            ));
        }
        match &info.elem {
            PtrElem::Direct(arm_idx) => {
                let guards =
                    guard_edges_for(blocks, panic_set, label_to_idx, icmps, arm_idx, len_ssa);
                if reachable_without(succs, load_blk, &guards) {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "field-slice load `%{dst}` of `%{key}` is not guarded by unsigned bounds check `< %{len_ssa}` against declared length at byte {l_off}"
                        ),
                    ));
                }
            }
            PtrElem::Joined(phi_name) => {
                let phi_blk = derived[phi_name].def_blk;
                if !dominates(succs, phi_blk, load_blk) {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "field-slice load `%{dst}` of `%{key}` is not dominated by `phi ptr` `%{phi_name}`"
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}
