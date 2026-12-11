//! Loop-indexed `0..umin(len_a, len_b)` CFG bounds verification for multi-field
//! `i16` struct-embedded field slices (`crate::slice_field_i16_guard`, #1825).

use crate::parse::parts;
use crate::slice_field_guard::{RawBlk, canon_tok, parse_cond_br};
use crate::slice_field_i16::PtrInfo;
use crate::slice_field_wide_guard::dominates;
use std::collections::{HashMap, HashSet};

pub(super) struct LoopInfo {
    umins: HashMap<String, (usize, String, String)>,
    phis: HashMap<String, (usize, Vec<(String, String)>)>,
    inc1s: HashMap<String, (usize, String)>,
}

fn parse_umin(rhs: &str) -> Option<(String, String)> {
    let s = rhs.strip_prefix("tail ").unwrap_or(rhs);
    let s = s.strip_prefix("call ")?;
    let s = s.strip_prefix("noundef ").unwrap_or(s);
    let inner = s.strip_prefix("i32 @llvm.umin.i32(")?.strip_suffix(')')?;
    let [a, b] = parts(inner)[..] else {
        return None;
    };
    let loc = |t: &str| {
        t.trim()
            .strip_prefix("i32 ")?
            .trim()
            .strip_prefix('%')
            .map(|n| n.trim_matches('"').to_string())
    };
    Some((loc(a)?, loc(b)?))
}

fn parse_phi_i32(rhs: &str) -> Option<Vec<(String, String)>> {
    let rest = rhs.strip_prefix("phi ")?.trim_start();
    let open = rest.find('[')?;
    if rest[..open].trim() != "i32" {
        return None;
    }
    let mut out = Vec::new();
    for seg in parts(&rest[open..]) {
        let inner = seg.trim().strip_prefix('[')?.strip_suffix(']')?;
        let [v, l] = parts(inner)[..] else {
            return None;
        };
        let lbl = l.trim().strip_prefix('%')?.trim_matches('"').to_string();
        out.push((canon_tok(v.trim()), lbl));
    }
    (!out.is_empty()).then_some(out)
}

fn parse_add1_i32(rhs: &str) -> Option<String> {
    let mut s = rhs.strip_prefix("add ")?.trim_start();
    while let Some(r) = s.strip_prefix("nuw ").or_else(|| s.strip_prefix("nsw ")) {
        s = r.trim_start();
    }
    let [a, b] = parts(s.strip_prefix("i32 ")?)[..] else {
        return None;
    };
    let (a, b) = (canon_tok(a), canon_tok(b));
    if b == "1" {
        a.strip_prefix('%').map(str::to_string)
    } else if a == "1" {
        b.strip_prefix('%').map(str::to_string)
    } else {
        None
    }
}

fn is_nonzero_edge(
    (pred, ty, lhs, rhs): (&str, &str, &str, &str),
    taken_true: bool,
    bound_tok: &str,
) -> bool {
    if ty != "i32" {
        return false;
    }
    let (lhs, rhs) = (canon_tok(lhs), canon_tok(rhs));
    let pair_zero = (lhs == bound_tok && rhs == "0") || (lhs == "0" && rhs == bound_tok);
    if taken_true {
        (pred == "ne" && pair_zero)
            || (pred == "ugt" && lhs == bound_tok && rhs == "0")
            || (pred == "ult" && lhs == "0" && rhs == bound_tok)
    } else {
        (pred == "eq" && pair_zero)
            || (pred == "ule" && lhs == bound_tok && rhs == "0")
            || (pred == "uge" && lhs == "0" && rhs == bound_tok)
    }
}

pub(super) fn reaches_without(
    succs: &[Vec<usize>],
    target: usize,
    cut: &HashSet<(usize, usize)>,
) -> bool {
    let (mut seen, mut stack) = (HashSet::new(), vec![0usize]);
    while let Some(u) = stack.pop() {
        if u == target {
            return true;
        }
        if seen.insert(u) {
            for &v in &succs[u] {
                if !cut.contains(&(u, v)) {
                    stack.push(v);
                }
            }
        }
    }
    false
}

pub(super) fn collect_loop_info(blocks: &[RawBlk<'_>]) -> LoopInfo {
    let (mut umins, mut phis, mut inc1s) = (HashMap::new(), HashMap::new(), HashMap::new());
    for (bi, blk) in blocks.iter().enumerate() {
        for &(_, t) in &blk.insts {
            let Some((lhs, rhs)) = t.split_once(" = ") else {
                continue;
            };
            let Some(n) = lhs.strip_prefix('%').map(|x| x.trim_matches('"')) else {
                continue;
            };
            if let Some((a, b)) = parse_umin(rhs) {
                umins.insert(n.to_string(), (bi, a, b));
            } else if let Some(inc) = parse_phi_i32(rhs) {
                phis.insert(n.to_string(), (bi, inc));
            } else if let Some(src) = parse_add1_i32(rhs) {
                inc1s.insert(n.to_string(), (bi, src));
            }
        }
    }
    LoopInfo { umins, phis, inc1s }
}

/// Verify that an element access in `acc_blk` using `info`'s loop counter runs
/// strictly over `0..bound` with entry check `bound != 0` and `bound <= len_ssa`
/// (either `bound == len_ssa` or `bound = umin(len_ssa, _)`).
#[allow(clippy::too_many_arguments)]
pub(super) fn check_loop_guard(
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    label_to_idx: &HashMap<&str, usize>,
    succs: &[Vec<usize>],
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    li: &LoopInfo,
    info: &PtrInfo,
    (acc_blk, len_ssa, len_blk): (usize, &str, usize),
) -> bool {
    let Some(iter_ssa) = info.iter.as_deref() else {
        return false;
    };
    let Some((loop_blk, incoming)) = li.phis.get(iter_ssa) else {
        return false;
    };
    let loop_blk = *loop_blk;
    if loop_blk == 0 || loop_blk != acc_blk || panic_set.contains(&loop_blk) {
        return false;
    }
    let loop_lbl = blocks[loop_blk].label.as_str();
    let (mut back_next, mut entries) = (None, 0usize);
    for (val, lbl) in incoming {
        if lbl == loop_lbl {
            let Some(next) = val.strip_prefix('%') else {
                return false;
            };
            if back_next.replace(next).is_some() {
                return false;
            }
        } else {
            if val != "0" {
                return false;
            }
            entries += 1;
        }
    }
    let (Some(next_ssa), true) = (back_next, entries > 0) else {
        return false;
    };
    if !li
        .inc1s
        .get(next_ssa)
        .is_some_and(|(b, base)| *b == loop_blk && base == iter_ssa)
    {
        return false;
    }
    let Some((_, term)) = blocks[loop_blk].term else {
        return false;
    };
    let Some((Some(cond), t_lbl, f_lbl)) = parse_cond_br(term) else {
        return false;
    };
    let Some(&(pred, "i32", lhs, rhs)) = icmps.get(cond) else {
        return false;
    };
    let next_tok = format!("%{next_ssa}");
    let (lhs, rhs) = (canon_tok(lhs), canon_tok(rhs));
    let bound_tok = if f_lbl == loop_lbl && t_lbl != loop_lbl {
        match pred {
            "eq" if lhs == next_tok => Some(rhs),
            "eq" if rhs == next_tok => Some(lhs),
            "uge" if lhs == next_tok => Some(rhs),
            "ule" if rhs == next_tok => Some(lhs),
            _ => None,
        }
    } else if t_lbl == loop_lbl && f_lbl != loop_lbl {
        match pred {
            "ne" if lhs == next_tok => Some(rhs),
            "ne" if rhs == next_tok => Some(lhs),
            "ult" if lhs == next_tok => Some(rhs),
            "ugt" if rhs == next_tok => Some(lhs),
            _ => None,
        }
    } else {
        None
    };
    let Some(bound_ssa) = bound_tok.as_deref().and_then(|s| s.strip_prefix('%')) else {
        return false;
    };
    let bound_ok = if bound_ssa == len_ssa {
        dominates(succs, len_blk, loop_blk)
    } else {
        li.umins.get(bound_ssa).is_some_and(|(u_blk, a, b)| {
            dominates(succs, *u_blk, loop_blk)
                && dominates(succs, len_blk, *u_blk)
                && (a == len_ssa || b == len_ssa)
        })
    };
    if !bound_ok {
        return false;
    }
    let b_tok = format!("%{bound_ssa}");
    let mut guards = HashSet::new();
    for (bi, blk) in blocks.iter().enumerate() {
        let Some((_, bterm)) = blk.term else {
            continue;
        };
        let Some((Some(cname), tl, fl)) = parse_cond_br(bterm) else {
            continue;
        };
        let (Some(&ti), Some(&fi)) = (label_to_idx.get(tl), label_to_idx.get(fl)) else {
            continue;
        };
        if ti == fi {
            continue;
        }
        let Some(&cmp) = icmps.get(cname) else {
            continue;
        };
        if !panic_set.contains(&ti) && is_nonzero_edge(cmp, true, &b_tok) {
            guards.insert((bi, ti));
        }
        if !panic_set.contains(&fi) && is_nonzero_edge(cmp, false, &b_tok) {
            guards.insert((bi, fi));
        }
    }
    !reaches_without(succs, loop_blk, &guards)
}
