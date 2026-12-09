//! Independent checker reading of struct-embedded read-only 1-byte field
//! slices (`load ptr` + sibling `i32` length word on a `readonly` struct
//! parameter, #1458).
//!
//! Written apart from `recant_lift::slice_field` (zero shared code): parses
//! caller `<param>@<ptr_off>:<len_off>` declarations, checks every soundness
//! invariant on the gated token/line stream, and binds virtual read-only
//! 1-byte slice arrays in [`crate::llvm_mem::Reader`].

use crate::llvm_ir::split_top;
use crate::llvm_mem::Reader;
use crate::llvm_slice::Slice;
use crate::llvm_slice_field_guard::{
    Cmp, bare_local, block_panics, collect_blocks, gep_body, ptr_operand, read_icmp,
    verify_uses_and_guards,
};
use crate::llvm_slice_field_wide::{WideState, analyze_wide};
use crate::llvm_slice_field_wide_guard::{classify_wide, non_panic_graph, path_exists};
use crate::llvm_target::Target;
use std::collections::{BTreeMap, BTreeSet};

struct FieldDecl<'a> {
    key: &'a str,
    param: &'a str,
    arr_idx: usize,
    ptr_off: u32,
    len_off: u32,
    capacity: u32,
    ptr_loads: Vec<(usize, String)>,
    len_val: Option<String>,
}

fn decimal_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse::<u32>().ok()
}

fn split_field_key(key: &str) -> Option<(&str, u32, u32)> {
    let (param, tail) = key.split_once('@')?;
    if param.is_empty()
        || param.contains(':')
        || param.contains(char::is_whitespace)
        || tail.contains('@')
    {
        return None;
    }
    let (p_tok, l_tok) = tail.split_once(':')?;
    if l_tok.contains(':') {
        return None;
    }
    Some((param, decimal_u32(p_tok)?, decimal_u32(l_tok)?))
}

fn alignment_of(parts: &[&str]) -> Option<u32> {
    parts
        .get(2)?
        .trim()
        .strip_prefix("align ")?
        .trim()
        .parse::<u32>()
        .ok()
}

fn const_gep_offset(tail: &str) -> Option<(&str, u32)> {
    let ps = split_top(gep_body(tail));
    let [ty, base, idx] = ps.as_slice() else {
        return None;
    };
    let stride = match ty.trim() {
        "i8" => 1u32,
        other => other
            .strip_prefix('[')
            .and_then(|x| x.strip_suffix(" x i8]"))
            .and_then(|n| n.trim().parse::<u32>().ok())?,
    };
    let b = ptr_operand(base)?;
    let n = idx
        .trim()
        .strip_prefix("i32 ")?
        .trim()
        .parse::<u32>()
        .ok()?;
    Some((b, stride.checked_mul(n)?))
}

impl Reader<'_> {
    /// Handle `load ptr` inside [`Reader::line`]: accepted only when pre-bound
    /// by [`analyze`].
    pub(super) fn check_field_ptr_load(&self, name: Option<&str>) -> Result<bool, String> {
        let n = name.ok_or("a load of no value")?;
        if self.field_ptr_loads.iter().any(|p| p == n) {
            Ok(true)
        } else {
            Err("undeclared pointer load (`load ptr`)".to_string())
        }
    }
}

/// Independently analyze and validate struct-embedded read-only field slices
/// (1-byte `i8` and 8-byte `2 x i32`) on `lines`, binding virtual slice arrays
/// and loaded pointers in `mem` and returning wide field-slice lowering state.
pub(crate) fn analyze<'a>(
    target: Target,
    noreturn: &[String],
    lines: &[(usize, String)],
    opts: &[(&'a str, u32)],
    mem: &mut Reader<'a>,
) -> Result<WideState, String> {
    let mut cleaned: Vec<(usize, &str)> = Vec::with_capacity(lines.len());
    for (ln, raw) in lines {
        let txt = crate::llvm_tail::text(raw).map_err(|e| format!("line {ln}: {e}"))?;
        cleaned.push((*ln, txt));
    }
    let field_opts: Vec<(&'a str, u32)> = opts
        .iter()
        .copied()
        .filter(|(k, _)| k.contains('@'))
        .collect();
    if field_opts.is_empty() {
        for &(ln, raw) in &cleaned {
            let s = raw.trim();
            if let Some((_, rhs)) = s.split_once(" = ")
                && rhs.starts_with("load ptr,")
            {
                return Err(format!(
                    "line {ln}: undeclared pointer load (`load ptr`): declare a read-only struct field slice `<param>@<ptr_off>:<len_off>`"
                ));
            }
        }
        return Ok(WideState::default());
    }
    if target.bits() != 32 {
        return Err("struct field slices require a 32-bit target (RV32IM)".to_string());
    }
    let mut seen_keys: BTreeSet<&str> = BTreeSet::new();
    let mut seen_regions: BTreeSet<&str> = BTreeSet::new();
    let mut decls: Vec<FieldDecl<'a>> = Vec::new();
    for (key, cap) in field_opts {
        let Some((param, ptr_off, len_off)) = split_field_key(key) else {
            return Err(format!(
                "malformed field-slice option `{key}` (expected `<param>@<ptr_off>:<len_off>`)"
            ));
        };
        if !seen_keys.insert(key) {
            return Err(format!("duplicate field-slice capacity for `%{key}`"));
        }
        if !seen_regions.insert(param) {
            return Err(format!(
                "multiple field-slice declarations for region `%{param}`"
            ));
        }
        if cap == 0 {
            return Err(format!(
                "field-slice capacity 0 for `%{key}`: capacity must be at least 1"
            ));
        }
        let Some(arr_idx) = mem
            .arrays
            .iter()
            .position(|a| a.0 == param)
            .filter(|&i| !mem.is_slice(i))
        else {
            return Err(format!(
                "field-slice region `%{param}` is not a fixed-size `noalias` `dereferenceable` pointer parameter"
            ));
        };
        if !mem.readonly_arrays.contains(&arr_idx) {
            return Err(format!("field-slice region `%{param}` is not `readonly`"));
        }
        let bytes = mem.arrays[arr_idx].1;
        if !ptr_off.is_multiple_of(4) || ptr_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(format!(
                "field-slice pointer offset {ptr_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
            ));
        }
        if !len_off.is_multiple_of(4) || len_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(format!(
                "field-slice length offset {len_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
            ));
        }
        if ptr_off < len_off + 4 && len_off < ptr_off + 4 {
            return Err(format!(
                "overlapping field-slice pointer offset {ptr_off} and length offset {len_off} in `%{param}`"
            ));
        }
        decls.push(FieldDecl {
            key,
            param,
            arr_idx,
            ptr_off,
            len_off,
            capacity: cap,
            ptr_loads: Vec::new(),
            len_val: None,
        });
    }
    for &(ln, raw) in &cleaned {
        if raw.trim().starts_with("store ") {
            return Err(format!(
                "line {ln}: a `store` in a function with a read-only field slice"
            ));
        }
    }
    let blocks = collect_blocks(&cleaned);
    let panics: BTreeSet<usize> = blocks
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, b)| block_panics(b, noreturn))
        .map(|(i, _)| i)
        .collect();
    let mut struct_ptrs: BTreeMap<String, (usize, u32)> =
        mem.ptrs.iter().map(|(k, v)| (k.clone(), *v)).collect();
    loop {
        let count = struct_ptrs.len();
        for blk in &blocks {
            for &(_, s) in &blk.body {
                if let Some((lhs, rhs)) = s.split_once(" = ")
                    && let Some(def) = bare_local(lhs)
                    && !struct_ptrs.contains_key(def)
                    && let Some(tail) = rhs.strip_prefix("getelementptr ")
                    && let Some((base, delta)) = const_gep_offset(tail)
                    && let Some(&(arr, off)) = struct_ptrs.get(base)
                    && let Some(next) = off.checked_add(delta)
                {
                    struct_ptrs.insert(def.to_string(), (arr, next));
                }
            }
        }
        if struct_ptrs.len() == count {
            break;
        }
    }
    for blk in &blocks {
        for &(ln, s) in &blk.body {
            if let Some((lhs, rhs)) = s.split_once(" = ")
                && let Some(def) = bare_local(lhs)
                && !struct_ptrs.contains_key(def)
                && let Some(tail) = rhs.strip_prefix("getelementptr ")
                && let [_, base, ..] = split_top(gep_body(tail)).as_slice()
                && let Some((arr, _)) = ptr_operand(base).and_then(|b| struct_ptrs.get(b).copied())
                && decls.iter().any(|d| d.arr_idx == arr)
            {
                return Err(format!(
                    "line {ln}: run-time `getelementptr` `%{def}` on field-slice struct region `%{}`",
                    mem.arrays[arr].0
                ));
            }
        }
    }
    let mut cmps: BTreeMap<String, Cmp<'_>> = BTreeMap::new();
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, s) in &blk.body {
            let Some((lhs, rhs)) = s.split_once(" = ") else {
                continue;
            };
            let Some(def) = bare_local(lhs) else {
                continue;
            };
            if let Some(c) = read_icmp(rhs) {
                cmps.insert(def.to_string(), c);
                continue;
            }
            let Some(tail) = rhs.strip_prefix("load ") else {
                continue;
            };
            let ps = split_top(tail);
            let [ty, src, ..] = ps.as_slice() else {
                continue;
            };
            let ty = ty.trim();
            if ty == "ptr" {
                if panics.contains(&bi) {
                    return Err(format!(
                        "line {ln}: `load ptr` `%{def}` inside a panic block"
                    ));
                }
                let Some((arr, off)) = ptr_operand(src).and_then(|q| struct_ptrs.get(q).copied())
                else {
                    return Err(format!(
                        "line {ln}: undeclared pointer load (`load ptr`) `%{def}`"
                    ));
                };
                let Some(d) = decls
                    .iter_mut()
                    .find(|d| d.arr_idx == arr && d.ptr_off == off)
                else {
                    return Err(format!(
                        "line {ln}: undeclared pointer load (`load ptr`) `%{def}` at byte {off} of `%{}`",
                        mem.arrays[arr].0
                    ));
                };
                if alignment_of(&ps).is_none_or(|a| a < 4) {
                    return Err(format!(
                        "line {ln}: misaligned field-slice pointer load `%{def}`"
                    ));
                }
                if let Some((_, prev)) = d.ptr_loads.iter().find(|(b, _)| *b == bi) {
                    return Err(format!(
                        "line {ln}: duplicate `load ptr` for field slice `%{}` (`%{def}` and `%{prev}`)",
                        d.key
                    ));
                }
                d.ptr_loads.push((bi, def.to_string()));
                continue;
            }
            if let Some((arr, off)) = ptr_operand(src).and_then(|q| struct_ptrs.get(q).copied())
                && let Some(d) = decls.iter_mut().find(|d| d.arr_idx == arr)
            {
                let width_bytes = match ty {
                    "i8" => 1u32,
                    "i16" => 2,
                    "i32" => 4,
                    "i64" => 8,
                    _ => 0,
                };
                if width_bytes > 0 && off < d.ptr_off + 4 && d.ptr_off < off + width_bytes {
                    return Err(format!(
                        "line {ln}: integer load `%{def}` overlaps field-slice pointer slot at byte {} of `%{}`",
                        d.ptr_off, d.param
                    ));
                }
                if off == d.len_off {
                    if panics.contains(&bi) {
                        return Err(format!(
                            "line {ln}: field-slice length load `%{def}` inside a panic block"
                        ));
                    }
                    if ty != "i32" || alignment_of(&ps).is_none_or(|a| a < 4) {
                        return Err(format!(
                            "line {ln}: field-slice length load `%{def}` at byte {} of `%{}` must be `i32` with `align 4`",
                            d.len_off, d.param
                        ));
                    }
                    if d.len_val.replace(def.to_string()).is_some() {
                        return Err(format!(
                            "line {ln}: duplicate length load for field slice `%{}`",
                            d.key
                        ));
                    }
                }
            }
        }
    }
    let (_, adj) = non_panic_graph(&blocks, &panics);
    let mut wide = WideState::default();
    for d in &decls {
        if d.ptr_loads.is_empty() {
            return Err(format!(
                "declared field-slice pointer `%{}` at byte {} of `%{}` is never loaded",
                d.key, d.ptr_off, d.param
            ));
        }
        let Some(len_ssa) = &d.len_val else {
            return Err(format!(
                "declared field-slice length `%{}` at byte {} of `%{}` is never loaded",
                d.key, d.len_off, d.param
            ));
        };
        for (i, (b1, n1)) in d.ptr_loads.iter().enumerate() {
            for (b2, n2) in d.ptr_loads.iter().skip(i + 1) {
                if *b1 == *b2 || path_exists(&adj, *b1, *b2) || path_exists(&adj, *b2, *b1) {
                    return Err(format!(
                        "duplicate `load ptr` for field slice `%{}` (`%{n2}` and `%{n1}`)",
                        d.key
                    ));
                }
            }
        }
        let virt = mem.arrays.len();
        if classify_wide(&blocks, &d.ptr_loads) {
            let bytes = analyze_wide(
                &blocks,
                &panics,
                &cmps,
                (d.key, d.len_off, d.capacity, len_ssa, virt),
                &d.ptr_loads,
                &mut wide,
            )?;
            mem.arrays.push((d.key.to_string(), bytes, Some(32), None));
            mem.slices.push(Slice {
                ptr: d.key.to_string(),
                len: len_ssa.clone(),
                capacity: d.capacity,
            });
            mem.spans
                .entry(d.arr_idx)
                .or_default()
                .push((d.ptr_off, 32));
            for (_, p) in &d.ptr_loads {
                mem.field_ptr_loads.push(p.clone());
            }
        } else {
            if d.ptr_loads.len() > 1 {
                return Err(format!(
                    "duplicate `load ptr` for field slice `%{}` (`%{}` and `%{}`)",
                    d.key, d.ptr_loads[1].1, d.ptr_loads[0].1
                ));
            }
            let ptr_ssa = &d.ptr_loads[0].1;
            verify_uses_and_guards(
                &blocks,
                &panics,
                &cmps,
                (d.key, d.len_off, ptr_ssa, len_ssa),
            )?;
            mem.arrays
                .push((d.key.to_string(), d.capacity, Some(8), None));
            mem.slices.push(Slice {
                ptr: d.key.to_string(),
                len: len_ssa.clone(),
                capacity: d.capacity,
            });
            mem.ptrs.insert(ptr_ssa.clone(), (virt, 0));
            mem.spans
                .entry(d.arr_idx)
                .or_default()
                .push((d.ptr_off, 32));
            mem.field_ptr_loads.push(ptr_ssa.clone());
        }
    }
    Ok(wide)
}
