//! Bijective sub-CFG alpha-equivalence matcher and splicer for
//! `crate::fixed_outline` (#1179).

use crate::fixed::{Blk, targets};
use crate::fixed_outline::{Callee, line_sig};
use std::collections::{HashMap, HashSet, VecDeque};

fn def_name(line: &str) -> Option<&str> {
    line.split_once(" = ")
        .and_then(|(d, _)| d.trim().strip_prefix('%'))
}

fn tokenize(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if matches!(b, b',' | b'(' | b')' | b'[' | b']') {
            out.push(&s[i..i + 1]);
            i += 1;
        } else {
            let start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b',' | b'(' | b')' | b'[' | b']')
            {
                i += 1;
            }
            out.push(&s[start..i]);
        }
    }
    out
}

fn phi_parts(line: &str) -> Option<(&str, Vec<(&str, &str)>)> {
    let (_, rhs) = line.split_once(" = phi ")?;
    let (ty, rest) = rhs.split_once(' ')?;
    let mut edges = Vec::new();
    for seg in rest.split("],") {
        let seg = seg
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim();
        let (v, l) = seg.split_once(", %")?;
        edges.push((v.trim(), l.trim()));
    }
    Some((ty, edges))
}

fn rewrite_phi_label(line: &str, from: &str, to: &str) -> String {
    let Some((lhs, rhs)) = line.split_once(" = phi ") else {
        return line.to_string();
    };
    let Some((ty, rest)) = rhs.split_once(' ') else {
        return line.to_string();
    };
    let mut out = format!("{lhs} = phi {ty} ");
    for (idx, seg) in rest.split("],").enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        let inner = seg
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim();
        if let Some((v, l)) = inner.split_once(", %") {
            let lbl = if l.trim() == from { to } else { l.trim() };
            out.push_str(&format!("[ {}, %{lbl} ]", v.trim()));
        } else {
            out.push_str(seg.trim());
        }
    }
    out
}

fn bind_defs(
    cs: &[String],
    ds: &[(usize, String)],
    vm: &mut HashMap<String, String>,
    vu: &mut HashSet<String>,
) -> bool {
    for (cl, (_, bl)) in cs.iter().zip(ds) {
        match (def_name(cl), def_name(bl)) {
            (Some(cd), Some(bd)) => {
                if vm.contains_key(cd) || !vu.insert(bd.to_string()) {
                    return false;
                }
                vm.insert(cd.to_string(), bd.to_string());
            }
            (None, None) => {}
            _ => return false,
        }
    }
    true
}

fn bind_term(
    c: &Callee,
    b_idx: &HashMap<String, usize>,
    (ct, bt): (&str, &str),
    bm: &mut HashMap<String, usize>,
    bu: &mut HashSet<usize>,
    q: &mut VecDeque<usize>,
) -> bool {
    let (cts, bts) = (targets(ct), targets(bt));
    if cts.is_empty() || cts.len() != bts.len() {
        return false;
    }
    for (cl, bl) in cts.iter().zip(&bts) {
        let (Some(&ci), Some(&bi)) = (c.block_idx.get(cl.as_str()), b_idx.get(bl.as_str())) else {
            return false;
        };
        let key = &c.blocks[ci].0;
        if let Some(&prev) = bm.get(key) {
            if prev != bi {
                return false;
            }
        } else {
            if !bu.insert(bi) {
                return false;
            }
            bm.insert(key.clone(), bi);
            q.push_back(ci);
        }
    }
    true
}

/// Match `c` starting at the suffix of `bs[eb]` and splice a scalar call in place.
pub(crate) fn match_at(
    bs: &mut Vec<Blk>,
    b_idx: &HashMap<String, usize>,
    eb: usize,
    c: &Callee,
) -> bool {
    let m0 = c.blocks[0].1.len();
    if bs[eb].1.len() < m0 {
        return false;
    }
    let k = bs[eb].1.len() - m0;
    let (has_def, op) = line_sig(&bs[eb].1[k].1);
    let cond_br = bs[eb]
        .1
        .last()
        .is_some_and(|(_, t)| t.starts_with("br i1 "));
    if has_def != c.first_sig.0 || op != c.first_sig.1 || cond_br != c.first_sig.2 {
        return false;
    }
    if bs[eb].1[k..].iter().any(|(_, l)| l.contains(" = phi ")) {
        return false;
    }

    let mut blk_map: HashMap<String, usize> = HashMap::from([(c.blocks[0].0.clone(), eb)]);
    let mut blk_used: HashSet<usize> = HashSet::from([eb]);
    let mut val_map: HashMap<String, String> = HashMap::new();
    let mut val_used: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();

    if !bind_defs(&c.blocks[0].1, &bs[eb].1[k..], &mut val_map, &mut val_used) {
        return false;
    }
    let (Some(c_last), Some((_, b_last))) = (c.blocks[0].1.last(), bs[eb].1.last()) else {
        return false;
    };
    if !bind_term(
        c,
        b_idx,
        (c_last, b_last),
        &mut blk_map,
        &mut blk_used,
        &mut queue,
    ) {
        return false;
    }
    let exit_prefix = c.blocks[c.exit_idx].1.len() - 1;
    while let Some(ci) = queue.pop_front() {
        let Some(&bi) = blk_map.get(c.blocks[ci].0.as_str()) else {
            return false;
        };
        if ci == c.exit_idx {
            if bs[bi].1.len() <= exit_prefix
                || !bind_defs(
                    &c.blocks[ci].1[..exit_prefix],
                    &bs[bi].1[..exit_prefix],
                    &mut val_map,
                    &mut val_used,
                )
            {
                return false;
            }
        } else {
            let (Some(c_term), Some((_, b_term))) = (c.blocks[ci].1.last(), bs[bi].1.last()) else {
                return false;
            };
            if bs[bi].1.len() != c.blocks[ci].1.len()
                || !bind_defs(&c.blocks[ci].1, &bs[bi].1, &mut val_map, &mut val_used)
                || !bind_term(
                    c,
                    b_idx,
                    (c_term, b_term),
                    &mut blk_map,
                    &mut blk_used,
                    &mut queue,
                )
            {
                return false;
            }
        }
    }
    if blk_map.len() != c.blocks.len() {
        return false;
    }
    let Some(&exit_cb) = blk_map.get(c.blocks[c.exit_idx].0.as_str()) else {
        return false;
    };
    if exit_cb == eb {
        return false;
    }

    let Some(arg) = verify_instructions(bs, (eb, k), c, exit_prefix, &blk_map, &val_map, &val_used)
    else {
        return false;
    };
    let Some(ret_caller) = val_map.get(c.ret_local.as_str()).cloned() else {
        return false;
    };
    let removed: HashSet<usize> = blk_used.iter().copied().filter(|&bi| bi != eb).collect();
    if !verify_isolation(
        bs,
        b_idx,
        (eb, k, exit_cb, exit_prefix),
        (&blk_used, &removed, &val_used, &ret_caller),
    ) {
        return false;
    }
    splice_call(
        bs,
        (eb, k, exit_cb, exit_prefix),
        &removed,
        c,
        (&arg, &ret_caller),
    );
    true
}

fn verify_instructions(
    bs: &[Blk],
    (eb, k): (usize, usize),
    c: &Callee,
    exit_prefix: usize,
    blk_map: &HashMap<String, usize>,
    val_map: &HashMap<String, String>,
    val_used: &HashSet<String>,
) -> Option<String> {
    let mut arg_local: Option<String> = None;
    let mut match_val = |ct: &str, bt: &str| -> bool {
        if let Some(cn) = ct.strip_prefix('%') {
            let Some(bn) = bt.strip_prefix('%') else {
                return false;
            };
            if cn == c.param {
                if val_used.contains(bn) {
                    return false;
                }
                match &arg_local {
                    Some(a) => a == bn,
                    None => {
                        arg_local = Some(bn.to_string());
                        true
                    }
                }
            } else {
                val_map.get(cn).is_some_and(|m| m == bn)
            }
        } else {
            ct == bt
        }
    };
    let mut match_line = |cl: &str, bl: &str| -> bool {
        if cl.contains(" = phi ") || bl.contains(" = phi ") {
            let (Some((cty, ces)), Some((bty, bes))) = (phi_parts(cl), phi_parts(bl)) else {
                return false;
            };
            if cty != bty || ces.len() != bes.len() {
                return false;
            }
            let mut matched = vec![false; bes.len()];
            for (cv, clbl) in ces {
                let Some(&bi) = blk_map.get(clbl) else {
                    return false;
                };
                let want = bs[bi].0.as_str();
                let Some(pos) = bes
                    .iter()
                    .enumerate()
                    .position(|(j, (_, blbl))| !matched[j] && *blbl == want)
                else {
                    return false;
                };
                if !match_val(cv, bes[pos].0) {
                    return false;
                }
                matched[pos] = true;
            }
            return true;
        }
        let (ctoks, btoks) = (tokenize(cl), tokenize(bl));
        if ctoks.len() != btoks.len() {
            return false;
        }
        let mut prev_label = false;
        for (ct, bt) in ctoks.into_iter().zip(btoks) {
            if prev_label {
                let (Some(clbl), Some(blbl)) = (ct.strip_prefix('%'), bt.strip_prefix('%')) else {
                    return false;
                };
                if blk_map
                    .get(clbl)
                    .is_none_or(|&bi| bs[bi].0.as_str() != blbl)
                {
                    return false;
                }
            } else if !match_val(ct, bt) {
                return false;
            }
            prev_label = ct == "label";
        }
        true
    };
    for (cl, (_, bl)) in c.blocks[0].1.iter().zip(&bs[eb].1[k..]) {
        if !match_line(cl, bl) {
            return None;
        }
    }
    for (ci, cb) in c.blocks.iter().enumerate() {
        if ci == 0 {
            continue;
        }
        let bi = *blk_map.get(cb.0.as_str())?;
        let limit = if ci == c.exit_idx {
            exit_prefix
        } else {
            cb.1.len()
        };
        for (cl, (_, bl)) in cb.1[..limit].iter().zip(&bs[bi].1[..limit]) {
            if !match_line(cl, bl) {
                return None;
            }
        }
    }
    arg_local
}

fn mentions_used_local(line: &str, ret_caller: &str, val_used: &HashSet<String>) -> bool {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'.' | b'_' | b'$' | b'-'))
            {
                end += 1;
            }
            let x = &line[start..end];
            if x != ret_caller && val_used.contains(x) {
                return true;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    false
}

fn verify_isolation(
    bs: &[Blk],
    b_idx: &HashMap<String, usize>,
    (eb, k, exit_cb, exit_prefix): (usize, usize, usize, usize),
    (blk_used, removed, val_used, ret_caller): (
        &HashSet<usize>,
        &HashSet<usize>,
        &HashSet<String>,
        &str,
    ),
) -> bool {
    let interior: HashSet<&str> = removed
        .iter()
        .filter(|&&bi| bi != exit_cb)
        .map(|&bi| bs[bi].0.as_str())
        .collect();
    let (exit_label, eb_label) = (bs[exit_cb].0.as_str(), bs[eb].0.as_str());
    for (bi, b) in bs.iter().enumerate() {
        if blk_used.contains(&bi) && bi != exit_cb {
            continue;
        }
        if let Some((_, term)) = b.1.last()
            && targets(term)
                .iter()
                .any(|t| b_idx.get(t.as_str()).is_some_and(|i| removed.contains(i)))
        {
            return false;
        }
    }
    let check_surviving = |lines: &[(usize, String)]| -> bool {
        for (_, l) in lines {
            if mentions_used_local(l, ret_caller, val_used) {
                return false;
            }
            if l.contains(" = phi ") {
                let Some((_, es)) = phi_parts(l) else {
                    return false;
                };
                if es.iter().any(|(_, lbl)| interior.contains(lbl)) {
                    return false;
                }
                if es.iter().any(|(_, lbl)| *lbl == exit_label)
                    && es.iter().any(|(_, lbl)| *lbl == eb_label)
                {
                    return false;
                }
            }
        }
        true
    };
    if !check_surviving(&bs[eb].1[..k]) || !check_surviving(&bs[exit_cb].1[exit_prefix..]) {
        return false;
    }
    bs.iter()
        .enumerate()
        .all(|(bi, b)| blk_used.contains(&bi) || check_surviving(&b.1))
}

fn splice_call(
    bs: &mut Vec<Blk>,
    (eb, k, exit_cb, exit_prefix): (usize, usize, usize, usize),
    removed: &HashSet<usize>,
    c: &Callee,
    (arg, ret_caller): (&str, &str),
) {
    let exit_label = bs[exit_cb].0.clone();
    let eb_label = bs[eb].0.clone();
    let ext = if c.param_w < 32 { "zeroext " } else { "" };
    let call_line = (
        bs[eb].1[k].0,
        format!(
            "%{ret_caller} = call noundef i{} @{}(i{} noundef {ext}%{arg})",
            c.ret_w, c.sym, c.param_w
        ),
    );
    let mut exit_lines = std::mem::take(&mut bs[exit_cb].1);
    bs[eb].1.truncate(k);
    bs[eb].1.push(call_line);
    bs[eb].1.extend(exit_lines.drain(exit_prefix..));
    let mut idx = 0;
    bs.retain_mut(|b| {
        let keep = !removed.contains(&idx);
        idx += 1;
        if keep {
            for (_, l) in &mut b.1 {
                if l.contains(" = phi ") && l.contains(exit_label.as_str()) {
                    *l = rewrite_phi_label(l, &exit_label, &eb_label);
                }
            }
        }
        keep
    });
}
