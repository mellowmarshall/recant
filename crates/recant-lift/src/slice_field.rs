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
use crate::memory::Reading;
use crate::parse::{Reader, parts};
use crate::slice_field_guard::{
    check_uses_and_guards, is_panic_block, parse_icmp, ptr_local, split_blocks, strip_gep_flags,
};
use crate::slice_field_wide::{State as WideState, analyze_wide};
use crate::slice_field_wide_guard::{build_non_panic_cfg, can_reach, is_wide};
use std::collections::{HashMap, HashSet};

struct Decl<'a> {
    key: &'a str,
    param: &'a str,
    self_arr: usize,
    p_off: u32,
    l_off: u32,
    cap: u32,
    ptr_loads: Vec<(usize, String)>,
    len_ssa: Option<String>,
}

fn canon_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse::<u32>().ok()
}

fn parse_spec(key: &str) -> Option<(&str, u32, u32)> {
    let (param, rest) = key.split_once('@')?;
    if param.is_empty()
        || param.contains(':')
        || param.contains(char::is_whitespace)
        || rest.contains('@')
    {
        return None;
    }
    let (p_s, l_s) = rest.split_once(':')?;
    if l_s.contains(':') {
        return None;
    }
    Some((param, canon_u32(p_s)?, canon_u32(l_s)?))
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

/// Analyze and validate all struct-embedded read-only field slices (1-byte `i8`
/// and 8-byte `2 x i32`), registering their virtual slice arrays and loaded
/// pointer bindings in `mem` and returning wide field-slice lowering state.
pub(crate) fn analyze<'a>(
    r: &Reader,
    def_line: usize,
    lines: &[(usize, String)],
    opts: &[(&'a str, u32)],
    mem: &mut Reading<'a>,
) -> Result<WideState, Error> {
    let mut cleaned: Vec<(usize, &str)> = Vec::with_capacity(lines.len());
    for (ln, raw) in lines {
        let text = crate::line::text(raw).map_err(|e| r.unsupported(*ln, e))?;
        cleaned.push((*ln, text));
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
        return Ok(WideState::default());
    }
    if r.target.index_bits() != 32 {
        return Err(r.unsupported(
            def_line,
            "struct field slices require a 32-bit target (RV32IM)".into(),
        ));
    }
    let mut seen_keys: HashSet<&str> = HashSet::new();
    let mut seen_params: HashSet<&str> = HashSet::new();
    let mut decls: Vec<Decl<'a>> = Vec::new();
    for (key, cap) in field_opts {
        let Some((param, p_off, l_off)) = parse_spec(key) else {
            return Err(r.unsupported(
                def_line,
                format!(
                    "malformed field-slice option `{key}` (expected `<param>@<ptr_off>:<len_off>`)"
                ),
            ));
        };
        if !seen_keys.insert(key) {
            return Err(r.unsupported(
                def_line,
                format!("duplicate field-slice capacity for `%{key}`"),
            ));
        }
        if !seen_params.insert(param) {
            return Err(r.unsupported(
                def_line,
                format!("multiple field-slice declarations for region `%{param}`"),
            ));
        }
        if cap == 0 {
            return Err(r.unsupported(
                def_line,
                format!("field-slice capacity 0 for `%{key}`: capacity must be at least 1"),
            ));
        }
        let Some(self_arr) = mem
            .arrays
            .iter()
            .position(|a| a.0 == param)
            .filter(|&a| !mem.is_slice(a))
        else {
            return Err(r.unsupported(
                def_line,
                format!(
                    "field-slice region `%{param}` is not a fixed-size `noalias` `dereferenceable` pointer parameter"
                ),
            ));
        };
        if !mem.readonly_arrays.contains(&self_arr) {
            return Err(r.unsupported(
                def_line,
                format!("field-slice region `%{param}` is not `readonly`"),
            ));
        }
        let bytes = mem.arrays[self_arr].1;
        if !p_off.is_multiple_of(4) || p_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(r.unsupported(
                def_line,
                format!(
                    "field-slice pointer offset {p_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
                ),
            ));
        }
        if !l_off.is_multiple_of(4) || l_off.checked_add(4).is_none_or(|e| e > bytes) {
            return Err(r.unsupported(
                def_line,
                format!(
                    "field-slice length offset {l_off} is misaligned or out of range for `%{param}` ({bytes} bytes)"
                ),
            ));
        }
        if p_off < l_off + 4 && l_off < p_off + 4 {
            return Err(r.unsupported(
                def_line,
                format!(
                    "overlapping field-slice pointer offset {p_off} and length offset {l_off} in `%{param}`"
                ),
            ));
        }
        decls.push(Decl {
            key,
            param,
            self_arr,
            p_off,
            l_off,
            cap,
            ptr_loads: Vec::new(),
            len_ssa: None,
        });
    }
    for &(ln, raw) in &cleaned {
        if raw.trim().starts_with("store ") {
            return Err(r.unsupported(
                ln,
                "a `store` in a function with a read-only field slice".into(),
            ));
        }
    }
    let blocks = split_blocks(&cleaned);
    let panic_set: HashSet<usize> = blocks
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, b)| is_panic_block(b, &r.noreturn))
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
                continue;
            }
            if let Some((arr, off)) = ptr_local(src).and_then(|q| struct_ptrs.get(q).copied())
                && let Some(d) = decls.iter_mut().find(|d| d.self_arr == arr)
            {
                let size = match ty {
                    "i8" => 1u32,
                    "i16" => 2,
                    "i32" => 4,
                    "i64" => 8,
                    _ => 0,
                };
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
                }
            }
        }
    }
    let (_, succs) = build_non_panic_cfg(&blocks, &panic_set);
    let mut wide = WideState::default();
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
        let Some(len_ssa) = &d.len_ssa else {
            return Err(r.unsupported(
                def_line,
                format!(
                    "declared field-slice length `%{}` at byte {} of `%{}` is never loaded",
                    d.key, d.l_off, d.param
                ),
            ));
        };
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
        let virt = mem.arrays.len();
        if is_wide(&blocks, &d.ptr_loads) {
            let bytes = analyze_wide(
                r,
                def_line,
                &blocks,
                &panic_set,
                &icmps,
                (d.key, d.l_off, d.cap, len_ssa, virt),
                &d.ptr_loads,
                &mut wide,
            )?;
            mem.arrays.push((d.key.to_string(), bytes, Some(32), None));
            mem.slices.push(crate::slice::Slice {
                ptr: d.key.to_string(),
                len: len_ssa.clone(),
                capacity: d.cap,
            });
            mem.spans.entry(d.self_arr).or_default().push((d.p_off, 32));
            for (_, ptr_ssa) in &d.ptr_loads {
                mem.field_ptr_loads.push(ptr_ssa.clone());
            }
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
            mem.arrays.push((d.key.to_string(), d.cap, Some(8), None));
            mem.slices.push(crate::slice::Slice {
                ptr: d.key.to_string(),
                len: len_ssa.clone(),
                capacity: d.cap,
            });
            mem.ptrs.insert(ptr_ssa.clone(), (virt, 0));
            mem.spans.entry(d.self_arr).or_default().push((d.p_off, 32));
            mem.field_ptr_loads.push(ptr_ssa.clone());
        }
    }
    Ok(wide)
}
