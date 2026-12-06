//! The checker's constant-table `phi ptr` and signed constant byte-offset GEP
//! rewrite (#1308), written apart from `recant_lift::table_ptr`. Trusted code.
//!
//! When a function indexes a constant global table (`crate::llvm_table::read`)
//! and either chains a negative constant byte-offset `getelementptr` onto that
//! pointer or joins table pointers through a `phi ptr`, this pass lowers each
//! signed constant byte offset into element-index `sub`/`add` arithmetic and
//! each same-table `phi ptr` into an index `phi` followed by a single
//! `getelementptr` after the block's `phi` header. Every function without those
//! forms passes through unchanged (`Ok(None)`).

use crate::llvm_ir::split_top;
use crate::llvm_table;
use crate::llvm_tail;
use crate::llvm_target::Target;
use std::collections::{HashMap, HashSet};

type Numbered = Vec<(usize, String)>;
type OffsetCand = (usize, String, bool, u32, String, i64);
type PhiCand = (usize, String, Vec<(String, String)>);

#[derive(Clone)]
struct Entry {
    global: String,
    stride: u32,
    idx: String,
    flagged: bool,
}

struct OffsetSpec {
    name: String,
    base_ptr: String,
    base_idx: String,
    delta: i64,
    new_idx: String,
    global: String,
    stride: u32,
}

struct PhiSpec {
    name: String,
    global: String,
    stride: u32,
    arms: Vec<(String, String)>,
    used_ptrs: Vec<String>,
    new_idx: String,
}

fn unquote_local(tok: &str) -> Option<&str> {
    tok.trim().strip_prefix('%').map(|s| s.trim_matches('"'))
}

fn stride_of(ty: &str) -> Option<u32> {
    let ty = ty.trim();
    if ty == "i8" {
        return Some(1);
    }
    ty.strip_prefix('[')
        .and_then(|s| s.strip_suffix(" x i8]"))
        .and_then(|n| n.trim().parse::<u32>().ok())
}

fn elem_type(stride: u32) -> String {
    if stride == 1 {
        "i8".to_string()
    } else {
        format!("[{stride} x i8]")
    }
}

fn decode_gep(tail: &str, target: Target) -> Option<(bool, u32, &str, &str)> {
    let mut s = tail.trim_start();
    let mut flagged = false;
    while let Some(rest) = s
        .strip_prefix("inbounds ")
        .or_else(|| s.strip_prefix("nuw "))
        .or_else(|| s.strip_prefix("nusw "))
    {
        flagged = true;
        s = rest.trim_start();
    }
    let ps = split_top(s);
    let [ty, ptr_op, idx_op] = ps.as_slice() else {
        return None;
    };
    let stride = stride_of(ty)?;
    let base = ptr_op.trim().strip_prefix("ptr ")?.trim();
    let idx = target.sized(idx_op.trim())?.trim();
    Some((flagged, stride, base, idx))
}

fn decode_phi_ptr(tail: &str) -> Option<Vec<(String, String)>> {
    let body = tail.trim_start().strip_prefix("ptr ")?.trim();
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let open = rest.strip_prefix('[')?;
        let close = open.find(']')?;
        let (val, pred) = open[..close].split_once(',')?;
        let pred = unquote_local(pred)?;
        out.push((val.trim().to_string(), pred.to_string()));
        rest = open[close + 1..].trim_start();
        if let Some(after_comma) = rest.strip_prefix(',') {
            rest = after_comma.trim_start();
        } else if !rest.is_empty() {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn scan_locals(text: &str, out: &mut HashSet<String>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if i < bytes.len() && bytes[i] == b'"' {
            let lo = i + 1;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            out.insert(text[lo..i].to_string());
            i = (i + 1).min(bytes.len());
        } else {
            let lo = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || b"_.$".contains(&bytes[i]))
            {
                i += 1;
            }
            if i > lo {
                out.insert(text[lo..i].to_string());
            }
        }
    }
}

fn rhs_mentions(raw: &str, target: &str) -> bool {
    let s = llvm_tail::text(raw).unwrap_or_default();
    let t = s.trim();
    if t.is_empty() || t.starts_with("#dbg_") || t.ends_with(':') {
        return false;
    }
    let rhs = match t.split_once(" = ") {
        Some((lhs, rhs)) if lhs.starts_with('%') => rhs,
        _ => t,
    };
    let mut seen = HashSet::new();
    scan_locals(rhs, &mut seen);
    seen.contains(target)
}

fn allocate_name(stem: &str, used: &mut HashSet<String>) -> String {
    let mut cand = format!("{stem}.ix");
    let mut n = 1usize;
    while !used.insert(cand.clone()) {
        cand = format!("{stem}.ix{n}");
        n += 1;
    }
    cand
}

fn emit_local(name: &str) -> String {
    if !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.$".contains(&b))
    {
        format!("%{name}")
    } else {
        format!("%\"{name}\"")
    }
}

/// Rewrite constant-table signed byte-offset GEPs and same-table `phi ptr`s in
/// `lines`, returning `Ok(None)` when neither pattern appears.
pub(crate) fn rewrite(
    ir: &str,
    head: &str,
    lines: &[(usize, String)],
    target: Target,
) -> Result<Option<Numbered>, String> {
    let idx_ty = target.usize_type();
    let mut used = HashSet::new();
    scan_locals(head, &mut used);
    for (_, raw) in lines {
        if let Ok(s) = llvm_tail::text(raw) {
            scan_locals(s, &mut used);
        }
    }

    let mut table_ptrs: HashMap<String, Entry> = HashMap::new();
    let mut base_pos: HashMap<String, usize> = HashMap::new();
    let mut off_cands: Vec<OffsetCand> = Vec::new();
    let mut phi_cands: Vec<PhiCand> = Vec::new();

    for (pos, (_, raw)) in lines.iter().enumerate() {
        let Ok(stripped) = llvm_tail::text(raw) else {
            continue;
        };
        let t = stripped.trim();
        let Some((lhs, rhs)) = t.split_once(" = ") else {
            continue;
        };
        let Some(name) = unquote_local(lhs).map(str::to_string) else {
            continue;
        };
        let (op, tail) = rhs.trim().split_once(' ').unwrap_or((rhs.trim(), ""));
        match op {
            "getelementptr" => {
                let Some((flagged, step, base, idx)) = decode_gep(tail, target) else {
                    continue;
                };
                if let Some(g) = base.strip_prefix('@').map(|s| s.trim_matches('"'))
                    && matches!(step, 1 | 2 | 4)
                    && let Some(ix) = unquote_local(idx)
                    && let Ok(bytes) = llvm_table::read(ir, g)
                    && !bytes.is_empty()
                    && bytes.len().is_multiple_of(step as usize)
                {
                    table_ptrs.insert(
                        name.clone(),
                        Entry {
                            global: g.to_string(),
                            stride: step,
                            idx: ix.to_string(),
                            flagged,
                        },
                    );
                    base_pos.insert(name, pos);
                } else if let Some(b) = unquote_local(base)
                    && let Ok(k) = idx.parse::<i64>()
                {
                    off_cands.push((pos, name, flagged, step, b.to_string(), k));
                }
            }
            "phi" => {
                if let Some(arms) = decode_phi_ptr(tail) {
                    phi_cands.push((pos, name, arms));
                }
            }
            _ => {}
        }
    }

    if table_ptrs.is_empty() || (phi_cands.is_empty() && off_cands.iter().all(|c| c.5 >= 0)) {
        return Ok(None);
    }

    let mut offsets: HashMap<usize, OffsetSpec> = HashMap::new();
    let mut phis: HashMap<usize, PhiSpec> = HashMap::new();
    let mut saw_neg = false;
    let mut progress = true;

    while progress {
        progress = false;
        for &(pos, ref name, flagged, step, ref base_local, k) in &off_cands {
            if offsets.contains_key(&pos) {
                continue;
            }
            let Some(base) = table_ptrs.get(base_local).cloned() else {
                continue;
            };
            if k < 0 {
                if flagged || base.flagged {
                    return Err(format!(
                        "negative offset on inbounds/nuw table pointer `%{name}`"
                    ));
                }
                saw_neg = true;
            }
            let Some(byte_delta) = i64::from(step).checked_mul(k) else {
                if k < 0 {
                    return Err(format!("table pointer offset overflow on `%{name}`"));
                }
                continue;
            };
            if byte_delta % i64::from(base.stride) != 0 {
                if k < 0 {
                    return Err(format!(
                        "misaligned constant byte offset {byte_delta} on table `@{}` pointer `%{name}`",
                        base.global
                    ));
                }
                continue;
            }
            let delta = byte_delta / i64::from(base.stride);
            if delta.abs() >= (1i64 << 30) {
                if k < 0 {
                    return Err(format!(
                        "table pointer element offset {delta} out of range on `%{name}`"
                    ));
                }
                continue;
            }
            let new_idx = if delta == 0 {
                base.idx.clone()
            } else {
                allocate_name(name, &mut used)
            };
            table_ptrs.insert(
                name.clone(),
                Entry {
                    global: base.global.clone(),
                    stride: base.stride,
                    idx: new_idx.clone(),
                    flagged: flagged || base.flagged,
                },
            );
            offsets.insert(
                pos,
                OffsetSpec {
                    name: name.clone(),
                    base_ptr: base_local.clone(),
                    base_idx: base.idx,
                    delta,
                    new_idx,
                    global: base.global,
                    stride: base.stride,
                },
            );
            progress = true;
        }
        for &(pos, ref name, ref arms) in &phi_cands {
            if phis.contains_key(&pos) {
                continue;
            }
            let any = arms
                .iter()
                .any(|(v, _)| unquote_local(v).is_some_and(|n| table_ptrs.contains_key(n)));
            if !any {
                continue;
            }
            let all = arms
                .iter()
                .all(|(v, _)| unquote_local(v).is_some_and(|n| table_ptrs.contains_key(n)));
            if !all {
                continue;
            }
            let mut key: Option<(&str, u32)> = None;
            let mut idx_arms = Vec::with_capacity(arms.len());
            let mut used_ptrs = Vec::with_capacity(arms.len());
            for (v, pred) in arms {
                let arm = unquote_local(v).unwrap_or_default();
                let entry = &table_ptrs[arm];
                match key {
                    None => key = Some((entry.global.as_str(), entry.stride)),
                    Some((g, s)) if g != entry.global || s != entry.stride => {
                        return Err(format!(
                            "table pointer `phi` `%{name}` joins distinct tables or strides"
                        ));
                    }
                    _ => {}
                }
                idx_arms.push((entry.idx.clone(), pred.clone()));
                used_ptrs.push(arm.to_string());
            }
            let (g, s) = key.expect("non-empty phi");
            let new_idx = allocate_name(name, &mut used);
            let global = g.to_string();
            table_ptrs.insert(
                name.clone(),
                Entry {
                    global: global.clone(),
                    stride: s,
                    idx: new_idx.clone(),
                    flagged: false,
                },
            );
            phis.insert(
                pos,
                PhiSpec {
                    name: name.clone(),
                    global,
                    stride: s,
                    arms: idx_arms,
                    used_ptrs,
                    new_idx,
                },
            );
            progress = true;
        }
    }

    for &(pos, ref name, ref arms) in &phi_cands {
        if !phis.contains_key(&pos)
            && arms
                .iter()
                .any(|(v, _)| unquote_local(v).is_some_and(|n| table_ptrs.contains_key(n)))
        {
            return Err(format!(
                "table pointer `phi` `%{name}` has non-table or cyclic operand"
            ));
        }
    }

    if !saw_neg && phis.is_empty() {
        return Ok(None);
    }

    let mut rewritten: HashSet<usize> = offsets.keys().copied().collect();
    rewritten.extend(phis.keys().copied());

    let mut consumed: HashSet<String> = HashSet::new();
    for o in offsets.values() {
        consumed.insert(o.base_ptr.clone());
    }
    for p in phis.values() {
        consumed.extend(p.used_ptrs.iter().cloned());
    }

    let used_elsewhere = |name: &str| -> bool {
        lines
            .iter()
            .enumerate()
            .any(|(pos, (_, raw))| !rewritten.contains(&pos) && rhs_mentions(raw, name))
    };

    let mut drop_bases: HashSet<usize> = HashSet::new();
    for (name, &pos) in &base_pos {
        if consumed.contains(name) && !used_elsewhere(name) {
            drop_bases.insert(pos);
        }
    }

    let mut out = Vec::with_capacity(lines.len() + phis.len() * 2 + offsets.len());
    let mut deferred_geps: Vec<(usize, String)> = Vec::new();

    for (pos, &(line_no, ref raw)) in lines.iter().enumerate() {
        let stripped = llvm_tail::text(raw).unwrap_or_default();
        let trimmed = stripped.trim();
        let is_phi = trimmed
            .split_once(" = ")
            .is_some_and(|(_, rhs)| rhs.trim_start().starts_with("phi "));
        if !deferred_geps.is_empty() && !is_phi {
            out.append(&mut deferred_geps);
        }

        if drop_bases.contains(&pos) {
            continue;
        }
        if let Some(o) = offsets.get(&pos) {
            if o.delta < 0 {
                out.push((
                    line_no,
                    format!(
                        "  {} = sub {idx_ty} {}, {}",
                        emit_local(&o.new_idx),
                        emit_local(&o.base_idx),
                        -o.delta
                    ),
                ));
            } else if o.delta > 0 {
                out.push((
                    line_no,
                    format!(
                        "  {} = add {idx_ty} {}, {}",
                        emit_local(&o.new_idx),
                        emit_local(&o.base_idx),
                        o.delta
                    ),
                ));
            }
            if used_elsewhere(&o.name) {
                let ty = elem_type(o.stride);
                out.push((
                    line_no,
                    format!(
                        "  {} = getelementptr {ty}, ptr @{}, {idx_ty} {}",
                        emit_local(&o.name),
                        o.global,
                        emit_local(&o.new_idx)
                    ),
                ));
            }
            continue;
        }
        if let Some(p) = phis.get(&pos) {
            let arms: Vec<String> = p
                .arms
                .iter()
                .map(|(ix, pred)| format!("[ {}, {} ]", emit_local(ix), emit_local(pred)))
                .collect();
            out.push((
                line_no,
                format!(
                    "  {} = phi {idx_ty} {}",
                    emit_local(&p.new_idx),
                    arms.join(", ")
                ),
            ));
            let ty = elem_type(p.stride);
            deferred_geps.push((
                line_no,
                format!(
                    "  {} = getelementptr {ty}, ptr @{}, {idx_ty} {}",
                    emit_local(&p.name),
                    p.global,
                    emit_local(&p.new_idx)
                ),
            ));
            continue;
        }
        out.push((line_no, raw.clone()));
    }
    if !deferred_geps.is_empty() {
        out.append(&mut deferred_geps);
    }

    Ok(Some(out))
}
