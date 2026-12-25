//! LLVM IR signature and compiled-IR verification helpers for [`crate::kernel`].

use crate::kernel_harness::Param;
use crate::kernel_ir_spine::checked_fields_for_ptr;
use crate::kernel_sym::matches_method_sym;
use std::path::Path;

pub(crate) fn params_with_names(define_line: &str) -> Option<Vec<(Param, Option<String>)>> {
    let at = define_line.find('@')?;
    let rest = &define_line[at + 1..];
    let lp = rest.find('(')?;
    let bytes = rest.as_bytes();
    let mut depth = 0usize;
    let mut end = None;
    for (i, &b) in bytes[lp..].iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    end = Some(lp + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let inner = &rest[lp + 1..end?];
    let mut params = Vec::new();
    let mut seg_start = 0usize;
    let mut paren = 0usize;
    for (i, b) in inner.bytes().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b',' if paren == 0 => {
                push_param(inner[seg_start..i].trim(), &mut params);
                seg_start = i + 1;
            }
            _ => {}
        }
    }
    push_param(inner[seg_start..].trim(), &mut params);
    Some(params)
}

fn push_param(seg: &str, out: &mut Vec<(Param, Option<String>)>) {
    if seg.is_empty() || seg.contains("sret(") {
        return;
    }
    let name = seg
        .split_whitespace()
        .last()
        .filter(|tok| tok.starts_with('%'))
        .map(str::to_string);
    if seg == "ptr" || seg.starts_with("ptr ") {
        if seg.split_whitespace().any(|tok| tok == "readonly") {
            out.push((Param::Ref, name));
        } else {
            out.push((Param::MutRef, name));
        }
    } else {
        out.push((Param::Scalar, name));
    }
}

pub(crate) fn params_from_ir_bound(
    ir: &str,
    sym: &str,
    rlib_sha256: Option<[u8; 32]>,
    exact_only: bool,
) -> Option<Vec<Param>> {
    let mut lines = ir.lines();
    let (line, fn_sym) = loop {
        let line = lines.next()?;
        if !line.starts_with("define ") {
            continue;
        }
        let Some(at) = line.find('@') else {
            continue;
        };
        let rest = &line[at + 1..];
        let Some(lp) = rest.find('(') else {
            continue;
        };
        let fn_sym = &rest[..lp];
        let matched = fn_sym == sym
            || (!exact_only
                && (recant_lift::parse::names(fn_sym, sym) || matches_method_sym(fn_sym, sym)));
        if matched {
            break (line, fn_sym);
        }
    };
    let named = params_with_names(line)?;
    let body: Vec<&str> = lines.take_while(|l| l.trim() != "}").collect();
    Some(
        named
            .into_iter()
            .enumerate()
            .map(|(i, (p, name))| {
                let (is_mut, n) = match (p, name) {
                    (Param::Ref, Some(n)) => (false, n),
                    (Param::MutRef, Some(n)) => (true, n),
                    (p, _) => return p,
                };
                match checked_fields_for_ptr(fn_sym, i, is_mut, rlib_sha256, &n, &body) {
                    Some(fs) if is_mut => Param::MutRefChecked(fs),
                    Some(fs) => Param::RefChecked(fs),
                    None if is_mut => Param::MutRef,
                    None => Param::Ref,
                }
            })
            .collect(),
    )
}

pub(crate) fn verify_compiled_ir(
    ir_path: &Path,
    code_name: &str,
    params: &[Param],
) -> Result<(), String> {
    let compiled_ir =
        std::fs::read_to_string(ir_path).map_err(|e| format!("{}: {e}", ir_path.display()))?;
    let Some(compiled_params) = params_from_ir_bound(&compiled_ir, code_name, None, true) else {
        return Err(format!(
            "could not re-verify compiled IR for `{code_name}` in `{}`",
            ir_path.display()
        ));
    };
    for (idx, p) in params.iter().enumerate() {
        match (p, compiled_params.get(idx)) {
            (Param::RefChecked(cf), Some(Param::RefChecked(actual)))
            | (Param::MutRefChecked(cf), Some(Param::MutRefChecked(actual))) => {
                if actual.fields() != cf.fields() {
                    return Err(format!(
                        "checked fields for `{}` at parameter {idx} ({:?}) do not match compiled IR of `{code_name}` ({:?})",
                        cf.symbol(),
                        cf.fields(),
                        actual.fields()
                    ));
                }
            }
            (Param::RefChecked(cf) | Param::MutRefChecked(cf), _) => {
                return Err(format!(
                    "checked fields for `{}` at parameter {idx} are not proven by compiled IR of `{code_name}`",
                    cf.symbol()
                ));
            }
            _ => {}
        }
    }
    Ok(())
}
