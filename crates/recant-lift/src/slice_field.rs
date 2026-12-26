//! Struct-embedded read-only 1-byte field slices (`load ptr` + sibling `i32`
//! length word on a `readonly` struct parameter, #1458).
//!
//! Caller declaration syntax in `slices: &[(&str, u32)]`:
//! `("<param>@<ptr_off>:<len_off>", capacity)` on RV32IM (32-bit target).
//!
//! Each declared field slice binds the unique `load ptr` at `%<param> + P` as
//! a virtual read-only 1-byte slice array placed disjoint from `%<param>`,
//! paired with the unique `load i32` length word at `%<param> + L`, stating
//! `Slice { ptr: "<param>@<P>:<L>", len: <len_ssa>, capacity }`.

use crate::error::Error;
use crate::llvm::Block;
use crate::memory::Reading;
use crate::parse::{Open, Reader, parts};
use crate::slice_field_alias::{Decl, check_isolation, parse_decls, parse_scope_lists};
use crate::slice_field_guard::{
    check_uses_and_guards, is_panic_block, parse_icmp, ptr_local, split_blocks, strip_gep_flags,
};
use crate::slice_field_i16::{I16State, analyze_i16};
use crate::slice_field_i16_clear::{
    ClearState, analyze_clear, classify_clear, clear_keys, is_memset_call, verify_memsets_owned,
};
use crate::slice_field_i16_guard::{classify_i16, verify_stores_owned};
use crate::slice_field_wide::{State as WideState, analyze_wide};
use crate::slice_field_wide_guard::{build_non_panic_cfg, can_reach, is_wide};
use std::collections::{HashMap, HashSet};

/// Combined lowering state for validated wide (`2 x i32`) and multi-field
/// `i16` (`[10 x i8]` RO / `[8 x i8]` RO/RW) struct field slices.
#[derive(Debug, Default)]
pub(crate) struct FieldState {
    wide: WideState,
    i16s: I16State,
    clears: ClearState,
}

impl FieldState {
    pub(crate) fn owns_phi(&self, name: &str) -> bool {
        self.wide.phi_ptrs.contains_key(name)
    }

    pub(crate) fn line(
        &self,
        r: &Reader,
        mem: &mut Reading<'_>,
        line: usize,
        s: &str,
        b: &mut Open,
        blocks: &mut Vec<Block>,
    ) -> Result<bool, Error> {
        if self.wide.line(r, mem, line, s, b)? {
            return Ok(true);
        }
        if self.i16s.line(r, mem, line, s, b)? {
            return Ok(true);
        }
        self.clears.line(r, mem, line, s, b, blocks)
    }
}

fn register_slice(mem: &mut Reading<'_>, d: &Decl<'_>, len_ssa: &str, bytes: u32, width: u32) {
    let virt = mem.arrays.len();
    mem.arrays
        .push((d.key.to_string(), bytes, Some(width), None));
    if d.mutable {
        mem.writable_slices.push(virt);
    }
    mem.slices.push(crate::slice::Slice {
        ptr: d.key.to_string(),
        len: len_ssa.to_string(),
        capacity: d.cap,
    });
    mem.spans.entry(d.self_arr).or_default().push((d.p_off, 32));
    for (_, ptr_ssa) in &d.ptr_loads {
        mem.field_ptr_loads.push(ptr_ssa.clone());
    }
}

fn load_align(ps: &[&str]) -> Option<u32> {
    ps.get(2)?
        .trim()
        .strip_prefix("align ")?
        .trim()
        .parse::<u32>()
        .ok()
}

fn gep_const_step(rest: &str) -> Option<(&str, u32)> {
    let ps = parts(strip_gep_flags(rest));
    let [ty, base, idx] = ps.as_slice() else {
        return None;
    };
    let stride = match ty.trim() {
        "i8" => 1u32,
        t => t
            .strip_prefix('[')
            .and_then(|t| t.strip_suffix(" x i8]"))
            .and_then(|n| n.trim().parse::<u32>().ok())?,
    };
    let b = ptr_local(base)?;
    let k = idx
        .trim()
        .strip_prefix("i32 ")?
        .trim()
        .parse::<u32>()
        .ok()?;
    Some((b, stride.checked_mul(k)?))
}

/// Analyze and validate all struct-embedded field slices (1-byte `i8`, 8-byte
/// `2 x i32`, and multi-field `i16` RO/RW), registering virtual slice arrays
/// and loaded pointer bindings in `mem` and returning field-slice lowering
/// state.
pub(crate) fn analyze<'a>(
    r: &Reader,
    def_line: usize,
    def_text: &str,
    lines: &[(usize, String)],
    opts: &[(&'a str, u32)],
    mem: &mut Reading<'a>,
) -> Result<FieldState, Error> {
    let mut cleaned: Vec<(usize, &str)> = Vec::with_capacity(lines.len());
    let mut raw_by_line: HashMap<usize, &str> = HashMap::with_capacity(lines.len());
    for (ln, raw) in lines {
        let text = crate::line::text(raw).map_err(|e| r.unsupported(*ln, e))?;
        cleaned.push((*ln, text));
        raw_by_line.insert(*ln, raw.as_str());
    }
    let field_opts: Vec<(&'a str, u32)> = opts
        .iter()
        .copied()
        .filter(|(k, _)| k.contains('@'))
        .collect();
    if field_opts.is_empty() {
        for &(ln, raw) in &cleaned {
            let t = raw.trim();
            if let Some((_, rhs)) = t.split_once(" = ")
                && rhs.starts_with("load ptr,")
            {
                return Err(r.unsupported(
                    ln,
                    "undeclared pointer load (`load ptr`): declare a read-only struct field slice `<param>@<ptr_off>:<len_off>`".into(),
                ));
            }
        }
        return Ok(FieldState::default());
    }
    if r.target.index_bits() != 32 {
        return Err(r.unsupported(
            def_line,
            "struct field slices require a 32-bit target (RV32IM)".into(),
        ));
    }
    let mut decls = parse_decls(r, def_line, &field_opts, mem)?;
    let any_mutable = decls.iter().any(|d| d.mutable);
    if !any_mutable {
        for &(ln, raw) in &cleaned {
            let trimmed = raw.trim();
            if trimmed.starts_with("store ") {
                return Err(r.unsupported(
                    ln,
                    "a `store` in a function with a read-only field slice".into(),
                ));
            }
            if is_memset_call(trimmed) {
                return Err(r.unsupported(
                    ln,
                    "an `llvm.memset` write in a function with a read-only field slice".into(),
                ));
            }
        }
    }
    let blocks = split_blocks(&cleaned);
    let panic_set: HashSet<usize> = blocks
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, b)| is_panic_block(b, r.noreturn))
        .map(|(i, _)| i)
        .collect();
    let mut struct_ptrs: HashMap<String, (usize, u32)> = mem.ptrs.clone();
    loop {
        let before = struct_ptrs.len();
        for blk in &blocks {
            for &(_, t) in &blk.insts {
                if let Some((lhs, rhs)) = t.split_once(" = ")
                    && let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"'))
                    && !struct_ptrs.contains_key(name)
                    && let Some(rest) = rhs.strip_prefix("getelementptr ")
                    && let Some((base, step)) = gep_const_step(rest)
                    && let Some(&(arr, off)) = struct_ptrs.get(base)
                    && let Some(next) = off.checked_add(step)
                {
                    struct_ptrs.insert(name.to_string(), (arr, next));
                }
            }
        }
        if struct_ptrs.len() == before {
            break;
        }
    }
    for blk in &blocks {
        for &(ln, t) in &blk.insts {
            if let Some((lhs, rhs)) = t.split_once(" = ")
                && let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"'))
                && !struct_ptrs.contains_key(name)
                && let Some(rest) = rhs.strip_prefix("getelementptr ")
                && let [_, base, ..] = parts(strip_gep_flags(rest)).as_slice()
                && let Some((arr, _)) = ptr_local(base).and_then(|b| struct_ptrs.get(b).copied())
                && decls.iter().any(|d| d.self_arr == arr)
            {
                return Err(r.unsupported(
                    ln,
                    format!(
                        "run-time `getelementptr` `%{name}` on field-slice struct region `%{}`",
                        mem.arrays[arr].0
                    ),
                ));
            }
        }
    }
    let mut icmps: HashMap<String, (&str, &str, &str, &str)> = HashMap::new();
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, t) in &blk.insts {
            let Some((lhs, rhs)) = t.split_once(" = ") else {
                continue;
            };
            let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"')) else {
                continue;
            };
            if let Some(cmp) = parse_icmp(rhs) {
                icmps.insert(name.to_string(), cmp);
                continue;
            }
            let Some(rest) = rhs.strip_prefix("load ") else {
                continue;
            };
            let ps = parts(rest);
            let [ty, src, ..] = ps.as_slice() else {
                continue;
            };
            let ty = ty.trim();
            if ty == "ptr" {
                if panic_set.contains(&bi) {
                    return Err(
                        r.unsupported(ln, format!("`load ptr` `%{name}` inside a panic block"))
                    );
                }
                let Some((arr, off)) = ptr_local(src).and_then(|q| struct_ptrs.get(q).copied())
                else {
                    return Err(r.unsupported(
                        ln,
                        format!("undeclared pointer load (`load ptr`) `%{name}`"),
                    ));
                };
                let Some(d) = decls
                    .iter_mut()
                    .find(|d| d.self_arr == arr && d.p_off == off)
                else {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "undeclared pointer load (`load ptr`) `%{name}` at byte {off} of `%{}`",
                            mem.arrays[arr].0
                        ),
                    ));
                };
                if load_align(&ps).is_none_or(|a| a < 4) {
                    return Err(r.unsupported(
                        ln,
                        format!("misaligned field-slice pointer load `%{name}`"),
                    ));
                }
                if let Some((_, prev)) = d.ptr_loads.iter().find(|(b, _)| *b == bi) {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "duplicate `load ptr` for field slice `%{}` (`%{name}` and `%{prev}`)",
                            d.key
                        ),
                    ));
                }
                d.ptr_loads.push((bi, name.to_string()));
                d.ptr_lines.push(ln);
                continue;
            }
            if let Some((arr, off)) = ptr_local(src).and_then(|q| struct_ptrs.get(q).copied()) {
                let size = match ty {
                    "i8" => 1u32,
                    "i16" => 2,
                    "i32" => 4,
                    "i64" => 8,
                    _ => 0,
                };
                for d in decls.iter_mut().filter(|d| d.self_arr == arr) {
                    if size > 0 && off < d.p_off + 4 && d.p_off < off + size {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "integer load `%{name}` overlaps field-slice pointer slot at byte {} of `%{}`",
                                d.p_off, d.param
                            ),
                        ));
                    }
                    if off == d.l_off {
                        if panic_set.contains(&bi) {
                            return Err(r.unsupported(
                                ln,
                                format!("field-slice length load `%{name}` inside a panic block"),
                            ));
                        }
                        if ty != "i32" || load_align(&ps).is_none_or(|a| a < 4) {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "field-slice length load `%{name}` at byte {} of `%{}` must be `i32` with `align 4`",
                                    d.l_off, d.param
                                ),
                            ));
                        }
                        if d.len_ssa.replace(name.to_string()).is_some() {
                            return Err(r.unsupported(
                                ln,
                                format!("duplicate length load for field slice `%{}`", d.key),
                            ));
                        }
                        d.len_blk = Some(bi);
                        d.len_line = Some(ln);
                    }
                }
            }
        }
    }
    let (_, succs) = build_non_panic_cfg(&blocks, &panic_set);
    for d in &decls {
        if d.ptr_loads.is_empty() {
            return Err(r.unsupported(
                def_line,
                format!(
                    "declared field-slice pointer `%{}` at byte {} of `%{}` is never loaded",
                    d.key, d.p_off, d.param
                ),
            ));
        }
        if d.len_ssa.is_none() {
            return Err(r.unsupported(
                def_line,
                format!(
                    "declared field-slice length `%{}` at byte {} of `%{}` is never loaded",
                    d.key, d.l_off, d.param
                ),
            ));
        }
        for (i, (b1, n1)) in d.ptr_loads.iter().enumerate() {
            for (b2, n2) in d.ptr_loads.iter().skip(i + 1) {
                if *b1 == *b2 || can_reach(&succs, *b1, *b2) || can_reach(&succs, *b2, *b1) {
                    return Err(r.unsupported(
                        def_line,
                        format!(
                            "duplicate `load ptr` for field slice `%{}` (`%{n2}` and `%{n1}`)",
                            d.key
                        ),
                    ));
                }
            }
        }
    }
    let scope_lists = parse_scope_lists(mem.ir);
    let clears_set = clear_keys(&cleaned, &decls);
    let (other_scopes, own_scopes) = check_isolation(
        r,
        (def_line, def_text),
        mem.ir,
        &raw_by_line,
        &scope_lists,
        &decls,
        &clears_set,
    )?;
    let mut state = FieldState::default();
    let empty_scopes = HashSet::new();
    for d in &decls {
        let len_ssa = d.len_ssa.as_deref().expect("checked");
        let len_blk = d.len_blk.expect("checked");
        let virt = mem.arrays.len();
        if classify_clear(&blocks, &d.ptr_loads) {
            let own = own_scopes.get(d.key).unwrap_or(&empty_scopes);
            let others = other_scopes.get(d.key).unwrap_or(&empty_scopes);
            let bytes = analyze_clear(
                r,
                def_line,
                &blocks,
                &panic_set,
                &raw_by_line,
                &scope_lists,
                own,
                others,
                (d.key, d.l_off, d.cap, d.mutable, len_ssa, len_blk, virt),
                &d.ptr_loads,
                &mut state.clears,
            )?;
            register_slice(mem, d, len_ssa, bytes, 16);
        } else if classify_i16(&blocks, &d.ptr_loads, d.mutable) {
            let others = other_scopes.get(d.key).unwrap_or(&empty_scopes);
            let bytes = analyze_i16(
                r,
                def_line,
                &blocks,
                &panic_set,
                &icmps,
                &raw_by_line,
                &scope_lists,
                others,
                (d.key, d.l_off, d.cap, d.mutable, len_ssa, len_blk, virt),
                &d.ptr_loads,
                &mut state.i16s,
            )?;
            register_slice(mem, d, len_ssa, bytes, 16);
        } else if is_wide(&blocks, &d.ptr_loads) {
            let bytes = analyze_wide(
                r,
                def_line,
                &blocks,
                &panic_set,
                &icmps,
                (d.key, d.l_off, d.cap, len_ssa, virt),
                &d.ptr_loads,
                &mut state.wide,
            )?;
            register_slice(mem, d, len_ssa, bytes, 32);
        } else {
            if d.ptr_loads.len() > 1 {
                return Err(r.unsupported(
                    def_line,
                    format!(
                        "duplicate `load ptr` for field slice `%{}` (`%{}` and `%{}`)",
                        d.key, d.ptr_loads[1].1, d.ptr_loads[0].1
                    ),
                ));
            }
            let ptr_ssa = &d.ptr_loads[0].1;
            check_uses_and_guards(
                r,
                &blocks,
                &panic_set,
                &icmps,
                (d.key, d.l_off, ptr_ssa, len_ssa),
            )?;
            register_slice(mem, d, len_ssa, d.cap, 8);
            mem.ptrs.insert(ptr_ssa.clone(), (virt, 0));
        }
    }
    if any_mutable {
        verify_stores_owned(r, &cleaned, &state.i16s)?;
        verify_memsets_owned(r, &cleaned, &state.clears)?;
    }
    Ok(state)
}
