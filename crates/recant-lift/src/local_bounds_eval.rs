//! Value-level bound evaluation helpers for [`crate::local_bounds`].

use crate::local_bounds::DefInst;
use crate::local_bounds_cmp::{IcmpInfo, Pred};
use crate::parse::{group, parts};
use std::collections::{HashMap, HashSet};

pub(crate) fn int_width(ty: &str) -> Option<u32> {
    match ty.trim() {
        "i1" => Some(1),
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        "i64" => Some(64),
        _ => None,
    }
}

pub(crate) fn type_mask(bits: u32) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1u64 << bits) - 1
    }
}

pub(crate) fn sign_bit(bits: u32) -> u64 {
    if bits == 0 { 0 } else { 1u64 << (bits - 1) }
}

pub(crate) fn parse_signed_const(tok: &str, bits: u32) -> Option<i64> {
    let v = tok.trim().parse::<i64>().ok()?;
    if bits == 64 {
        return Some(v);
    }
    let lo = -(1i64 << (bits - 1));
    let hi = (1i64 << (bits - 1)) - 1;
    (lo..=hi).contains(&v).then_some(v)
}

pub(crate) fn parse_u64_const(tok: &str, bits: u32) -> Option<u64> {
    let v = parse_signed_const(tok, bits)?;
    Some((v as u64) & type_mask(bits))
}

pub(crate) fn var_name(tok: &str) -> Option<&str> {
    tok.trim().strip_prefix('%').map(|s| s.trim_matches('"'))
}

pub(crate) fn tighten(map: &mut HashMap<String, u32>, name: &str, bound: u32) -> bool {
    match map.get_mut(name) {
        Some(cur) if *cur <= bound => false,
        Some(cur) => {
            *cur = bound;
            true
        }
        None => {
            map.insert(name.to_string(), bound);
            true
        }
    }
}

pub(crate) fn max_of(tok: &str, bits: u32, map: &HashMap<String, u32>) -> Option<u32> {
    if let Some(u) = parse_u64_const(tok, bits) {
        return u32::try_from(u).ok();
    }
    var_name(tok).and_then(|n| map.get(n).copied())
}

pub(crate) fn is_nonneg(
    tok: &str,
    bits: u32,
    map: &HashMap<String, u32>,
    nn: &HashSet<String>,
) -> bool {
    if let Some(s) = parse_signed_const(tok, bits) {
        return s >= 0;
    }
    let Some(n) = var_name(tok) else {
        return false;
    };
    nn.contains(n) || map.get(n).is_some_and(|&m| u64::from(m) < sign_bit(bits))
}

pub(crate) fn is_nonzero(tok: &str, bits: u32, nz: &HashSet<String>) -> bool {
    parse_u64_const(tok, bits).is_some_and(|v| v > 0)
        || var_name(tok).is_some_and(|n| nz.contains(n))
}

pub(crate) fn parse_param_ranges(
    def: &str,
    gmax: &mut HashMap<String, u32>,
    gnn: &mut HashSet<String>,
    gnz: &mut HashSet<String>,
) {
    let Some(at) = def.find('@') else { return };
    let Some(rel) = def[at..].find('(') else {
        return;
    };
    let Some((ps, _)) = group(def, at + rel) else {
        return;
    };
    for p in parts(ps) {
        let ws: Vec<&str> = p.split_whitespace().collect();
        let Some(bits) = ws.first().and_then(|w| int_width(w)) else {
            continue;
        };
        let Some(name) = ws.last().and_then(|t| var_name(t)) else {
            continue;
        };
        if let Some((_, rest)) = p.split_once("range(")
            && let Some((inner, _)) = rest.split_once(')')
            && let Some((ty_lo, hi_s)) = inner.split_once(',')
            && let Some((rty, lo_s)) = ty_lo.trim().split_once(' ')
            && int_width(rty) == Some(bits)
            && let (Ok(lo), Ok(hi)) = (lo_s.trim().parse::<i64>(), hi_s.trim().parse::<i64>())
            && lo >= 0
            && hi > lo
            && let Ok(ub) = u32::try_from(hi - 1)
        {
            gmax.insert(name.to_string(), ub);
            if u64::from(ub) < sign_bit(bits) {
                gnn.insert(name.to_string());
            }
            if lo >= 1 {
                gnz.insert(name.to_string());
            }
        }
    }
}

pub(crate) fn parse_icmp(rest: &str) -> Option<IcmpInfo> {
    let rest = rest.strip_prefix("samesign ").unwrap_or(rest);
    let (pred_s, after) = rest.split_once(' ')?;
    let pred = Pred::parse(pred_s)?;
    let (ty_s, ops) = after.split_once(' ')?;
    let bits = int_width(ty_s)?;
    let (lhs, rhs) = ops.split_once(',')?;
    Some(IcmpInfo {
        pred,
        bits,
        lhs: lhs.trim().to_string(),
        rhs: rhs.trim().to_string(),
    })
}

pub(crate) fn parse_phi_edges(rest: &str) -> Option<(u32, Vec<(String, String)>)> {
    let (ty_s, edges) = rest.split_once(' ')?;
    let bits = int_width(ty_s)?;
    let mut out = Vec::new();
    for e in edges.split("],") {
        let e = e
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim();
        let (val, lbl) = e.split_once(',')?;
        let blk = lbl.trim().strip_prefix('%')?.trim_matches('"').to_string();
        out.push((val.trim().to_string(), blk));
    }
    Some((bits, out))
}

pub(crate) fn parse_add_step(rest: &str) -> Option<(u32, String, i64)> {
    let mut r = rest.trim();
    for flag in ["nuw ", "nsw "] {
        r = r.strip_prefix(flag).unwrap_or(r);
    }
    let (ty_s, ops) = r.split_once(' ')?;
    let bits = int_width(ty_s)?;
    let (a, b) = ops.split_once(',')?;
    let (a, b) = (a.trim(), b.trim());
    if let (Some(n), Some(k)) = (var_name(a), parse_signed_const(b, bits)) {
        return Some((bits, n.to_string(), k));
    }
    if let (Some(k), Some(n)) = (parse_signed_const(a, bits), var_name(b)) {
        return Some((bits, n.to_string(), k));
    }
    None
}

fn record(
    map: &mut HashMap<String, u32>,
    nn: &mut HashSet<String>,
    name: &str,
    m: u32,
    bits: u32,
) -> bool {
    let mut changed = tighten(map, name, m);
    if u64::from(m) < sign_bit(bits) {
        changed |= nn.insert(name.to_string());
    }
    changed
}

/// Evaluate one SSA definition to refine `map`, `nn`, and `nz`.
pub(crate) fn eval_def(
    d: &DefInst,
    icmps: &HashMap<String, IcmpInfo>,
    map: &mut HashMap<String, u32>,
    nn: &mut HashSet<String>,
    nz: &mut HashSet<String>,
) -> bool {
    let mut changed = false;
    let rest = d.rest.as_str();
    match d.op.as_str() {
        "and" => {
            if let Some((ty_s, ops)) = rest.split_once(' ')
                && let Some(bits) = int_width(ty_s)
                && let Some((a, b)) = ops.split_once(',')
            {
                let bound = match (max_of(a, bits, map), max_of(b, bits, map)) {
                    (Some(x), Some(y)) => Some(x.min(y)),
                    (Some(x), None) | (None, Some(x)) => Some(x),
                    _ => None,
                };
                if let Some(m) = bound {
                    changed |= record(map, nn, &d.name, m, bits);
                }
            }
        }
        "lshr" => {
            let r = rest.strip_prefix("exact ").unwrap_or(rest);
            if let Some((ty_s, ops)) = r.split_once(' ')
                && let Some(bits) = int_width(ty_s)
                && let Some((a, b)) = ops.split_once(',')
                && let Some(k) = parse_u64_const(b, bits).filter(|&k| k < u64::from(bits))
            {
                let k = k as u32;
                let m = if let Some(ma) = max_of(a, bits, map) {
                    Some(ma.checked_shr(k).unwrap_or(0))
                } else if bits - k <= 32 {
                    Some(((1u64 << (bits - k)) - 1) as u32)
                } else {
                    None
                };
                if let Some(m) = m {
                    changed |= record(map, nn, &d.name, m, bits);
                }
                if k >= 1 {
                    changed |= nn.insert(d.name.clone());
                }
            }
        }
        "urem" => {
            if let Some((ty_s, ops)) = rest.split_once(' ')
                && let Some(bits) = int_width(ty_s)
                && let Some((a, b)) = ops.split_once(',')
                && let Some(div) = parse_u64_const(b, bits).filter(|&v| v >= 1)
                && let Ok(mut m) = u32::try_from(div - 1)
            {
                if let Some(ma) = max_of(a, bits, map) {
                    m = m.min(ma);
                }
                changed |= record(map, nn, &d.name, m, bits);
            }
        }
        "zext" => {
            let r = rest.strip_prefix("nneg ").unwrap_or(rest);
            if let Some((lhs, dst_ty)) = r.split_once(" to ")
                && let Some((src_ty, src)) = lhs.trim().split_once(' ')
                && let (Some(sa), Some(sb)) = (int_width(src_ty), int_width(dst_ty))
            {
                let m = max_of(src, sa, map).or_else(|| (sa <= 16).then(|| (1u32 << sa) - 1));
                if let Some(m) = m {
                    changed |= record(map, nn, &d.name, m, sb);
                }
                if sa < sb {
                    changed |= nn.insert(d.name.clone());
                }
                if is_nonzero(src, sa, nz) {
                    changed |= nz.insert(d.name.clone());
                }
            }
        }
        "sext" => {
            if let Some((lhs, dst_ty)) = rest.split_once(" to ")
                && let Some((src_ty, src)) = lhs.trim().split_once(' ')
                && let (Some(sa), Some(sb)) = (int_width(src_ty), int_width(dst_ty))
                && is_nonneg(src, sa, map, nn)
            {
                changed |= nn.insert(d.name.clone());
                if let Some(m) = max_of(src, sa, map) {
                    changed |= record(map, nn, &d.name, m, sb);
                }
            }
        }
        "trunc" => {
            let r = rest.strip_prefix("nuw ").unwrap_or(rest);
            let r = r.strip_prefix("nsw ").unwrap_or(r);
            if let Some((lhs, dst_ty)) = r.split_once(" to ")
                && let Some((src_ty, src)) = lhs.trim().split_once(' ')
                && let (Some(sa), Some(sb)) = (int_width(src_ty), int_width(dst_ty))
            {
                if let Some(ma) = max_of(src, sa, map)
                    && u64::from(ma) <= type_mask(sb)
                {
                    changed |= record(map, nn, &d.name, ma, sb);
                } else if sb <= 16 {
                    changed |= record(map, nn, &d.name, (1u32 << sb) - 1, sb);
                }
            }
        }
        "add" => {
            let r = rest.strip_prefix("nuw ").unwrap_or(rest);
            let r = r.strip_prefix("nsw ").unwrap_or(r);
            if let Some((ty_s, ops)) = r.split_once(' ')
                && let Some(bits) = int_width(ty_s)
                && let Some((a, b)) = ops.split_once(',')
                && let (Some(ma), Some(mb)) = (max_of(a, bits, map), max_of(b, bits, map))
            {
                let sum = u64::from(ma) + u64::from(mb);
                if sum <= type_mask(bits)
                    && let Ok(m) = u32::try_from(sum)
                {
                    changed |= record(map, nn, &d.name, m, bits);
                }
            }
        }
        "sub" => {
            let r = rest.strip_prefix("nuw ").unwrap_or(rest);
            let r = r.strip_prefix("nsw ").unwrap_or(r);
            if let Some((ty_s, ops)) = r.split_once(' ')
                && let Some(bits) = int_width(ty_s)
                && let Some((a, b)) = ops.split_once(',')
                && let (Some(ka), Some(mb)) = (parse_u64_const(a, bits), max_of(b, bits, map))
                && u64::from(mb) <= ka
                && let Ok(m) = u32::try_from(ka)
            {
                changed |= record(map, nn, &d.name, m, bits);
            }
        }
        "select" => {
            let ps = parts(rest);
            if ps.len() == 3
                && let Some(cond) = ps[0].strip_prefix("i1 ").and_then(var_name)
                && let Some((ty_s, a)) = ps[1].split_once(' ')
                && let Some((ty_b, b)) = ps[2].split_once(' ')
                && ty_s == ty_b
                && let Some(bits) = int_width(ty_s)
            {
                let (a, b) = (a.trim(), b.trim());
                if is_nonneg(a, bits, map, nn) && is_nonneg(b, bits, map, nn) {
                    changed |= nn.insert(d.name.clone());
                }
                if let (Some(ma), Some(mb)) = (max_of(a, bits, map), max_of(b, bits, map)) {
                    changed |= record(map, nn, &d.name, ma.max(mb), bits);
                } else if let Some(ic) = icmps.get(cond)
                    && ic.bits == bits
                    && let Some(m) = select_clamp(ic, a, b, map, nn)
                {
                    changed |= record(map, nn, &d.name, m, bits);
                }
            }
        }
        "phi" => {
            if let Some((bits, edges)) = parse_phi_edges(rest)
                && !edges.is_empty()
            {
                if edges.iter().all(|(v, _)| is_nonneg(v, bits, map, nn)) {
                    changed |= nn.insert(d.name.clone());
                }
                if let Some(m) = edges
                    .iter()
                    .try_fold(0u32, |acc, (v, _)| Some(acc.max(max_of(v, bits, map)?)))
                {
                    changed |= record(map, nn, &d.name, m, bits);
                }
            }
        }
        "tail" | "call" => {
            let line = rest.strip_prefix("call ").unwrap_or(rest);
            changed |= eval_intrinsic(line, &d.name, map, nn, nz);
        }
        _ => {}
    }
    changed
}

fn eval_intrinsic(
    line: &str,
    name: &str,
    map: &mut HashMap<String, u32>,
    nn: &mut HashSet<String>,
    nz: &mut HashSet<String>,
) -> bool {
    let Some((before, after)) = line.split_once('@') else {
        return false;
    };
    let Some((callee, args_rest)) = after.split_once('(') else {
        return false;
    };
    let Some((args_s, _)) = args_rest.split_once(')') else {
        return false;
    };
    let Some(bits) = before.split_whitespace().last().and_then(int_width) else {
        return false;
    };
    let ps = parts(args_s);
    if ps.len() != 2 {
        return false;
    }
    let (Some((_, a)), Some((_, b))) = (ps[0].split_once(' '), ps[1].split_once(' ')) else {
        return false;
    };
    let (a, b) = (a.trim(), b.trim());
    let mut changed = false;
    if callee.starts_with("llvm.umin.") {
        if let Some(m) = match (max_of(a, bits, map), max_of(b, bits, map)) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (Some(x), None) | (None, Some(x)) => Some(x),
            _ => None,
        } {
            changed |= record(map, nn, name, m, bits);
        }
        if is_nonzero(a, bits, nz) && is_nonzero(b, bits, nz) {
            changed |= nz.insert(name.to_string());
        }
    } else if callee.starts_with("llvm.umax.") {
        if is_nonzero(a, bits, nz) || is_nonzero(b, bits, nz) {
            changed |= nz.insert(name.to_string());
        }
    } else if callee.starts_with("llvm.smax.") {
        let a_nn = is_nonneg(a, bits, map, nn);
        let b_nn = is_nonneg(b, bits, map, nn);
        if a_nn || b_nn {
            changed |= nn.insert(name.to_string());
        }
        if (a_nn && is_nonzero(a, bits, nz)) || (b_nn && is_nonzero(b, bits, nz)) {
            changed |= nz.insert(name.to_string());
        }
        if a_nn
            && b_nn
            && let (Some(ma), Some(mb)) = (max_of(a, bits, map), max_of(b, bits, map))
        {
            changed |= record(map, nn, name, ma.max(mb), bits);
        }
    } else if callee.starts_with("llvm.smin.")
        && is_nonneg(a, bits, map, nn)
        && is_nonneg(b, bits, map, nn)
    {
        changed |= nn.insert(name.to_string());
        if let Some(m) = match (max_of(a, bits, map), max_of(b, bits, map)) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (Some(x), None) | (None, Some(x)) => Some(x),
            _ => None,
        } {
            changed |= record(map, nn, name, m, bits);
        }
        if is_nonzero(a, bits, nz) && is_nonzero(b, bits, nz) {
            changed |= nz.insert(name.to_string());
        }
    }
    changed
}

fn select_clamp(
    ic: &IcmpInfo,
    a: &str,
    b: &str,
    map: &HashMap<String, u32>,
    nn: &HashSet<String>,
) -> Option<u32> {
    let try_dir = |pred: Pred, x: &str, k_tok: &str| -> Option<u32> {
        let _ = var_name(x)?;
        let ku = parse_u64_const(k_tok, ic.bits).and_then(|v| u32::try_from(v).ok())?;
        let x_nn = is_nonneg(x, ic.bits, map, nn);
        match pred {
            Pred::Ult if a == x && ku >= 1 => Some((ku - 1).max(max_of(b, ic.bits, map)?)),
            Pred::Ule if a == x => Some(ku.max(max_of(b, ic.bits, map)?)),
            Pred::Ugt if b == x => Some(ku.max(max_of(a, ic.bits, map)?)),
            Pred::Uge if b == x && ku >= 1 => Some((ku - 1).max(max_of(a, ic.bits, map)?)),
            Pred::Slt if x_nn && a == x && ku >= 1 => Some((ku - 1).max(max_of(b, ic.bits, map)?)),
            Pred::Sle if x_nn && a == x => Some(ku.max(max_of(b, ic.bits, map)?)),
            Pred::Sgt if x_nn && b == x => Some(ku.max(max_of(a, ic.bits, map)?)),
            Pred::Sge if x_nn && b == x && ku >= 1 => Some((ku - 1).max(max_of(a, ic.bits, map)?)),
            _ => None,
        }
    };
    try_dir(ic.pred, &ic.lhs, &ic.rhs).or_else(|| try_dir(ic.pred.swap(), &ic.rhs, &ic.lhs))
}
