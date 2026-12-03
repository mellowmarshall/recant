//! Bijective sub-CFG alpha-equivalence matcher and splicer for
//! [`crate::llvm_fixed_outline`] (#1179): trusted code, written apart from
//! `recant_lift::fixed_outline_match`.

use crate::llvm_fixed_outline::{Raw, ScalarDef};
use crate::llvm_trip_fold::{edges, names};
use std::collections::{BTreeMap, BTreeSet};

fn branch_labels(term: &str) -> Vec<&str> {
    let ws: Vec<&str> = term.split_whitespace().collect();
    (1..ws.len())
        .filter(|&i| ws[i - 1] == "label")
        .map(|i| ws[i].trim_end_matches(',').trim_start_matches('%'))
        .collect()
}

fn lhs(line: &str) -> Option<&str> {
    line.split_once(" = ")
        .and_then(|(d, _)| d.trim().strip_prefix('%'))
}

fn split_tokens(line: &str) -> Vec<&str> {
    let mut toks = Vec::new();
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
        } else if matches!(b[i], b',' | b'(' | b')' | b'[' | b']') {
            toks.push(&line[i..i + 1]);
            i += 1;
        } else {
            let s = i;
            while i < b.len()
                && !b[i].is_ascii_whitespace()
                && !matches!(b[i], b',' | b'(' | b')' | b'[' | b']')
            {
                i += 1;
            }
            toks.push(&line[s..i]);
        }
    }
    toks
}

fn replace_phi_pred(line: &str, old_lbl: &str, new_lbl: &str) -> String {
    let Some((d, rhs)) = line.split_once(" = phi ") else {
        return line.to_string();
    };
    let Some((ty, _)) = rhs.split_once(' ') else {
        return line.to_string();
    };
    let parts: Vec<String> = edges(&format!("phi {rhs}"))
        .into_iter()
        .map(|(v, l)| {
            let l = if l == old_lbl { new_lbl } else { l.as_str() };
            format!("[ {v}, %{l} ]")
        })
        .collect();
    format!("{d} = phi {ty} {}", parts.join(", "))
}

fn record_defs(
    ds: &[String],
    rs: &[(usize, String)],
    vm: &mut BTreeMap<String, String>,
    vu: &mut BTreeSet<String>,
) -> bool {
    for (dl, (_, rl)) in ds.iter().zip(rs) {
        match (lhs(dl), lhs(rl)) {
            (Some(a), Some(b)) => {
                if vm.contains_key(a) || !vu.insert(b.to_string()) {
                    return false;
                }
                vm.insert(a.to_string(), b.to_string());
            }
            (None, None) => {}
            _ => return false,
        }
    }
    true
}

fn record_succs(
    def: &ScalarDef,
    def_index: &BTreeMap<&str, usize>,
    raw_index: &BTreeMap<&str, usize>,
    (dt, rt): (&str, &str),
    bm: &mut BTreeMap<String, usize>,
    bu: &mut BTreeSet<usize>,
    todo: &mut Vec<usize>,
) -> bool {
    let (dts, rts) = (branch_labels(dt), branch_labels(rt));
    if dts.is_empty() || dts.len() != rts.len() {
        return false;
    }
    for (dl, rl) in dts.into_iter().zip(rts) {
        let (Some(&di), Some(&ri)) = (def_index.get(dl), raw_index.get(rl)) else {
            return false;
        };
        let key = &def.blocks[di].0;
        match bm.get(key) {
            Some(&prev) if prev != ri => return false,
            Some(_) => {}
            None => {
                if !bu.insert(ri) {
                    return false;
                }
                bm.insert(key.clone(), ri);
                todo.push(di);
            }
        }
    }
    true
}

/// Match `def` starting at the suffix of `raw[entry]` and splice a scalar call.
pub(crate) fn match_region(raw: &[Raw], entry: usize, def: &ScalarDef) -> Option<Vec<Raw>> {
    let n0 = def.blocks[0].1.len();
    if raw[entry].1.len() < n0 {
        return None;
    }
    let start_at = raw[entry].1.len() - n0;
    if raw[entry].1[start_at..]
        .iter()
        .any(|(_, t)| t.contains(" = phi "))
    {
        return None;
    }
    let def_index: BTreeMap<&str, usize> = def
        .blocks
        .iter()
        .enumerate()
        .map(|(i, (l, _))| (l.as_str(), i))
        .collect();
    let raw_index: BTreeMap<&str, usize> = raw
        .iter()
        .enumerate()
        .map(|(i, (l, _))| (l.as_str(), i))
        .collect();

    let mut bmap: BTreeMap<String, usize> = BTreeMap::from([(def.blocks[0].0.clone(), entry)]);
    let mut bused: BTreeSet<usize> = BTreeSet::from([entry]);
    let mut vmap: BTreeMap<String, String> = BTreeMap::new();
    let mut vused: BTreeSet<String> = BTreeSet::new();
    let mut work: Vec<usize> = Vec::new();

    if !record_defs(
        &def.blocks[0].1,
        &raw[entry].1[start_at..],
        &mut vmap,
        &mut vused,
    ) || !record_succs(
        def,
        &def_index,
        &raw_index,
        (def.blocks[0].1.last()?, &raw[entry].1.last()?.1),
        &mut bmap,
        &mut bused,
        &mut work,
    ) {
        return None;
    }
    let exit_keep = def.blocks[def.exit_block].1.len() - 1;
    let mut cursor = 0;
    while cursor < work.len() {
        let di = work[cursor];
        cursor += 1;
        let ri = *bmap.get(def.blocks[di].0.as_str())?;
        if di == def.exit_block {
            if raw[ri].1.len() <= exit_keep
                || !record_defs(
                    &def.blocks[di].1[..exit_keep],
                    &raw[ri].1[..exit_keep],
                    &mut vmap,
                    &mut vused,
                )
            {
                return None;
            }
        } else if raw[ri].1.len() != def.blocks[di].1.len()
            || !record_defs(&def.blocks[di].1, &raw[ri].1, &mut vmap, &mut vused)
            || !record_succs(
                def,
                &def_index,
                &raw_index,
                (def.blocks[di].1.last()?, &raw[ri].1.last()?.1),
                &mut bmap,
                &mut bused,
                &mut work,
            )
        {
            return None;
        }
    }
    if bmap.len() != def.blocks.len() {
        return None;
    }
    let exit_ri = *bmap.get(def.blocks[def.exit_block].0.as_str())?;
    if exit_ri == entry {
        return None;
    }

    let arg = check_body(raw, (entry, start_at), def, exit_keep, &bmap, &vmap, &vused)?;
    let ret_name = vmap.get(def.ret_local.as_str())?.clone();
    let dropped: BTreeSet<usize> = bused.iter().copied().filter(|&i| i != entry).collect();
    if !check_isolation(
        raw,
        &raw_index,
        (entry, start_at, exit_ri, exit_keep),
        (&bused, &dropped, &vused, &ret_name),
    ) {
        return None;
    }
    Some(rewrite_region(
        raw,
        (entry, start_at, exit_ri, exit_keep),
        &dropped,
        def,
        (&arg, &ret_name),
    ))
}

fn check_body(
    raw: &[Raw],
    (entry, start_at): (usize, usize),
    def: &ScalarDef,
    exit_keep: usize,
    bmap: &BTreeMap<String, usize>,
    vmap: &BTreeMap<String, String>,
    vused: &BTreeSet<String>,
) -> Option<String> {
    let mut arg_name: Option<String> = None;
    let mut eq_val = |dt: &str, rt: &str| -> bool {
        if let Some(dn) = dt.strip_prefix('%') {
            let Some(rn) = rt.strip_prefix('%') else {
                return false;
            };
            if dn == def.param_name {
                if vused.contains(rn) {
                    return false;
                }
                match &arg_name {
                    Some(prev) => prev == rn,
                    None => {
                        arg_name = Some(rn.to_string());
                        true
                    }
                }
            } else {
                vmap.get(dn).is_some_and(|mapped| mapped == rn)
            }
        } else {
            dt == rt
        }
    };
    let mut eq_inst = |dl: &str, rl: &str| -> bool {
        if dl.contains(" = phi ") || rl.contains(" = phi ") {
            let (Some((_, drhs)), Some((_, rrhs))) =
                (dl.split_once(" = phi "), rl.split_once(" = phi "))
            else {
                return false;
            };
            let (Some((dty, _)), Some((rty, _))) = (drhs.split_once(' '), rrhs.split_once(' '))
            else {
                return false;
            };
            if dty != rty {
                return false;
            }
            let des = edges(&format!("phi {drhs}"));
            let res = edges(&format!("phi {rrhs}"));
            if des.len() != res.len() {
                return false;
            }
            let mut used = vec![false; res.len()];
            for (dv, dlbl) in des {
                let Some(&ri) = bmap.get(dlbl.as_str()) else {
                    return false;
                };
                let target = raw[ri].0.as_str();
                let Some(pos) = res
                    .iter()
                    .enumerate()
                    .position(|(j, (_, rlbl))| !used[j] && rlbl == target)
                else {
                    return false;
                };
                if !eq_val(&dv, &res[pos].0) {
                    return false;
                }
                used[pos] = true;
            }
            return true;
        }
        let (dts, rts) = (split_tokens(dl), split_tokens(rl));
        if dts.len() != rts.len() {
            return false;
        }
        let mut after_label = false;
        for (dt, rt) in dts.into_iter().zip(rts) {
            if after_label {
                let (Some(dlbl), Some(rlbl)) = (dt.strip_prefix('%'), rt.strip_prefix('%')) else {
                    return false;
                };
                if bmap.get(dlbl).is_none_or(|&ri| raw[ri].0.as_str() != rlbl) {
                    return false;
                }
            } else if !eq_val(dt, rt) {
                return false;
            }
            after_label = dt == "label";
        }
        true
    };
    for (dl, (_, rl)) in def.blocks[0].1.iter().zip(&raw[entry].1[start_at..]) {
        if !eq_inst(dl, rl) {
            return None;
        }
    }
    for (di, (dlbl, dls)) in def.blocks.iter().enumerate() {
        if di == 0 {
            continue;
        }
        let ri = *bmap.get(dlbl.as_str())?;
        let count = if di == def.exit_block {
            exit_keep
        } else {
            dls.len()
        };
        for (dl, (_, rl)) in dls[..count].iter().zip(&raw[ri].1[..count]) {
            if !eq_inst(dl, rl) {
                return None;
            }
        }
    }
    arg_name
}

fn check_isolation(
    raw: &[Raw],
    raw_index: &BTreeMap<&str, usize>,
    (entry, start_at, exit_ri, exit_keep): (usize, usize, usize, usize),
    (bused, dropped, vused, ret_name): (
        &BTreeSet<usize>,
        &BTreeSet<usize>,
        &BTreeSet<String>,
        &str,
    ),
) -> bool {
    let interior_lbls: BTreeSet<&str> = dropped
        .iter()
        .filter(|&&i| i != exit_ri)
        .map(|&i| raw[i].0.as_str())
        .collect();
    let (exit_lbl, entry_lbl) = (raw[exit_ri].0.as_str(), raw[entry].0.as_str());
    for (ri, (_, ls)) in raw.iter().enumerate() {
        if bused.contains(&ri) && ri != exit_ri {
            continue;
        }
        if let Some((_, term)) = ls.last()
            && branch_labels(term)
                .into_iter()
                .any(|t| raw_index.get(t).is_some_and(|i| dropped.contains(i)))
        {
            return false;
        }
    }
    let ok_surviving = |ls: &[(usize, String)]| -> bool {
        for (_, l) in ls {
            for (_, _, x) in names(l) {
                if x != ret_name && vused.contains(x) {
                    return false;
                }
            }
            if let Some((_, rhs)) = l.split_once(" = phi ") {
                let es = edges(&format!("phi {rhs}"));
                if es
                    .iter()
                    .any(|(_, lbl)| interior_lbls.contains(lbl.as_str()))
                {
                    return false;
                }
                if es.iter().any(|(_, lbl)| lbl == exit_lbl)
                    && es.iter().any(|(_, lbl)| lbl == entry_lbl)
                {
                    return false;
                }
            }
        }
        true
    };
    if !ok_surviving(&raw[entry].1[..start_at]) || !ok_surviving(&raw[exit_ri].1[exit_keep..]) {
        return false;
    }
    raw.iter()
        .enumerate()
        .all(|(ri, (_, ls))| bused.contains(&ri) || ok_surviving(ls))
}

fn rewrite_region(
    raw: &[Raw],
    (entry, start_at, exit_ri, exit_keep): (usize, usize, usize, usize),
    dropped: &BTreeSet<usize>,
    def: &ScalarDef,
    (arg, ret_name): (&str, &str),
) -> Vec<Raw> {
    let (exit_lbl, entry_lbl) = (raw[exit_ri].0.as_str(), raw[entry].0.as_str());
    let zext = if def.param_bits < 32 { "zeroext " } else { "" };
    let call_ins = (
        raw[entry].1[start_at].0,
        format!(
            "%{ret_name} = call noundef i{} @{}(i{} noundef {zext}%{arg})",
            def.ret_bits, def.symbol, def.param_bits
        ),
    );
    let mut out = Vec::with_capacity(raw.len() - dropped.len());
    for (ri, (lbl, ls)) in raw.iter().enumerate() {
        if dropped.contains(&ri) {
            continue;
        }
        let mut kept: Vec<(usize, String)> = if ri == entry {
            let mut combined = raw[entry].1[..start_at].to_vec();
            combined.push(call_ins.clone());
            combined.extend_from_slice(&raw[exit_ri].1[exit_keep..]);
            combined
        } else {
            ls.clone()
        };
        for (_, l) in &mut kept {
            if l.contains(" = phi ") {
                *l = replace_phi_pred(l, exit_lbl, entry_lbl);
            }
        }
        out.push((lbl.clone(), kept));
    }
    out
}
