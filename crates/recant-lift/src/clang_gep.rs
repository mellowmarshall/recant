//! `getelementptr` normalization for the clang front (`crate::clang`, #4, #51,
//! #53).
//!
//! Rewrites clang's RV32IM `getelementptr` forms into the canonical `i8` or
//! `[K x i8]` shapes accepted by `crate::gate_mem`:
//! - single-index scalar strides `i8`/`i16`/`i32`/`i64` (and `[K x i8]`) ->
//!   `i8` / `[2 x i8]` / `[4 x i8]` / `[8 x i8]` / `[K x i8]`;
//! - fixed-array GEPs `[N x iK], ptr %p|@TBL, i32 0, i32 idx` (dynamic on exact
//!   parameter or constant-global byte size + element width, or bounded
//!   constant `0 <= idx < N`) and multi-index `%struct.T` / `[N x %struct.T]`
//!   GEPs -> canonical constant byte-offset `i8` GEPs (`getelementptr ... i8,
//!   ptr %p|@TBL, i32 off`), failing closed on non-zero first index, negative
//!   or out-of-bounds field/array indices, unsupported struct layouts,
//!   mismatched constant-global element widths, or undersized
//!   `dereferenceable(bytes)` / `alloca` / constant-global sizes.

use crate::clang_const::ConstTable;
use crate::clang_struct::{MemberTy, StructTable};
use std::collections::HashMap;

fn scalar_stride_ty(bytes: u32) -> Option<&'static str> {
    match bytes {
        1 => Some("i8"),
        2 => Some("[2 x i8]"),
        4 => Some("[4 x i8]"),
        8 => Some("[8 x i8]"),
        _ => None,
    }
}

fn stride_info(t: &str) -> Option<(&'static str, u32)> {
    match t {
        "i8" => Some(("i8", 1)),
        "i16" => Some(("[2 x i8]", 2)),
        "i32" => Some(("[4 x i8]", 4)),
        "i64" => Some(("[8 x i8]", 8)),
        _ => None,
    }
}

fn byte_array_stride(ty: &str) -> Option<u32> {
    ty.strip_prefix('[')
        .and_then(|s| s.strip_suffix(" x i8]"))
        .filter(|n| !n.starts_with('0'))
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|&k| k > 0)
}

/// Parse `noalias` + `dereferenceable(N)` parameter byte sizes from a rewritten
/// `define` header line.
fn param_deref_bytes(head: &str) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    let Some(at) = head.find(" @") else {
        return out;
    };
    let after = &head[at + 1..];
    let Some(open) = after.find('(') else {
        return out;
    };
    let Some((raw, _)) = crate::parse::group(after, open) else {
        return out;
    };
    for p in crate::parse::parts(raw) {
        if !p.starts_with("ptr ") || !p.split_whitespace().any(|t| t == "noalias") {
            continue;
        }
        let Some(bytes) = p
            .split_once("dereferenceable(")
            .and_then(|(_, b)| b.split_once(')'))
            .and_then(|(n, _)| n.parse::<u32>().ok())
        else {
            continue;
        };
        if let Some(name) = p
            .split_whitespace()
            .last()
            .and_then(|t| t.strip_prefix('%'))
        {
            out.insert(name.to_string(), bytes);
        }
    }
    out
}

/// Normalize one `getelementptr` line against `structs`, pointer parameter
/// `dereferenceable(bytes)` sizes, local `alloca` sizes, and `consts`.
pub(crate) fn gep(
    s: &str,
    structs: &mut StructTable,
    param_bytes: &HashMap<String, u32>,
    allocas: &HashMap<String, u32>,
    consts: &ConstTable,
) -> Result<String, String> {
    let Some((lhs, rest)) = s.split_once(" = getelementptr ") else {
        return Ok(s.to_string());
    };
    let mut tail = rest;
    let (mut inbounds, mut nuw, mut nusw) = (false, false, false);
    loop {
        if !inbounds && let Some(r) = tail.strip_prefix("inbounds ") {
            inbounds = true;
            tail = r;
        } else if !nusw && let Some(r) = tail.strip_prefix("nusw ") {
            nusw = true;
            tail = r;
        } else if !nuw && let Some(r) = tail.strip_prefix("nuw ") {
            nuw = true;
            tail = r;
        } else {
            break;
        }
    }
    let flags = if inbounds && nuw { "inbounds nuw " } else { "" };
    let ps = crate::parse::parts(tail);
    let [ty, base, idx0, rest @ ..] = ps.as_slice() else {
        return Ok(s.to_string());
    };
    let global_name = base
        .strip_prefix("ptr @")
        .map(|g| g.trim().trim_matches('"'));

    // Single-index scalar or `[K x i8]` GEP.
    if rest.is_empty() {
        let resolved = stride_info(ty).or_else(|| byte_array_stride(ty).map(|b| (*ty, b)));
        if let Some((out_ty, stride_bytes)) = resolved {
            if let Some(g) = global_name
                && let Some(cg) = consts.lookup(g).map_err(|(_, e)| e)?
                && idx0.contains('%')
                && stride_bytes != cg.elem_bytes
            {
                return Err(format!(
                    "clang C: dynamic GEP stride ({stride_bytes} bytes) mismatches constant global `@{g}` element width ({} bytes)",
                    cg.elem_bytes
                ));
            }
            return Ok(format!(
                "{lhs} = getelementptr {flags}{out_ty}, {base}, {idx0}"
            ));
        }
        if !ty.starts_with('%') {
            return Ok(s.to_string());
        }
    }

    // Aggregate (`%struct.*` or `[N x T]`) GEP: validate layout and require `i32 0`.
    if !(ty.starts_with('%') || ty.starts_with('[')) {
        return Ok(s.to_string());
    }
    let root = structs
        .resolve_type(ty)
        .map_err(|e| format!("clang C: {e}"))?;
    if *idx0 != "i32 0" {
        return Err(format!(
            "clang C: struct/aggregate GEP requires zero first index (`i32 0`), got `{idx0}`"
        ));
    }
    if let Some(p) = base.strip_prefix("ptr %") {
        if let Some(&avail) = param_bytes.get(p)
            && root.size() > avail
        {
            return Err(format!(
                "clang C: `{ty}` ({} bytes) exceeds dereferenceable({avail}) of `%{p}`",
                root.size()
            ));
        }
        if let Some(&avail) = allocas.get(p)
            && root.size() > avail
        {
            return Err(format!(
                "clang C: `{ty}` ({} bytes) exceeds `alloca` size ({avail} bytes) of `%{p}`",
                root.size()
            ));
        }
    }
    let mut const_global = None;
    if let Some(g) = global_name {
        let Some(cg) = consts.lookup(g).map_err(|(_, e)| e)? else {
            return Err(format!("clang C: aggregate GEP on unknown global `@{g}`"));
        };
        if root.size() > cg.bytes {
            return Err(format!(
                "clang C: `{ty}` ({} bytes) exceeds constant global `@{g}` ({} bytes)",
                root.size(),
                cg.bytes
            ));
        }
        match &root {
            MemberTy::Array { elem, .. } if matches!(elem.as_ref(), MemberTy::Int { bytes } if *bytes == cg.elem_bytes) =>
                {}
            _ => {
                return Err(format!(
                    "clang C: `{ty}` mismatches constant global `@{g}` ({}-byte integer array)",
                    cg.elem_bytes
                ));
            }
        }
        const_global = Some(cg);
    }

    let mut cur = &root;
    let mut offset = 0u32;
    for (pos, raw_idx) in rest.iter().enumerate() {
        let Some(tok) = raw_idx.strip_prefix("i32 ").map(str::trim) else {
            return Err(format!("clang C: unsupported GEP index `{raw_idx}`"));
        };
        if tok.starts_with('%') {
            // Dynamic index allowed only on a flat top-level `[N x iK]` array
            // (`pos == 0 && rest.len() == 1`) matching the parameter's exact
            // `dereferenceable` byte size or constant global's exact byte size
            // and element width, so nested sub-arrays are never widened.
            let exact_param = base
                .strip_prefix("ptr %")
                .and_then(|p| param_bytes.get(p))
                .is_some_and(|&avail| avail == root.size());
            let exact_const = const_global.is_some_and(|cg| cg.bytes == root.size());
            if pos == 0
                && rest.len() == 1
                && offset == 0
                && !ty.starts_with('%')
                && (exact_param || exact_const)
                && let MemberTy::Array { elem, .. } = cur
                && let MemberTy::Int { bytes } = elem.as_ref()
                && let Some(out_ty) = scalar_stride_ty(*bytes)
            {
                return Ok(format!(
                    "{lhs} = getelementptr {flags}{out_ty}, {base}, i32 {tok}"
                ));
            }
            return Err(format!(
                "clang C: non-constant index `{raw_idx}` in struct/aggregate GEP"
            ));
        }
        if tok.starts_with('-') {
            return Err(format!("clang C: out-of-range GEP index `{raw_idx}`"));
        }
        if tok.is_empty()
            || !tok.bytes().all(|b| b.is_ascii_digit())
            || (tok.len() > 1 && tok.starts_with('0'))
        {
            return Err(format!("clang C: invalid GEP index `{raw_idx}`"));
        }
        let Some(k) = tok.parse::<u32>().ok().filter(|&v| v <= i32::MAX as u32) else {
            return Err(format!("clang C: out-of-range GEP index `{raw_idx}`"));
        };
        match cur {
            MemberTy::Struct(layout) => {
                let Some(field) = layout.fields.get(k as usize) else {
                    return Err(format!(
                        "clang C: out-of-bounds struct field index {k} (struct `{ty}` has {} fields)",
                        layout.fields.len()
                    ));
                };
                offset = offset
                    .checked_add(field.offset)
                    .ok_or_else(|| "clang C: struct GEP byte offset overflow".to_string())?;
                cur = &field.ty;
            }
            MemberTy::Array { elem, len, .. } => {
                if k >= *len {
                    return Err(format!(
                        "clang C: out-of-bounds array index {k} (array length {len})"
                    ));
                }
                let step = k
                    .checked_mul(elem.size())
                    .ok_or_else(|| "clang C: array GEP byte offset overflow".to_string())?;
                offset = offset
                    .checked_add(step)
                    .ok_or_else(|| "clang C: array GEP byte offset overflow".to_string())?;
                cur = elem;
            }
            MemberTy::Int { .. } => {
                return Err(format!("clang C: too many GEP indices for `{ty}`"));
            }
        }
    }
    if offset > i32::MAX as u32 {
        return Err("clang C: struct GEP byte offset exceeds i32::MAX".into());
    }
    Ok(format!(
        "{lhs} = getelementptr {flags}i8, {base}, i32 {offset}"
    ))
}

/// Normalize every `getelementptr` in a function's rewritten (and folded) body
/// rows, reporting errors against each row's original 1-based clang line.
pub(crate) fn rewrite_body(
    head: &str,
    rows: &mut [(usize, String)],
    structs: &mut StructTable,
    allocas: &HashMap<String, u32>,
    consts: &ConstTable,
) -> Result<(), (usize, String)> {
    let param_bytes = param_deref_bytes(head);
    for (line, text) in rows.iter_mut() {
        if text.contains(" = getelementptr ") {
            *text = gep(text, structs, &param_bytes, allocas, consts).map_err(|e| (*line, e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::gep;
    use crate::clang_const::ConstTable;
    use crate::clang_struct::StructTable;
    use std::collections::HashMap;

    #[test]
    fn rewrites_scalar_array_and_struct_geps() {
        let ir = "%struct.inner = type { [4 x i16], i32 }\n%struct.outer = type { i8, %struct.inner, i64 }\n@TBL32 = internal unnamed_addr constant [4 x i32] [i32 1, i32 2, i32 3, i32 4], align 4\n@SBOX = internal unnamed_addr constant [4 x i8] c\"abcd\", align 1\n";
        let mut st = StructTable::parse(ir).expect("parses");
        let ct = ConstTable::parse(ir).expect("consts");
        let empty = HashMap::new();
        let exact16 = HashMap::from([("0".to_string(), 16u32)]);
        for (input, params, want) in [
            (
                "  %7 = getelementptr inbounds nuw i32, ptr %0, i32 %5",
                &empty,
                "  %7 = getelementptr inbounds nuw [4 x i8], ptr %0, i32 %5",
            ),
            (
                "  %8 = getelementptr inbounds i16, ptr %0, i32 %6",
                &empty,
                "  %8 = getelementptr [2 x i8], ptr %0, i32 %6",
            ),
            (
                "  %6 = getelementptr inbounds nuw [4 x i32], ptr %0, i32 0, i32 %4",
                &exact16,
                "  %6 = getelementptr inbounds nuw [4 x i8], ptr %0, i32 %4",
            ),
            (
                "  %6 = getelementptr inbounds nuw [4 x i32], ptr @TBL32, i32 0, i32 %4",
                &empty,
                "  %6 = getelementptr inbounds nuw [4 x i8], ptr @TBL32, i32 %4",
            ),
            (
                "  %6 = getelementptr inbounds nuw [4 x i8], ptr @SBOX, i32 0, i32 %4",
                &empty,
                "  %6 = getelementptr inbounds nuw i8, ptr @SBOX, i32 %4",
            ),
            (
                "  %6 = getelementptr inbounds nuw %struct.outer, ptr %0, i32 0, i32 1, i32 0, i32 3",
                &empty,
                "  %6 = getelementptr inbounds nuw i8, ptr %0, i32 10",
            ),
            (
                "  %6 = getelementptr inbounds nuw %struct.outer, ptr %0, i32 0, i32 2",
                &empty,
                "  %6 = getelementptr inbounds nuw i8, ptr %0, i32 16",
            ),
            (
                "  %6 = getelementptr inbounds nuw [2 x %struct.inner], ptr %0, i32 0, i32 1, i32 1",
                &empty,
                "  %6 = getelementptr inbounds nuw i8, ptr %0, i32 20",
            ),
            (
                "  %6 = getelementptr inbounds nuw ptr, ptr %0, i32 %4",
                &empty,
                "  %6 = getelementptr inbounds nuw ptr, ptr %0, i32 %4",
            ),
        ] {
            assert_eq!(gep(input, &mut st, params, &empty, &ct).unwrap(), want);
        }
    }

    #[test]
    fn struct_and_array_gep_refusals_fail_closed() {
        let ir = "\
%struct.s = type { [4 x i32], i32 }
%struct.packed = type <{ i8, i32 }>
@TBL32 = internal unnamed_addr constant [4 x i32] [i32 1, i32 2, i32 3, i32 4], align 4
";
        let mut st = StructTable::parse(ir).expect("parses");
        let ct = ConstTable::parse(ir).expect("consts");
        let bounds = HashMap::from([("0".to_string(), 20u32), ("small".to_string(), 16u32)]);
        let allocas = HashMap::from([("loc".to_string(), 16u32)]);
        for (line, want) in [
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %0, i32 1, i32 0",
                "zero first index",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %0, i32 %1, i32 0",
                "zero first index",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %0, i32 0, i32 2",
                "out-of-bounds struct field index 2",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %0, i32 0, i32 0, i32 4",
                "out-of-bounds array index 4",
            ),
            (
                "  %2 = getelementptr inbounds nuw [4 x i32], ptr %0, i32 0, i32 4",
                "out-of-bounds array index 4",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %0, i32 0, i32 0, i32 -1",
                "out-of-range GEP index",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.packed, ptr %0, i32 0, i32 1",
                "packed struct",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %small, i32 0, i32 1",
                "exceeds dereferenceable(16)",
            ),
            (
                "  %2 = getelementptr inbounds nuw %struct.s, ptr %0, i32 0, i32 0, i32 %k",
                "non-constant index",
            ),
            (
                "  %2 = getelementptr inbounds nuw [4 x i32], ptr %0, i32 0, i32 %k",
                "non-constant index",
            ),
            (
                "  %2 = getelementptr inbounds nuw [4 x i32], ptr %loc, i32 0, i32 %k",
                "non-constant index",
            ),
            (
                "  %2 = getelementptr inbounds nuw [8 x i32], ptr %loc, i32 0, i32 0",
                "exceeds `alloca` size (16 bytes)",
            ),
            (
                "  %2 = getelementptr inbounds nuw [8 x i16], ptr @TBL32, i32 0, i32 %k",
                "mismatches constant global `@TBL32`",
            ),
            (
                "  %2 = getelementptr inbounds nuw [8 x i32], ptr @TBL32, i32 0, i32 %k",
                "exceeds constant global `@TBL32` (16 bytes)",
            ),
            (
                "  %2 = getelementptr inbounds nuw i16, ptr @TBL32, i32 %k",
                "mismatches constant global `@TBL32`",
            ),
            (
                "  %2 = getelementptr inbounds nuw [4 x i32], ptr @NOPE, i32 0, i32 %k",
                "unknown global `@NOPE`",
            ),
            (
                "  %2 = getelementptr inbounds nuw [4 x [4 x i8]], ptr %small, i32 0, i32 0, i32 %k",
                "non-constant index",
            ),
            (
                "  %2 = getelementptr inbounds nuw [2 x [2 x i32]], ptr @TBL32, i32 0, i32 0, i32 %k",
                "mismatches constant global `@TBL32`",
            ),
        ] {
            let err = gep(line, &mut st, &bounds, &allocas, &ct).unwrap_err();
            assert!(err.contains(want), "`{line}` -> `{err}` lacks `{want}`");
        }
    }

    #[test]
    fn lifts_nested_struct_gep_loop_and_ptr_phi_loop_and_remaps_refusal_lines() {
        const HDR: &str = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\ntarget triple = \"riscv32-unknown-unknown\"\n";
        const ATTRS: &str = "attributes #0 = { nofree norecurse nosync nounwind memory(argmem: readwrite) \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+32bit,+m\" }\n";
        // Direct `%struct.outer` GEP inside a 4-trip loop (folded -> constant byte offsets).
        let nested = format!(
            "{HDR}%struct.inner = type {{ [4 x i32] }}\n%struct.outer = type {{ i32, %struct.inner }}\ndefine dso_local i32 @sum_nested(ptr noalias noundef readonly align 4 captures(none) dereferenceable(20) %0) local_unnamed_addr #0 {{\n  %2 = load i32, ptr %0, align 4\n  br label %4\n3:\n  ret i32 %9\n4:\n  %5 = phi i32 [ 0, %1 ], [ %10, %4 ]\n  %6 = phi i32 [ %2, %1 ], [ %9, %4 ]\n  %7 = getelementptr inbounds nuw %struct.outer, ptr %0, i32 0, i32 1, i32 0, i32 %5\n  %8 = load i32, ptr %7, align 4\n  %9 = add i32 %8, %6\n  %10 = add nuw nsw i32 %5, 1\n  %11 = icmp eq i32 %10, 4\n  br i1 %11, label %3, label %4\n}}\n{ATTRS}"
        );
        let l = crate::clang::lift_clang(&nested, "sum_nested").expect("nested struct loop lifts");
        assert_eq!(l.memory.as_ref().expect("mem").msize(), 5);

        // Stepped `phi ptr` loop over two halves of a struct folds and lifts.
        let ptr_walk = format!(
            "{HDR}define dso_local void @ptr_walk(ptr noalias noundef align 4 captures(none) dereferenceable(32) %0) local_unnamed_addr #0 {{\n  %2 = getelementptr inbounds nuw i8, ptr %0, i32 16\n  br label %4\n3:\n  ret void\n4:\n  %5 = phi i32 [ 0, %1 ], [ %13, %4 ]\n  %6 = phi ptr [ %2, %1 ], [ %8, %4 ]\n  %7 = phi ptr [ %0, %1 ], [ %10, %4 ]\n  %8 = getelementptr inbounds nuw i8, ptr %6, i32 4\n  %9 = load i32, ptr %6, align 4\n  %10 = getelementptr inbounds nuw i8, ptr %7, i32 4\n  %11 = load i32, ptr %7, align 4\n  %12 = xor i32 %11, %9\n  store i32 %12, ptr %7, align 4\n  %13 = add nuw nsw i32 %5, 1\n  %14 = icmp eq i32 %13, 4\n  br i1 %14, label %3, label %4\n}}\n{ATTRS}"
        );
        assert!(crate::clang::lift_clang(&ptr_walk, "ptr_walk").is_ok());

        // Refusal line remapping stays exact even after `%struct.* = type` lines are dropped.
        let bad_oob = nested.replace("icmp eq i32 %10, 4", "icmp eq i32 %10, 5");
        let crate::Error::Unsupported {
            line, construct, ..
        } = crate::clang::lift_clang(&bad_oob, "sum_nested").unwrap_err()
        else {
            panic!("expected Unsupported");
        };
        assert!(
            construct.contains("out-of-bounds array index 4"),
            "{construct}"
        );
        let src_line = bad_oob.lines().nth(line - 1).unwrap_or_default();
        assert!(
            src_line.contains("%struct.outer, ptr %0"),
            "line {line}: `{src_line}`"
        );

        // Missing `noalias` or `dereferenceable` on a `%struct.T` parameter fails closed at `define`.
        for (from, to) in [("noalias ", ""), ("dereferenceable(20) ", "")] {
            let no_attr = nested.replacen(from, to, 1);
            let crate::Error::Unsupported {
                line, construct, ..
            } = crate::clang::lift_clang(&no_attr, "sum_nested").unwrap_err()
            else {
                panic!("expected Unsupported for `{from}`");
            };
            assert!(construct.contains("pointer parameter `%0`"), "{construct}");
            let src_line = no_attr.lines().nth(line - 1).unwrap_or_default();
            assert!(
                src_line.contains("@sum_nested("),
                "line {line}: `{src_line}`"
            );
        }
    }
}
