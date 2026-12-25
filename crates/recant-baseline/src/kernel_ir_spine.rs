//! Zero-input `!noundef` execution spine verifier for [`crate::kernel`].

use crate::kernel_harness::CheckedFields;
use std::collections::{HashMap, HashSet};

fn is_llvm_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$' | b'-')
}

fn contains_val(line: &str, val: &str) -> bool {
    let bytes = line.as_bytes();
    let vlen = val.len();
    let mut start = 0;
    while let Some(pos) = line[start..].find(val) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_llvm_ident_byte(bytes[abs - 1]);
        let after = abs + vlen;
        let after_ok = after == bytes.len() || !is_llvm_ident_byte(bytes[after]);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Strip an LLVM `; ...` comment (outside quotes) and trim whitespace.
fn strip_comment(raw: &str) -> &str {
    let mut in_quotes = false;
    for (i, b) in raw.bytes().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b';' if !in_quotes => return raw[..i].trim(),
            _ => {}
        }
    }
    raw.trim()
}

/// Split an LLVM function body into `(label, instructions)` basic blocks.
fn split_blocks<'a>(body: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut blocks: Vec<(String, Vec<&'a str>)> = Vec::new();
    for &raw in body {
        let clean = strip_comment(raw);
        if clean.is_empty() {
            continue;
        }
        let is_label = !raw.starts_with([' ', '\t']) && clean.ends_with(':');
        if is_label {
            let lbl = clean.trim_end_matches(':').trim().to_string();
            blocks.push((lbl, Vec::new()));
        } else {
            if blocks.is_empty() {
                blocks.push((String::new(), Vec::new()));
            }
            blocks.last_mut().unwrap().1.push(clean);
        }
    }
    blocks
}

fn parse_gep_stride(ty: &str) -> Option<usize> {
    let ty = ty.trim();
    match ty {
        "i8" => Some(1),
        "i16" => Some(2),
        "i32" => Some(4),
        "i64" => Some(8),
        _ => {
            let inner = ty.strip_prefix('[')?.strip_suffix(']')?;
            let (n, elem) = inner.split_once(" x ")?;
            n.trim()
                .parse::<usize>()
                .ok()?
                .checked_mul(parse_gep_stride(elem)?)
        }
    }
}

/// Pure, total LLVM value intrinsics that cannot trap, diverge, or access
/// memory through a parameter pointer.
fn is_pure_intrinsic_call(rhs: &str) -> bool {
    let rest = rhs.strip_prefix("tail ").unwrap_or(rhs);
    let Some(rest) = rest.strip_prefix("call ") else {
        return false;
    };
    let Some(at) = rest.find('@') else {
        return false;
    };
    let after_at = &rest[at + 1..];
    let Some(lp) = after_at.find('(') else {
        return false;
    };
    if rest[..at].contains('@') {
        return false;
    }
    let callee = &after_at[..lp];
    let Some(intr) = callee.strip_prefix("llvm.") else {
        return false;
    };
    const PURE: &[&str] = &[
        "smin.",
        "smax.",
        "umin.",
        "umax.",
        "abs.",
        "fshl.",
        "fshr.",
        "ctpop.",
        "ctlz.",
        "cttz.",
        "bswap.",
        "bitreverse.",
    ];
    PURE.iter().any(|p| intr.starts_with(p))
}

/// Non-memory, non-trapping, non-diverging SSA operations permitted along the
/// zero-input execution spine before checked loads.
fn is_total_non_mem_op(rhs: &str) -> bool {
    matches!(
        rhs.split_whitespace().next(),
        Some(
            "alloca"
                | "sext"
                | "zext"
                | "trunc"
                | "add"
                | "sub"
                | "mul"
                | "and"
                | "or"
                | "xor"
                | "shl"
                | "lshr"
                | "ashr"
                | "icmp"
                | "select"
                | "freeze"
        )
    ) || is_pure_intrinsic_call(rhs)
}

/// Parse an LLVM conditional branch `br i1 %c, label %t, label %f[, !prof ...]`.
fn parse_cond_br(line: &str) -> Option<(&str, &str, &str)> {
    let rest = line.strip_prefix("br i1 ")?;
    let mut parts = rest.split(',').map(str::trim);
    let cond = parts.next()?.split_whitespace().next()?;
    let t_lbl = parts
        .next()?
        .strip_prefix("label ")?
        .trim()
        .strip_prefix('%')?;
    let f_lbl = parts
        .next()?
        .strip_prefix("label ")?
        .trim()
        .strip_prefix('%')?;
    Some((cond, t_lbl, f_lbl))
}

/// Extract execution-ordered `(byte_offset, byte_width)` `!noundef` loads from
/// pointer parameter `param` along the unique zero-input execution spine of
/// `body`, or `None` if any pointer escapes, aliases a prior store, appears in
/// an unvisited block, follows a non-total/unproven branch, or has an
/// unguarded non-`!noundef` load.
pub(crate) fn checked_fields_for_ptr(
    fn_sym: &str,
    param_index: usize,
    is_mut: bool,
    rlib_sha256: Option<[u8; 32]>,
    param: &str,
    body: &[&str],
) -> Option<CheckedFields> {
    let blocks = split_blocks(body);
    if blocks.is_empty() {
        return None;
    }
    let block_idx: HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, (lbl, _))| (lbl.as_str(), i))
        .collect();

    let mut ptr_off: HashMap<String, usize> = HashMap::new();
    ptr_off.insert(param.to_string(), 0);
    let mentions_ptr =
        |s: &str, ptrs: &HashMap<String, usize>| ptrs.keys().any(|p| contains_val(s, p));

    let mut fields: Vec<(usize, u8)> = Vec::new();
    let mut noundef_vals: HashSet<String> = HashSet::new();
    let mut other_loads: Vec<String> = Vec::new();
    let mut zero_false: HashSet<String> = HashSet::new();
    let mut zero_true: HashSet<String> = HashSet::new();
    let mut visited: HashSet<usize> = HashSet::new();
    let mut stored = false;

    let mut cur = 0usize;
    loop {
        if !visited.insert(cur) {
            return None;
        }
        let mut next_block: Option<usize> = None;
        let mut returned = false;

        for &line in &blocks[cur].1 {
            if returned || next_block.is_some() {
                return None;
            }
            if let Some((lhs, rhs)) = line.split_once(" = ") {
                let lhs = lhs.trim();
                let rhs = rhs.trim();
                if let Some(gep_rest) = rhs.strip_prefix("getelementptr ") {
                    let mut rest = gep_rest.trim();
                    loop {
                        if let Some(r) = rest.strip_prefix("inbounds ") {
                            rest = r.trim_start();
                        } else if let Some(r) = rest.strip_prefix("nuw ") {
                            rest = r.trim_start();
                        } else if let Some(r) = rest.strip_prefix("nusw ") {
                            rest = r.trim_start();
                        } else {
                            break;
                        }
                    }
                    let Some((ty_part, after_ty)) = rest.split_once(", ptr ") else {
                        if mentions_ptr(rhs, &ptr_off) {
                            return None;
                        }
                        continue;
                    };
                    let parts: Vec<&str> = after_ty.split(',').map(str::trim).collect();
                    let base = parts
                        .first()
                        .and_then(|t| t.split_whitespace().next())
                        .unwrap_or("");
                    if let Some(&base_off) = ptr_off.get(base) {
                        let stride = parse_gep_stride(ty_part)?;
                        let idx_part = match parts.as_slice() {
                            [_, idx] => *idx,
                            _ => return None,
                        };
                        let idx_tok = idx_part.split_whitespace().last()?;
                        let off = idx_tok
                            .parse::<usize>()
                            .ok()?
                            .checked_mul(stride)?
                            .checked_add(base_off)?;
                        ptr_off.insert(lhs.to_string(), off);
                    } else if mentions_ptr(rhs, &ptr_off) {
                        return None;
                    }
                } else if let Some(load_rest) = rhs.strip_prefix("load ") {
                    let Some((ty_tok, after_ty)) = load_rest.split_once(", ptr ") else {
                        if mentions_ptr(rhs, &ptr_off) {
                            return None;
                        }
                        continue;
                    };
                    let ptr_tok = after_ty.split([',', ' ']).next().unwrap_or("").trim();
                    if let Some(&off) = ptr_off.get(ptr_tok) {
                        if stored {
                            return None;
                        }
                        let width: u8 = match ty_tok.trim() {
                            "i8" => 1,
                            "i16" => 2,
                            "i32" => 4,
                            "i64" => 8,
                            _ => return None,
                        };
                        if line.contains("!noundef") {
                            if !fields.contains(&(off, width)) {
                                fields.push((off, width));
                            }
                            noundef_vals.insert(lhs.to_string());
                        } else {
                            other_loads.push(lhs.to_string());
                        }
                    } else if mentions_ptr(rhs, &ptr_off) {
                        return None;
                    }
                } else {
                    if mentions_ptr(rhs, &ptr_off) || !is_total_non_mem_op(rhs) {
                        return None;
                    }
                    if let Some(trunc_rest) = rhs.strip_prefix("trunc ") {
                        if let Some((before_to, to_ty)) = trunc_rest.split_once(" to ")
                            && to_ty.trim() == "i1"
                        {
                            let src = before_to.split_whitespace().last().unwrap_or("");
                            if noundef_vals.contains(src) {
                                zero_false.insert(lhs.to_string());
                            }
                        }
                    } else if let Some(icmp_rest) = rhs.strip_prefix("icmp ") {
                        let icmp_rest = icmp_rest.strip_prefix("samesign ").unwrap_or(icmp_rest);
                        let toks: Vec<&str> = icmp_rest
                            .split([',', ' '])
                            .filter(|t| !t.is_empty())
                            .collect();
                        if toks.len() >= 4 {
                            let (pred, a_tok, b_tok) = (toks[0], toks[2], toks[3]);
                            let is_zero_val = |t: &str| t == "0" || noundef_vals.contains(t);
                            if is_zero_val(a_tok) && is_zero_val(b_tok) {
                                match pred {
                                    "ne" | "sgt" | "slt" | "ugt" | "ult" => {
                                        zero_false.insert(lhs.to_string());
                                    }
                                    "eq" | "sge" | "sle" | "uge" | "ule" => {
                                        zero_true.insert(lhs.to_string());
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            } else if let Some(store_rest) = line.strip_prefix("store ") {
                let (val_part, dst_part) = store_rest.split_once(", ptr ")?;
                if mentions_ptr(val_part, &ptr_off) {
                    return None;
                }
                let dst_rest = dst_part.split_once(',').map_or("", |(_, tail)| tail);
                if mentions_ptr(dst_rest, &ptr_off) {
                    return None;
                }
                stored = true;
            } else if line == "ret" || line.starts_with("ret ") {
                if mentions_ptr(line, &ptr_off) {
                    return None;
                }
                returned = true;
            } else if let Some(lbl) = line.strip_prefix("br label %") {
                let target = lbl.split([',', ' ']).next().unwrap_or("");
                next_block = Some(*block_idx.get(target)?);
            } else if let Some((cond, t_lbl, f_lbl)) = parse_cond_br(line) {
                if mentions_ptr(line, &ptr_off) {
                    return None;
                }
                if zero_false.contains(cond) {
                    next_block = Some(*block_idx.get(f_lbl)?);
                } else if zero_true.contains(cond) {
                    next_block = Some(*block_idx.get(t_lbl)?);
                } else {
                    return None;
                }
            } else {
                return None;
            }
        }

        if returned {
            break;
        }
        cur = next_block?;
    }

    if fields.is_empty() {
        return None;
    }

    for (i, (_, insts)) in blocks.iter().enumerate() {
        if visited.contains(&i) {
            continue;
        }
        for &line in insts {
            if mentions_ptr(line, &ptr_off) {
                return None;
            }
        }
    }

    for val in &other_loads {
        for (_, insts) in &blocks {
            for &line in insts {
                if let Some((lhs, _)) = line.split_once(" = ")
                    && lhs.trim() == val
                {
                    continue;
                }
                if !contains_val(line, val) {
                    continue;
                }
                let (_, rhs) = line.split_once(" = ")?;
                let sel = rhs.trim().strip_prefix("select i1 ")?;
                let parts: Vec<&str> = sel.split(',').map(str::trim).collect();
                if parts.len() < 3 {
                    return None;
                }
                let cond = parts[0].split_whitespace().next().unwrap_or("");
                let true_val = parts[1].split_whitespace().last().unwrap_or("");
                let false_val = parts[2].split_whitespace().last().unwrap_or("");
                let dead_true = zero_false.contains(cond) && true_val == val && false_val != val;
                let dead_false = zero_true.contains(cond) && false_val == val && true_val != val;
                if !dead_true && !dead_false {
                    return None;
                }
            }
        }
    }

    Some(CheckedFields::new(
        fn_sym.to_string(),
        param_index,
        is_mut,
        rlib_sha256,
        fields,
    ))
}
