//! Local stack `alloca` array and `llvm.lifetime.{start,end}` normalization
//! for the clang front (`crate::clang`, #4, #51, #53).
//!
//! Normalizes Clang 21.1.8 entry-block fixed integer-array `alloca`s and
//! 2-argument lifetime intrinsics into the LLVM-23-style `[B x i8]` / 1-arg
//! lifetime forms accepted by `crate::gate_mem`, `crate::gate_decl`, and
//! `crate::local`:
//! - `%a = alloca [N x i8|i16|i32], align A` -> `%a = alloca [B x i8], align A`
//! - `call void @llvm.lifetime.{start,end}.p0(i64 B, ptr nonnull %a) #G` ->
//!   `call void @llvm.lifetime.{start,end}.p0(ptr nonnull %a)` (verifying
//!   `B == alloca_bytes` or `B == -1` and validating `#G`)
//! - `declare void @llvm.lifetime.{start,end}.p0(i64 immarg, ptr captures(none)) #G`
//!   -> `declare void @llvm.lifetime.{start,end}.p0(ptr captures(none)) #G`
//!
//! Fails closed on non-entry allocas, variable-length (VLA) or counted allocas,
//! misaligned or unsupported element types, mismatched lifetime sizes, unknown
//! call-site attribute groups, and escaping `alloca` pointers.

use std::collections::{HashMap, HashSet};

/// Upper bound on normalized local `alloca` byte size (matches
/// `crate::local::MAX_COPY`).
const MAX_LOCAL_BYTES: u32 = 65_536;

fn parse_pos_nat(s: &str) -> Option<u32> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().filter(|&n| n > 0)
}

fn is_group_id(g: &str) -> bool {
    let Some(n) = g.strip_prefix('#') else {
        return false;
    };
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
}

/// Normalize a module-level Clang 21 `llvm.lifetime.{start,end}.p0` declaration
/// from `(i64 immarg, ptr captures(none))` to `(ptr captures(none))`.
pub(crate) fn normalize_lifetime_declare(l: &str) -> String {
    let text = crate::gate_text::uncommented(l).trim_end();
    for intr in ["llvm.lifetime.start.p0", "llvm.lifetime.end.p0"] {
        let prefix = format!("declare void @{intr}(i64 immarg, ptr captures(none)) ");
        if let Some(group) = text.strip_prefix(&prefix)
            && is_group_id(group)
        {
            return format!("declare void @{intr}(ptr captures(none)) {group}");
        }
    }
    l.to_string()
}

fn strip_gep_flags(mut s: &str) -> &str {
    loop {
        if let Some(r) = s.strip_prefix("inbounds ") {
            s = r;
        } else if let Some(r) = s.strip_prefix("nusw ") {
            s = r;
        } else if let Some(r) = s.strip_prefix("nuw ") {
            s = r;
        } else {
            return s;
        }
    }
}

fn parse_alloca(line: usize, name: &str, rest: &str) -> Result<(u32, String), (usize, String)> {
    let err = |msg: String| Err((line, format!("clang C: {msg}")));
    let ps = crate::parse::parts(rest);
    if ps.len() > 2 {
        return err(format!("variable-length or counted `alloca` `%{name}`"));
    }
    let [ty, align_part] = ps.as_slice() else {
        return err(format!(
            "malformed `alloca` `%{name}` (expected `[N x iK], align A`)"
        ));
    };
    let Some(align) = align_part
        .strip_prefix("align ")
        .and_then(|a| parse_pos_nat(a.trim()))
        .filter(|a| a.is_power_of_two())
    else {
        return err(format!(
            "invalid alignment `{align_part}` on `alloca` `%{name}`"
        ));
    };
    let Some(inner) = ty.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return err(format!(
            "unsupported non-array `alloca` type `{ty}` on `%{name}`"
        ));
    };
    let Some((count_raw, elem_raw)) = inner.split_once(" x ") else {
        return err(format!("malformed `alloca` array type `{ty}` on `%{name}`"));
    };
    let Some(len) = parse_pos_nat(count_raw.trim()) else {
        return err(format!("invalid `alloca` array length `{ty}` on `%{name}`"));
    };
    let elem_ty = elem_raw.trim();
    let elem_bytes = match elem_ty {
        "i8" => 1u32,
        "i16" => 2u32,
        "i32" => 4u32,
        "float" | "double" | "half" | "bfloat" | "fp128" | "x86_fp80" | "ppc_fp128" => {
            return err(format!(
                "floating-point `alloca` element type `{elem_ty}` on `%{name}`"
            ));
        }
        "ptr" => return err(format!("pointer `alloca` element type `ptr` on `%{name}`")),
        _ => {
            return err(format!(
                "unsupported `alloca` element type `{elem_ty}` on `%{name}`"
            ));
        }
    };
    if align < elem_bytes {
        return err(format!(
            "misaligned `alloca` `%{name}` (align {align} < {elem_bytes})"
        ));
    }
    let Some(bytes) = len
        .checked_mul(elem_bytes)
        .filter(|&b| b <= MAX_LOCAL_BYTES)
    else {
        return err(format!(
            "`alloca` `%{name}` exceeds {MAX_LOCAL_BYTES} bytes"
        ));
    };
    Ok((
        bytes,
        format!("  %{name} = alloca [{bytes} x i8], align {align}"),
    ))
}

/// Parse and normalize every `alloca` in `rows`, returning `name -> byte_size`.
/// Must run before loop folding so non-entry `alloca`s are always refused.
pub(crate) fn normalize_allocas(
    rows: &mut [(usize, String)],
) -> Result<HashMap<String, u32>, (usize, String)> {
    let mut allocas = HashMap::new();
    let mut blocks = 0usize;
    for (line, raw) in rows.iter_mut() {
        let text = crate::gate_text::uncommented(raw).trim_end();
        if text.is_empty() {
            continue;
        }
        if !text.starts_with(' ') {
            blocks += usize::from(text.ends_with(':'));
            continue;
        }
        let ins = text.trim();
        let (lhs, rhs) = match crate::line::assignment(ins) {
            Some((name, rhs)) => (Some(name), rhs),
            None => (None, ins),
        };
        let Some(rest) = rhs.strip_prefix("alloca ") else {
            continue;
        };
        let Some(name) = lhs else {
            return Err((*line, "clang C: unnamed `alloca` instruction".into()));
        };
        if blocks > 1 {
            return Err((
                *line,
                format!("clang C: non-entry `alloca` `%{name}` (dynamic stack allocation)"),
            ));
        }
        let (bytes, norm) = parse_alloca(*line, &name, rest)?;
        if allocas.insert(name.clone(), bytes).is_some() {
            return Err((*line, format!("clang C: duplicate `alloca` `%{name}`")));
        }
        *raw = norm;
    }
    Ok(allocas)
}

fn validate_call_group(ir: &str, g: &str, line: usize) -> Result<(), (usize, String)> {
    let head = format!("attributes {g} = ");
    let Some(attr_line) = ir.lines().find(|l| l.starts_with(&head)) else {
        return Err((
            line,
            format!("clang C: no attribute group `{g}` on lifetime call"),
        ));
    };
    if let Some(why) = crate::clang_scan::group(attr_line) {
        return Err((line, format!("clang C: {why}")));
    }
    Ok(())
}

fn parse_lifetime_call(
    ins: &str,
    line: usize,
    allocas: &HashMap<String, u32>,
    ir: &str,
) -> Result<String, (usize, String)> {
    let err = |msg: String| Err((line, format!("clang C: {msg}")));
    let intr = if ins.starts_with("call void @llvm.lifetime.start.p0(") {
        "llvm.lifetime.start.p0"
    } else if ins.starts_with("call void @llvm.lifetime.end.p0(") {
        "llvm.lifetime.end.p0"
    } else {
        return err(format!("unsupported lifetime intrinsic shape `{ins}`"));
    };
    let Some((args_raw, close_next)) = ins.find('(').and_then(|o| crate::parse::group(ins, o))
    else {
        return err(format!("malformed lifetime intrinsic `{ins}`"));
    };
    let tail = ins[close_next..].trim();
    if !tail.is_empty() {
        if !is_group_id(tail) {
            return err(format!("unexpected text `{tail}` after lifetime call"));
        }
        validate_call_group(ir, tail, line)?;
    }
    let args = crate::parse::parts(args_raw);
    let (size_opt, ptr_arg) = match args.as_slice() {
        [sz, ptr] => (Some(*sz), *ptr),
        [ptr] => (None, *ptr),
        _ => return err(format!("malformed lifetime arguments `({args_raw})`")),
    };
    let Some(name) = ptr_arg
        .strip_prefix("ptr nonnull %")
        .filter(|n| !n.is_empty() && n.chars().all(crate::lex::name_char))
    else {
        return err(format!(
            "lifetime intrinsic requires `ptr nonnull %alloca`, got `{ptr_arg}`"
        ));
    };
    let Some(&alloca_bytes) = allocas.get(name) else {
        return err(format!(
            "lifetime intrinsic on non-alloca pointer `%{name}`"
        ));
    };
    if let Some(sz) = size_opt {
        let Some(sz_tok) = sz.strip_prefix("i64 ").map(str::trim) else {
            return err(format!("lifetime size `{sz}` must be `i64` for `%{name}`"));
        };
        if sz_tok != "-1" && parse_pos_nat(sz_tok) != Some(alloca_bytes) {
            return err(format!(
                "lifetime size `{sz}` does not match `alloca` size ({alloca_bytes} bytes) of `%{name}`"
            ));
        }
    }
    Ok(format!("  call void @{intr}(ptr nonnull %{name})"))
}

fn mentions_local<'a>(s: &str, local_ptrs: &'a HashSet<String>) -> Result<Option<&'a str>, String> {
    for (sigil, name) in crate::line::names(s)? {
        if sigil == '%'
            && let Some(hit) = local_ptrs.get(&name)
        {
            return Ok(Some(hit.as_str()));
        }
    }
    Ok(None)
}

fn none_mention_local(ps: &[&str], local_ptrs: &HashSet<String>) -> Result<bool, String> {
    for p in ps {
        if mentions_local(p, local_ptrs)?.is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

fn check_allowed_use(ins: &str, local_ptrs: &HashSet<String>) -> Result<Option<String>, String> {
    let (lhs, rhs) = match crate::line::assignment(ins) {
        Some((v, r)) => (Some(v), r),
        None => (None, ins),
    };
    let Some(hit) = mentions_local(rhs, local_ptrs)? else {
        return Ok(None);
    };
    let ok = if let Some(rest) = rhs.strip_prefix("getelementptr ") {
        let ps = crate::parse::parts(strip_gep_flags(rest));
        lhs.is_some()
            && ps.len() >= 3
            && ps[1].starts_with("ptr %")
            && none_mention_local(&[ps[0]], local_ptrs)?
            && none_mention_local(&ps[2..], local_ptrs)?
    } else if let Some(rest) = rhs.strip_prefix("load ") {
        let ps = crate::parse::parts(rest);
        lhs.is_some()
            && ps.len() == 3
            && matches!(ps[0], "i8" | "i16" | "i32" | "i64")
            && ps[1].starts_with("ptr %")
            && ps[2].starts_with("align ")
    } else if let Some(rest) = rhs.strip_prefix("store ") {
        let ps = crate::parse::parts(rest);
        lhs.is_none()
            && ps.len() == 3
            && none_mention_local(&[ps[0]], local_ptrs)?
            && ps[1].starts_with("ptr %")
            && ps[2].starts_with("align ")
    } else {
        let call = rhs.strip_prefix("tail ").unwrap_or(rhs);
        let mut call_ok = false;
        if lhs.is_none()
            && let Some(open) = call.find('(')
            && let Some((args_raw, close_next)) = crate::parse::group(call, open)
            && call[close_next..].trim().is_empty()
        {
            let head = &call[..open];
            let args = crate::parse::parts(args_raw);
            call_ok = (matches!(
                head,
                "call void @llvm.lifetime.start.p0" | "call void @llvm.lifetime.end.p0"
            ) && args.len() == 1)
                || (head == "call void @llvm.memset.p0.i32"
                    && !rhs.starts_with("tail ")
                    && args.len() == 4
                    && args[0].starts_with("ptr ")
                    && none_mention_local(&args[1..], local_ptrs)?)
                || (head == "call void @llvm.memcpy.p0.p0.i32"
                    && args.len() == 4
                    && args[0].starts_with("ptr ")
                    && args[1].starts_with("ptr ")
                    && none_mention_local(&args[2..], local_ptrs)?);
        }
        call_ok
    };
    Ok((!ok).then(|| hit.to_string()))
}

/// Normalize `llvm.lifetime.{start,end}.p0` calls against `allocas` and refuse
/// any escaping or disallowed use of an `alloca` or derived pointer.
pub(crate) fn normalize_lifetimes_and_check_escapes(
    rows: &mut [(usize, String)],
    allocas: &HashMap<String, u32>,
    ir: &str,
) -> Result<(), (usize, String)> {
    for (line, raw) in rows.iter_mut() {
        let text = crate::gate_text::uncommented(raw).trim();
        if text.contains("@llvm.lifetime.") {
            *raw = parse_lifetime_call(text, *line, allocas, ir)?;
        }
    }
    if allocas.is_empty() {
        return Ok(());
    }
    let mut local_ptrs: HashSet<String> = allocas.keys().cloned().collect();
    let mut grew = true;
    while grew {
        grew = false;
        for (_, raw) in rows.iter() {
            let ins = crate::gate_text::uncommented(raw).trim();
            if let Some((lhs, rhs)) = crate::line::assignment(ins)
                && let Some(rest) = rhs.strip_prefix("getelementptr ")
                && let ps = crate::parse::parts(strip_gep_flags(rest))
                && ps.len() >= 3
                && let Some(base) = ps[1].strip_prefix("ptr %").map(|s| s.trim_matches('"'))
                && local_ptrs.contains(base)
                && local_ptrs.insert(lhs)
            {
                grew = true;
            }
        }
    }
    for (line, raw) in rows.iter() {
        let text = crate::gate_text::uncommented(raw);
        if !text.starts_with(' ') {
            continue;
        }
        let ins = text.trim();
        if let Some(esc) =
            check_allowed_use(ins, &local_ptrs).map_err(|e| (*line, format!("clang C: {e}")))?
        {
            return Err((
                *line,
                format!("clang C: escaping local `alloca` pointer `%{esc}`"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        normalize_allocas, normalize_lifetime_declare, normalize_lifetimes_and_check_escapes,
    };

    #[test]
    fn normalizes_allocas_and_lifetimes_and_declares() {
        assert_eq!(
            normalize_lifetime_declare(
                "declare void @llvm.lifetime.start.p0(i64 immarg, ptr captures(none)) #1"
            ),
            "declare void @llvm.lifetime.start.p0(ptr captures(none)) #1"
        );
        assert_eq!(
            normalize_lifetime_declare(
                "declare void @llvm.lifetime.end.p0(i64 immarg, ptr captures(none)) #1"
            ),
            "declare void @llvm.lifetime.end.p0(ptr captures(none)) #1"
        );
        let ir = "attributes #7 = { nounwind }\n";
        let mut rows = vec![
            (1, "2:".to_string()),
            (2, "  %3 = alloca [4 x i32], align 4".to_string()),
            (
                3,
                "  call void @llvm.lifetime.start.p0(i64 16, ptr nonnull %3) #7".to_string(),
            ),
            (4, "  store i32 %0, ptr %3, align 4".to_string()),
            (
                5,
                "  call void @llvm.lifetime.end.p0(i64 -1, ptr nonnull %3) #7".to_string(),
            ),
            (6, "  ret i32 %0".to_string()),
        ];
        let allocas = normalize_allocas(&mut rows).expect("allocas normalize");
        assert_eq!(allocas.get("3"), Some(&16));
        assert_eq!(rows[1].1, "  %3 = alloca [16 x i8], align 4");
        normalize_lifetimes_and_check_escapes(&mut rows, &allocas, ir).expect("lifetimes ok");
        assert_eq!(
            rows[2].1,
            "  call void @llvm.lifetime.start.p0(ptr nonnull %3)"
        );
        assert_eq!(
            rows[4].1,
            "  call void @llvm.lifetime.end.p0(ptr nonnull %3)"
        );
    }

    #[test]
    fn refuses_vla_misaligned_non_entry_bad_lifetime_and_escaping_allocas() {
        let ir = "attributes #7 = { nounwind }\n";
        for (rows_in, want) in [
            (
                vec![
                    (1, "2:".into()),
                    (2, "  %3 = alloca i32, i32 %0, align 4".into()),
                ],
                "variable-length",
            ),
            (
                vec![
                    (1, "2:".into()),
                    (2, "  %3 = alloca [4 x i32], align 2".into()),
                ],
                "misaligned",
            ),
            (
                vec![
                    (1, "2:".into()),
                    (2, "  %3 = alloca [4 x float], align 4".into()),
                ],
                "floating-point",
            ),
            (
                vec![
                    (1, "2:".into()),
                    (2, "  %3 = alloca [4 x ptr], align 4".into()),
                ],
                "pointer",
            ),
            (
                vec![
                    (1, "2:".into()),
                    (2, "  br label %3".into()),
                    (3, "3:".into()),
                    (4, "  %4 = alloca [4 x i32], align 4".into()),
                ],
                "non-entry",
            ),
        ] {
            let mut rows = rows_in;
            let (_, err) = normalize_allocas(&mut rows).unwrap_err();
            assert!(err.contains(want), "`{err}` lacks `{want}`");
        }

        // Lifetime mismatch, non-alloca lifetime, and escaping uses fail closed.
        for (extra, want) in [
            (
                "  call void @llvm.lifetime.start.p0(i64 8, ptr nonnull %3) #7",
                "does not match `alloca` size",
            ),
            (
                "  call void @llvm.lifetime.start.p0(i64 16, ptr nonnull %0) #7",
                "non-alloca pointer",
            ),
            ("  ret ptr %3", "escaping local `alloca` pointer `%3`"),
            (
                "  store ptr %3, ptr %0, align 4",
                "escaping local `alloca` pointer `%3`",
            ),
            (
                "  call void @sink(ptr noundef nonnull %3)",
                "escaping local `alloca` pointer `%3`",
            ),
            (
                "  %5 = getelementptr inbounds nuw i8, ptr %3, i32 4\n  call void @sink(ptr %5)",
                "escaping local `alloca` pointer `%5`",
            ),
        ] {
            let mut rows = vec![
                (1, "2:".into()),
                (2, "  %3 = alloca [4 x i32], align 4".into()),
            ];
            for (k, line) in extra.lines().enumerate() {
                rows.push((3 + k, line.to_string()));
            }
            let allocas = normalize_allocas(&mut rows).expect("alloca ok");
            let (_, err) =
                normalize_lifetimes_and_check_escapes(&mut rows, &allocas, ir).unwrap_err();
            assert!(err.contains(want), "`{extra}` -> `{err}` lacks `{want}`");
        }
    }
}
