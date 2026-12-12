//! Independent checker reading of struct-embedded field slices (`load ptr` +
//! sibling `i32` length word on a `readonly` struct parameter: 1-byte `i8`,
//! 8-byte `2 x i32`, and multi-field `i16` `[10 x i8]` RO / `[8 x i8]` RW,
//! #1458, #1488, #1825).
//!
//! Written apart from `recant_lift::slice_field` (zero shared code): parses
//! caller `<param>@<ptr_off>:<len_off>[:mut]` declarations, checks every
//! soundness invariant on the gated token/line stream, and binds virtual slice
//! arrays in [`crate::llvm_mem::Reader`].

use crate::llvm_ir::{Blk, Ins, Phi, split_top};
use crate::llvm_mem::Reader;
use crate::llvm_slice::Slice;
use crate::llvm_slice_field_alias::{check_isolation, parse_decls, parse_scope_lists};
use crate::llvm_slice_field_guard::{
    Cmp, bare_local, block_panics, collect_blocks, gep_body, ptr_operand, read_icmp,
    verify_uses_and_guards,
};
use crate::llvm_slice_field_i16::{I16State, analyze_i16};
use crate::llvm_slice_field_i16_clear::{
    ClearState, analyze_clear, classify_clear, clear_keys, is_memset_stmt, verify_memsets_owned,
};
use crate::llvm_slice_field_i16_guard::{classify_i16, verify_stores_owned};
use crate::llvm_slice_field_wide::{WideState, analyze_wide};
use crate::llvm_slice_field_wide_guard::{classify_wide, non_panic_graph, path_exists};
use crate::llvm_target::Target;
use std::collections::{BTreeMap, BTreeSet};

/// Combined lowering table for validated wide (`2 x i32`) and multi-field
/// `i16` struct-embedded field slices in `llvm_ir`.
#[derive(Debug, Default)]
pub(crate) struct FieldState {
    wide: WideState,
    i16s: I16State,
    clears: ClearState,
}

impl FieldState {
    pub(crate) fn line(
        &self,
        mem: &mut Reader<'_>,
        (line_no, name, op, tail): (usize, Option<&str>, &str, &str),
        (label, phis, insts, blocks): (&mut String, &mut Vec<Phi>, &mut Vec<Ins>, &mut Vec<Blk>),
    ) -> Result<bool, String> {
        if self.wide.line(mem, name, op, tail, (phis, insts))? {
            return Ok(true);
        }
        if self.i16s.line(mem, name, op, tail, insts)? {
            return Ok(true);
        }
        self.clears
            .line(mem, (line_no, name, op, tail), (label, phis, insts, blocks))
    }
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

    /// Record a validated run-time store into mutable field-slice array `a`.
    pub(super) fn record_slice_store(&mut self, a: usize, ty: &str) -> Result<u32, String> {
        if !self.mutable_slices.contains(&a) {
            return Err(format!("a store into slice `%{}`", self.arrays[a].0));
        }
        let w = self.access((a, 0), ty)?;
        self.indexed.push(a);
        if !self.written.contains(&a) {
            self.written.push(a);
        }
        Ok(w)
    }
}

/// Independently analyze and validate struct-embedded field slices (1-byte
/// `i8`, 8-byte `2 x i32`, and multi-field `i16` `[10 x i8]` RO / `[8 x i8]`
/// RW) on `lines`, binding virtual slice arrays and loaded pointers in `mem`.
pub(crate) fn analyze<'a>(
    target: Target,
    head: &str,
    noreturn: &[String],
    lines: &[(usize, String)],
    opts: &[(&'a str, u32)],
    mem: &mut Reader<'a>,
) -> Result<FieldState, String> {
    let mut cleaned: Vec<(usize, &str)> = Vec::with_capacity(lines.len());
    let mut raw_by_line: BTreeMap<usize, &str> = BTreeMap::new();
    for (ln, raw) in lines {
        let txt = crate::llvm_tail::text(raw).map_err(|e| format!("line {ln}: {e}"))?;
        cleaned.push((*ln, txt));
        raw_by_line.insert(*ln, raw.as_str());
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
        return Ok(FieldState::default());
    }
    if target.bits() != 32 {
        return Err("struct field slices require a 32-bit target (RV32IM)".to_string());
    }
    let mut decls = parse_decls(&field_opts, mem)?;
    let any_mutable = decls.iter().any(|d| d.mutable);
    if !any_mutable {
        for &(ln, raw) in &cleaned {
            let trimmed = raw.trim();
            if trimmed.starts_with("store ") {
                return Err(format!(
                    "line {ln}: a `store` in a function with a read-only field slice"
                ));
            }
            if is_memset_stmt(trimmed) {
                return Err(format!(
                    "line {ln}: an `llvm.memset` write in a function with a read-only field slice"
                ));
            }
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
                d.ptr_lines.push(ln);
                continue;
            }
            if let Some((arr, off)) = ptr_operand(src).and_then(|q| struct_ptrs.get(q).copied()) {
                let width_bytes = match ty {
                    "i8" => 1u32,
                    "i16" => 2,
                    "i32" => 4,
                    "i64" => 8,
                    _ => 0,
                };
                for d in decls.iter_mut().filter(|d| d.arr_idx == arr) {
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
                        d.len_blk = Some(bi);
                        d.len_line = Some(ln);
                    }
                }
            }
        }
    }
    for d in &decls {
        if d.ptr_loads.is_empty() {
            return Err(format!(
                "declared field-slice pointer `%{}` at byte {} of `%{}` is never loaded",
                d.key, d.ptr_off, d.param
            ));
        }
        if d.len_val.is_none() {
            return Err(format!(
                "declared field-slice length `%{}` at byte {} of `%{}` is never loaded",
                d.key, d.len_off, d.param
            ));
        }
    }
    let scope_lists = parse_scope_lists(mem.ir);
    let clears_set = clear_keys(&cleaned, &decls);
    let (other_scopes, own_scopes) = check_isolation(
        mem.ir,
        head,
        &raw_by_line,
        &scope_lists,
        &decls,
        &clears_set,
    )?;
    let (_, adj) = non_panic_graph(&blocks, &panics);
    let mut state = FieldState::default();
    let mut claimed_stores: BTreeSet<usize> = BTreeSet::new();
    let mut claimed_memsets: BTreeSet<usize> = BTreeSet::new();
    let empty_scopes: BTreeSet<u32> = BTreeSet::new();
    for d in &decls {
        let len_ssa = d.len_val.as_deref().expect("checked len_val");
        let len_blk = d.len_blk.expect("checked len_blk");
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
        if classify_clear(&blocks, &d.ptr_loads) {
            let own = own_scopes.get(d.key).unwrap_or(&empty_scopes);
            let others = other_scopes.get(d.key).unwrap_or(&empty_scopes);
            let bytes = analyze_clear(
                &blocks,
                &panics,
                &raw_by_line,
                &scope_lists,
                own,
                others,
                (
                    d.key, d.len_off, d.capacity, len_ssa, len_blk, virt, d.mutable,
                ),
                &d.ptr_loads,
                &mut state.clears,
                &mut claimed_memsets,
            )?;
            mem.arrays.push((d.key.to_string(), bytes, Some(16), None));
            if d.mutable {
                mem.mutable_slices.push(virt);
            }
            mem.slices.push(Slice {
                ptr: d.key.to_string(),
                len: len_ssa.to_string(),
                capacity: d.capacity,
            });
            mem.spans
                .entry(d.arr_idx)
                .or_default()
                .push((d.ptr_off, 32));
            for (_, p) in &d.ptr_loads {
                mem.field_ptr_loads.push(p.clone());
            }
        } else if let Some(stride) = classify_i16(&blocks, &d.ptr_loads, d.mutable) {
            let others = other_scopes.get(d.key).unwrap_or(&empty_scopes);
            let bytes = analyze_i16(
                &blocks,
                &panics,
                &cmps,
                &raw_by_line,
                &scope_lists,
                others,
                (
                    d.key, d.len_off, d.capacity, len_ssa, virt, stride, d.mutable,
                ),
                &d.ptr_loads,
                &mut state.i16s,
                &mut claimed_stores,
            )?;
            mem.arrays.push((d.key.to_string(), bytes, Some(16), None));
            if d.mutable {
                mem.mutable_slices.push(virt);
            }
            mem.slices.push(Slice {
                ptr: d.key.to_string(),
                len: len_ssa.to_string(),
                capacity: d.capacity,
            });
            mem.spans
                .entry(d.arr_idx)
                .or_default()
                .push((d.ptr_off, 32));
            for (_, p) in &d.ptr_loads {
                mem.field_ptr_loads.push(p.clone());
            }
        } else if classify_wide(&blocks, &d.ptr_loads) {
            let bytes = analyze_wide(
                &blocks,
                &panics,
                &cmps,
                (d.key, d.len_off, d.capacity, len_ssa, virt),
                &d.ptr_loads,
                &mut state.wide,
            )?;
            mem.arrays.push((d.key.to_string(), bytes, Some(32), None));
            mem.slices.push(Slice {
                ptr: d.key.to_string(),
                len: len_ssa.to_string(),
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
                len: len_ssa.to_string(),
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
    if any_mutable {
        verify_stores_owned(&cleaned, &claimed_stores)?;
        verify_memsets_owned(&cleaned, &claimed_memsets)?;
    }
    Ok(state)
}
