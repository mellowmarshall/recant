//! Constant-table pointer `phi ptr` and signed byte-offset GEP rewrite (#1308).
//!
//! Rustc's RV32IM lowering of `fft::twiddle_q15` emits two pointer forms over
//! the same constant global array that the base indexed-memory reader does not
//! accept directly:
//! - a signed constant byte-offset GEP chained onto an indexed constant-table
//!   GEP (`%3 = getelementptr [2 x i8], ptr @tbl, i32 %0` followed by
//!   `%4 = getelementptr i8, ptr %3, i32 -2048`), and
//! - a `phi ptr` merging two indexed pointers into the same constant global
//!   table with identical element stride (`phi ptr [ %6, %bb5 ], [ %4, %exit ]`).
//!
//! When either form appears on a constant global table, this pass rewrites the
//! signed byte offset into element-index arithmetic (`sub`/`add` on the index)
//! and replaces the `phi ptr` with an index `phi` followed by one table
//! `getelementptr` after the block's `phi` header, dropping dead intermediate
//! table GEPs whose only uses were the rewritten pointer instructions. Every
//! function without those forms is returned unchanged (`Ok(None)`).

use crate::line;
use crate::parse::parts;
use crate::target::Target;
use std::collections::{HashMap, HashSet};

type Numbered = Vec<(usize, String)>;
type OffsetCand = (usize, usize, String, bool, u32, String, i64);
type PhiCand = (usize, usize, String, Vec<(String, String)>);

#[derive(Clone, Debug)]
struct TablePtr {
    global: String,
    stride: u32,
    idx: String,
    flagged: bool,
}

#[derive(Clone, Debug)]
struct OffsetRewrite {
    name: String,
    base_ptr: String,
    base_idx: String,
    delta: i64,
    tp: TablePtr,
}

#[derive(Clone, Debug)]
struct PhiRewrite {
    name: String,
    tp: TablePtr,
    arms: Vec<(String, String)>,
    consumed_ptrs: Vec<String>,
}

fn clean_local(tok: &str) -> Option<&str> {
    tok.trim().strip_prefix('%').map(|s| s.trim_matches('"'))
}

fn gep_stride(ty: &str) -> Option<u32> {
    match ty.trim() {
        "i8" => Some(1),
        t => t
            .strip_prefix('[')
            .and_then(|t| t.strip_suffix(" x i8]"))
            .and_then(|n| n.trim().parse::<u32>().ok()),
    }
}

fn gep_ty(stride: u32) -> String {
    if stride == 1 {
        "i8".to_string()
    } else {
        format!("[{stride} x i8]")
    }
}

fn parse_gep(rest: &str, target: Target) -> Option<(bool, u32, &str, &str)> {
    let mut stripped = rest.trim_start();
    let mut has_flags = false;
    loop {
        let next = stripped
            .strip_prefix("inbounds ")
            .or_else(|| stripped.strip_prefix("nuw "))
            .or_else(|| stripped.strip_prefix("nusw "));
        match next {
            Some(s) => {
                has_flags = true;
                stripped = s.trim_start();
            }
            None => break,
        }
    }
    let ps = parts(stripped);
    let [ty, base, idx] = ps.as_slice() else {
        return None;
    };
    let stride = gep_stride(ty)?;
    let base = base.trim().strip_prefix("ptr ")?.trim();
    let idx = target.after_index(idx)?.trim();
    Some((has_flags, stride, base, idx))
}

fn parse_phi_ptr(rest: &str) -> Option<Vec<(String, String)>> {
    let body = rest.strip_prefix("ptr ")?.trim();
    let mut arms = Vec::new();
    for chunk in body.split(']') {
        let chunk = chunk.trim().trim_start_matches(',').trim();
        if chunk.is_empty() {
            continue;
        }
        let inner = chunk.strip_prefix('[')?.trim();
        let (val, pred) = inner.split_once(',')?;
        let pred = clean_local(pred)?;
        arms.push((val.trim().to_string(), pred.to_string()));
    }
    (!arms.is_empty()).then_some(arms)
}

fn for_each_local(text: &str, mut f: impl FnMut(&str)) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if i < bytes.len() && bytes[i] == b'"' {
            let start = i + 1;
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            f(&text[start..i]);
            i = (i + 1).min(bytes.len());
        } else {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || b"_.$".contains(&bytes[i]))
            {
                i += 1;
            }
            if i > start {
                f(&text[start..i]);
            }
        }
    }
}

fn fmt_local(name: &str) -> String {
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

fn collect_used_names(head: &str, lines: &[(usize, String)]) -> HashSet<String> {
    let mut used = HashSet::new();
    for_each_local(head, |name| {
        used.insert(name.to_string());
    });
    for (_, raw) in lines {
        let text = line::text(raw).unwrap_or_default();
        for_each_local(text, |name| {
            used.insert(name.to_string());
        });
    }
    used
}

fn fresh_name(base: &str, used: &mut HashSet<String>) -> String {
    let mut cand = format!("{base}.ix");
    let mut n = 1usize;
    while !used.insert(cand.clone()) {
        cand = format!("{base}.ix{n}");
        n += 1;
    }
    cand
}

fn line_uses_local(raw: &str, target_name: &str) -> bool {
    let text = line::text(raw).unwrap_or_default();
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with("#dbg_") || trimmed.ends_with(':') {
        return false;
    }
    let rhs = match trimmed.split_once(" = ") {
        Some((lhs, rhs)) if lhs.starts_with('%') => rhs,
        _ => trimmed,
    };
    let mut found = false;
    for_each_local(rhs, |name| {
        if name == target_name {
            found = true;
        }
    });
    found
}

/// Rewrite signed constant-offset GEPs and `phi ptr` merges over constant
/// global tables into index arithmetic and index `phi`s.
pub(crate) fn rewrite(
    ir: &str,
    head: &str,
    lines: &[(usize, String)],
    target: Target,
) -> Result<Option<Numbered>, (usize, String)> {
    let idx_ty = target.index();
    let mut used = collect_used_names(head, lines);
    let mut ptrs: HashMap<String, TablePtr> = HashMap::new();
    let mut base_lines: HashMap<String, usize> = HashMap::new();
    let mut cand_offsets: Vec<OffsetCand> = Vec::new();
    let mut cand_phis: Vec<PhiCand> = Vec::new();

    for (pos, &(line_no, ref raw)) in lines.iter().enumerate() {
        let s = line::text(raw).unwrap_or_default();
        let s = s.trim();
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            continue;
        };
        let Some(name) = clean_local(lhs).map(str::to_string) else {
            continue;
        };
        let (op, rest) = rhs.trim().split_once(' ').unwrap_or((rhs.trim(), ""));
        if op == "getelementptr"
            && let Some((has_flags, stride, base, idx)) = parse_gep(rest, target)
        {
            if let Some(g) = base.strip_prefix('@').map(|g| g.trim_matches('"'))
                && matches!(stride, 1 | 2 | 4)
                && let Some(ix) = clean_local(idx)
                && let Ok(bs) = crate::table::bytes(ir, g)
                && !bs.is_empty()
                && bs.len().is_multiple_of(stride as usize)
            {
                ptrs.insert(
                    name.clone(),
                    TablePtr {
                        global: g.to_string(),
                        stride,
                        idx: ix.to_string(),
                        flagged: has_flags,
                    },
                );
                base_lines.insert(name, pos);
            } else if let Some(base_local) = clean_local(base)
                && let Ok(k) = idx.parse::<i64>()
            {
                cand_offsets.push((
                    pos,
                    line_no,
                    name,
                    has_flags,
                    stride,
                    base_local.to_string(),
                    k,
                ));
            }
        } else if op == "phi"
            && let Some(arms) = parse_phi_ptr(rest)
        {
            cand_phis.push((pos, line_no, name, arms));
        }
    }

    if ptrs.is_empty() || (cand_phis.is_empty() && cand_offsets.iter().all(|c| c.6 >= 0)) {
        return Ok(None);
    }

    let mut offsets: HashMap<usize, OffsetRewrite> = HashMap::new();
    let mut phis: HashMap<usize, PhiRewrite> = HashMap::new();
    let mut has_neg_offset = false;
    let mut changed = true;

    while changed {
        changed = false;
        for &(pos, line_no, ref name, has_flags, step, ref base_local, k) in &cand_offsets {
            if offsets.contains_key(&pos) {
                continue;
            }
            let Some(base) = ptrs.get(base_local).cloned() else {
                continue;
            };
            if k < 0 {
                if has_flags || base.flagged {
                    return Err((
                        line_no,
                        format!("negative offset on inbounds/nuw table pointer `%{name}`"),
                    ));
                }
                has_neg_offset = true;
            }
            let Some(byte_delta) = i64::from(step).checked_mul(k) else {
                if k < 0 {
                    return Err((
                        line_no,
                        format!("table pointer offset overflow on `%{name}`"),
                    ));
                }
                continue;
            };
            if byte_delta % i64::from(base.stride) != 0 {
                if k < 0 {
                    return Err((
                        line_no,
                        format!(
                            "misaligned constant byte offset {byte_delta} on table `@{}` pointer `%{name}`",
                            base.global
                        ),
                    ));
                }
                continue;
            }
            let delta = byte_delta / i64::from(base.stride);
            if delta.abs() >= (1i64 << 30) {
                if k < 0 {
                    return Err((
                        line_no,
                        format!("table pointer element offset {delta} out of range on `%{name}`"),
                    ));
                }
                continue;
            }
            let new_idx = if delta == 0 {
                base.idx.clone()
            } else {
                fresh_name(name, &mut used)
            };
            let tp = TablePtr {
                global: base.global,
                stride: base.stride,
                idx: new_idx,
                flagged: has_flags || base.flagged,
            };
            ptrs.insert(name.clone(), tp.clone());
            offsets.insert(
                pos,
                OffsetRewrite {
                    name: name.clone(),
                    base_ptr: base_local.clone(),
                    base_idx: base.idx,
                    delta,
                    tp,
                },
            );
            changed = true;
        }
        for &(pos, line_no, ref name, ref arms) in &cand_phis {
            if phis.contains_key(&pos)
                || !arms
                    .iter()
                    .all(|(v, _)| clean_local(v).is_some_and(|n| ptrs.contains_key(n)))
            {
                continue;
            }
            let mut info: Option<(&str, u32)> = None;
            let mut idx_arms = Vec::with_capacity(arms.len());
            let mut consumed_ptrs = Vec::with_capacity(arms.len());
            for (v, pred) in arms {
                let arm_name = clean_local(v).unwrap_or_default();
                let tp = &ptrs[arm_name];
                match info {
                    None => info = Some((tp.global.as_str(), tp.stride)),
                    Some((g, s)) if g != tp.global || s != tp.stride => {
                        return Err((
                            line_no,
                            format!(
                                "table pointer `phi` `%{name}` joins distinct tables or strides"
                            ),
                        ));
                    }
                    _ => {}
                }
                idx_arms.push((tp.idx.clone(), pred.clone()));
                consumed_ptrs.push(arm_name.to_string());
            }
            let (g, stride) = info.expect("non-empty phi arms");
            let tp = TablePtr {
                global: g.to_string(),
                stride,
                idx: fresh_name(name, &mut used),
                flagged: false,
            };
            ptrs.insert(name.clone(), tp.clone());
            phis.insert(
                pos,
                PhiRewrite {
                    name: name.clone(),
                    tp,
                    arms: idx_arms,
                    consumed_ptrs,
                },
            );
            changed = true;
        }
    }

    for &(pos, line_no, ref name, ref arms) in &cand_phis {
        if phis.contains_key(&pos) {
            continue;
        }
        if arms
            .iter()
            .any(|(v, _)| clean_local(v).is_some_and(|n| ptrs.contains_key(n)))
        {
            return Err((
                line_no,
                format!("table pointer `phi` `%{name}` has non-table or cyclic operand"),
            ));
        }
    }

    if !has_neg_offset && phis.is_empty() {
        return Ok(None);
    }

    let mut rewritten_positions: HashSet<usize> = offsets.keys().copied().collect();
    rewritten_positions.extend(phis.keys().copied());

    let mut consumed_by_rewrite: HashSet<String> = HashSet::new();
    for o in offsets.values() {
        consumed_by_rewrite.insert(o.base_ptr.clone());
    }
    for p in phis.values() {
        consumed_by_rewrite.extend(p.consumed_ptrs.iter().cloned());
    }

    let has_other_use = |name: &str| -> bool {
        lines.iter().enumerate().any(|(pos, (_, raw))| {
            !rewritten_positions.contains(&pos) && line_uses_local(raw, name)
        })
    };

    let mut drop_base_pos: HashSet<usize> = HashSet::new();
    for (name, &pos) in &base_lines {
        if consumed_by_rewrite.contains(name) && !has_other_use(name) {
            drop_base_pos.insert(pos);
        }
    }

    let mut out = Vec::with_capacity(lines.len() + phis.len() * 2 + offsets.len());
    let mut pending_phi_geps: Vec<(usize, String)> = Vec::new();

    for (pos, &(line_no, ref raw)) in lines.iter().enumerate() {
        let s = line::text(raw).unwrap_or_default();
        let trimmed = s.trim();
        let is_phi_line = trimmed
            .split_once(" = ")
            .is_some_and(|(_, rhs)| rhs.trim_start().starts_with("phi "));
        if !pending_phi_geps.is_empty() && !is_phi_line {
            out.append(&mut pending_phi_geps);
        }

        if drop_base_pos.contains(&pos) {
            continue;
        }
        if let Some(o) = offsets.get(&pos) {
            if o.delta < 0 {
                out.push((
                    line_no,
                    format!(
                        "  {} = sub {idx_ty} {}, {}",
                        fmt_local(&o.tp.idx),
                        fmt_local(&o.base_idx),
                        -o.delta
                    ),
                ));
            } else if o.delta > 0 {
                out.push((
                    line_no,
                    format!(
                        "  {} = add {idx_ty} {}, {}",
                        fmt_local(&o.tp.idx),
                        fmt_local(&o.base_idx),
                        o.delta
                    ),
                ));
            }
            if has_other_use(&o.name) {
                let ty = gep_ty(o.tp.stride);
                out.push((
                    line_no,
                    format!(
                        "  {} = getelementptr {ty}, ptr @{}, {idx_ty} {}",
                        fmt_local(&o.name),
                        o.tp.global,
                        fmt_local(&o.tp.idx)
                    ),
                ));
            }
            continue;
        }
        if let Some(p) = phis.get(&pos) {
            let arms_text: Vec<String> = p
                .arms
                .iter()
                .map(|(ix, pred)| format!("[ {}, {} ]", fmt_local(ix), fmt_local(pred)))
                .collect();
            out.push((
                line_no,
                format!(
                    "  {} = phi {idx_ty} {}",
                    fmt_local(&p.tp.idx),
                    arms_text.join(", ")
                ),
            ));
            let ty = gep_ty(p.tp.stride);
            pending_phi_geps.push((
                line_no,
                format!(
                    "  {} = getelementptr {ty}, ptr @{}, {idx_ty} {}",
                    fmt_local(&p.name),
                    p.tp.global,
                    fmt_local(&p.tp.idx)
                ),
            ));
            continue;
        }
        out.push((line_no, raw.clone()));
    }
    if !pending_phi_geps.is_empty() {
        out.append(&mut pending_phi_geps);
    }

    Ok(Some(out))
}
