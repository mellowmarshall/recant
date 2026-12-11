//! Independent checker verification of `0..umin(len_a, len_b)` loop bounds
//! guards for multi-field `i16` struct-element field slices
//! (`crate::llvm_slice_field_i16`, #1825).
//!
//! Written apart from `recant_lift::slice_field_i16_loop` (zero shared code).

use crate::llvm_ir::split_top;
use crate::llvm_slice_field_guard::{Block, Cmp, bare_local, read_cond_br};
use crate::llvm_slice_field_wide_guard::block_dominates;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct LoopInfo {
    pub(super) umins: BTreeMap<String, (String, String)>,
    pub(super) phi_i32: BTreeMap<String, (usize, Vec<(String, String)>)>,
    pub(super) inc_i32: BTreeMap<String, (usize, String)>,
}

fn read_umin_i32(rhs: &str) -> Option<(String, String)> {
    let s = rhs.strip_prefix("tail ").unwrap_or(rhs);
    let inner = s
        .strip_prefix("call i32 @llvm.umin.i32(")?
        .strip_suffix(')')?;
    let ps = split_top(inner);
    let [a, b] = ps.as_slice() else {
        return None;
    };
    let la = bare_local(a.trim().strip_prefix("i32 ")?)?;
    let lb = bare_local(b.trim().strip_prefix("i32 ")?)?;
    Some((la.to_string(), lb.to_string()))
}

fn read_phi_i32(rhs: &str) -> Option<Vec<(String, String)>> {
    let tail = rhs.strip_prefix("phi ")?.trim_start();
    let open = tail.find('[')?;
    if tail[..open].trim() != "i32" {
        return None;
    }
    let mut out = Vec::new();
    for seg in split_top(&tail[open..]) {
        let inner = seg.trim().strip_prefix('[')?.strip_suffix(']')?;
        let (v, l) = inner.split_once(',')?;
        let lbl = bare_local(l)?;
        let val = match bare_local(v) {
            Some(n) => format!("%{n}"),
            None => v.trim().to_string(),
        };
        out.push((val, lbl.to_string()));
    }
    (!out.is_empty()).then_some(out)
}

fn read_inc1_i32(rhs: &str) -> Option<String> {
    let mut s = rhs.strip_prefix("add ")?.trim_start();
    while let Some(rest) = s.strip_prefix("nuw ").or_else(|| s.strip_prefix("nsw ")) {
        s = rest.trim_start();
    }
    let rest = s.strip_prefix("i32 ")?;
    let ps = split_top(rest);
    let [a, b] = ps.as_slice() else {
        return None;
    };
    match (bare_local(a), b.trim(), a.trim(), bare_local(b)) {
        (Some(v), "1", _, _) | (_, _, "1", Some(v)) => Some(v.to_string()),
        _ => None,
    }
}

pub(super) fn collect_loop_info(blocks: &[Block<'_>]) -> LoopInfo {
    let mut info = LoopInfo {
        umins: BTreeMap::new(),
        phi_i32: BTreeMap::new(),
        inc_i32: BTreeMap::new(),
    };
    for (bi, blk) in blocks.iter().enumerate() {
        for &(_, s) in &blk.body {
            let Some((lhs, rhs)) = s.split_once(" = ") else {
                continue;
            };
            let Some(def) = bare_local(lhs) else {
                continue;
            };
            if let Some(pair) = read_umin_i32(rhs) {
                info.umins.insert(def.to_string(), pair);
            } else if let Some(arms) = read_phi_i32(rhs) {
                info.phi_i32.insert(def.to_string(), (bi, arms));
            } else if let Some(base) = read_inc1_i32(rhs) {
                info.inc_i32.insert(def.to_string(), (bi, base));
            }
        }
    }
    info
}

pub(super) fn reaches_without(
    adj: &[Vec<usize>],
    goal: usize,
    cut: &BTreeSet<(usize, usize)>,
) -> bool {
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

fn nonzero_bound_edges(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    idx_of: &BTreeMap<&str, usize>,
    cmps: &BTreeMap<String, Cmp<'_>>,
    bound_ssa: &str,
) -> BTreeSet<(usize, usize)> {
    let btok = format!("%{bound_ssa}");
    let is_zero_cmp = |c: &Cmp<'_>| {
        c.ty == "i32" && ((c.lhs == btok && c.rhs == "0") || (c.rhs == btok && c.lhs == "0"))
    };
    let is_gt_zero = |c: &Cmp<'_>| {
        c.ty == "i32"
            && ((c.pred == "ugt" && c.lhs == btok && c.rhs == "0")
                || (c.pred == "ult" && c.lhs == "0" && c.rhs == btok))
    };
    let is_le_zero = |c: &Cmp<'_>| {
        c.ty == "i32"
            && ((c.pred == "ule" && c.lhs == btok && c.rhs == "0")
                || (c.pred == "uge" && c.lhs == "0" && c.rhs == btok))
    };
    let mut out = BTreeSet::new();
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, term)) = blk.term else {
            continue;
        };
        let Some((Some(cn), t_lbl, f_lbl)) = read_cond_br(term) else {
            continue;
        };
        let (Some(&ti), Some(&fi)) = (idx_of.get(t_lbl), idx_of.get(f_lbl)) else {
            continue;
        };
        if ti == fi {
            continue;
        }
        let Some(c) = cmps.get(cn) else {
            continue;
        };
        let t_ok = (c.pred == "ne" && is_zero_cmp(c)) || is_gt_zero(c);
        let f_ok = (c.pred == "eq" && is_zero_cmp(c)) || is_le_zero(c);
        if t_ok && !panics.contains(&ti) {
            out.insert((bi, ti));
        }
        if f_ok && !panics.contains(&fi) {
            out.insert((bi, fi));
        }
    }
    out
}

/// Check that `idx_ssa` is a single-block loop counter `0..bound` in block
/// `loop_blk` where `bound == len_ssa` or `bound = umin(len_ssa, _)`, with an
/// entry guard `bound != 0` cutting all paths into `loop_blk`, and `loop_blk`
/// dominating `use_blk`.
pub(super) fn check_loop_guard(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    (idx_of, adj): (&BTreeMap<&str, usize>, &[Vec<usize>]),
    cmps: &BTreeMap<String, Cmp<'_>>,
    info: &LoopInfo,
    (idx_ssa, len_ssa, use_blk): (&str, &str, usize),
) -> bool {
    let Some((loop_blk, arms)) = info.phi_i32.get(idx_ssa) else {
        return false;
    };
    let loop_blk = *loop_blk;
    if panics.contains(&loop_blk) || !block_dominates(adj, loop_blk, use_blk) {
        return false;
    }
    let loop_lbl = blocks[loop_blk].label.as_str();
    let mut back_ssa: Option<&str> = None;
    let mut entry_preds: Vec<usize> = Vec::new();
    for (val, lbl) in arms {
        if lbl == loop_lbl {
            let Some(next) = bare_local(val) else {
                return false;
            };
            if back_ssa.replace(next).is_some() {
                return false;
            }
        } else {
            if val != "0" {
                return false;
            }
            let Some(&pi) = idx_of.get(lbl.as_str()) else {
                return false;
            };
            if !panics.contains(&pi) {
                entry_preds.push(pi);
            }
        }
    }
    let (Some(next_ssa), false) = (back_ssa, entry_preds.is_empty()) else {
        return false;
    };
    if info.inc_i32.get(next_ssa) != Some(&(loop_blk, idx_ssa.to_string())) {
        return false;
    }
    let Some((_, term)) = blocks[loop_blk].term else {
        return false;
    };
    let Some((Some(cond_name), t_lbl, f_lbl)) = read_cond_br(term) else {
        return false;
    };
    let (Some(&ti), Some(&fi)) = (idx_of.get(t_lbl), idx_of.get(f_lbl)) else {
        return false;
    };
    let back_on_true = match (ti == loop_blk, fi == loop_blk) {
        (true, false) => true,
        (false, true) => false,
        _ => return false,
    };
    let Some(c) = cmps.get(cond_name) else {
        return false;
    };
    if c.ty != "i32" {
        return false;
    }
    let next_tok = format!("%{next_ssa}");
    let bound_tok = match (back_on_true, c.pred) {
        (false, "eq") | (true, "ne") => {
            if c.lhs == next_tok {
                &c.rhs
            } else if c.rhs == next_tok {
                &c.lhs
            } else {
                return false;
            }
        }
        (true, "ult") | (false, "uge") if c.lhs == next_tok => &c.rhs,
        (true, "ugt") | (false, "ule") if c.rhs == next_tok => &c.lhs,
        _ => return false,
    };
    let Some(bound_ssa) = bare_local(bound_tok) else {
        return false;
    };
    let bound_ok = bound_ssa == len_ssa
        || info
            .umins
            .get(bound_ssa)
            .is_some_and(|(a, b)| a == len_ssa || b == len_ssa);
    if !bound_ok {
        return false;
    }
    let cut = nonzero_bound_edges(blocks, panics, idx_of, cmps, bound_ssa);
    if cut.is_empty() {
        return false;
    }
    !reaches_without(adj, loop_blk, &cut)
}
