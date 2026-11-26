//! The clang front (#4, #51, #53): C99 compiled by clang for RV32IM
//! (`clang -O1 --target=riscv32 -march=rv32im -S -emit-llvm`), rewritten
//! line by line into the shapes rustc writes, then lifted through the
//! same strict gate (`crate::gate_text`, `crate::gate`) and readers as
//! rustc's IR. The rustc path does not change: [`crate::lift`] still
//! refuses clang's module, and only [`lift_clang`] and
//! [`lift_clang_copy`] run this front.
//!
//! The front refuses first (`crate::clang_scan`), by name, any construct
//! of the function outside the integer subset (floating point, varargs,
//! exceptions, atomics, inline assembly, debug records), any function
//! attribute it does not know, and any target that is not RV32IM (the
//! data layout, the triple, `target-cpu`, `target-features`). Then each
//! rewrite either renames what LLVM reads the same way, or drops a hint,
//! a poison flag or an assumption, so the rewritten function is defined
//! wherever clang's is and computes the same value there (a refinement):
//!
//! - the triple `riscv32-unknown-unknown` (or `-elf`) becomes `riscv32`;
//! - on a `define` line: `local_unnamed_addr`, the function's attribute
//!   group `#N`, a result's `zeroext` or `signext`, and pointer parameter
//!   hints (`nocapture`, `readnone`, `dead_on_return`, `initializes(...)`)
//!   are dropped, and recognized pointer parameter attributes are ordered
//!   to match `crate::gate_define::PTR_ATTRIBUTES` without ever inventing
//!   `noalias` or `dereferenceable` or dropping unknown attributes;
//! - the entry block LLVM numbers without a label (`%N`, `N` the number
//!   of unnamed parameters) gets its label line `N:`;
//! - `exact` after `ashr`, `udiv` and `sdiv` is dropped (a poison flag);
//! - single-index (and `[N x iK], ptr, i32 0, i32 idx`) `getelementptr`
//!   strides `i16`/`i32`/`i64` become `[2 x i8]`/`[4 x i8]`/`[8 x i8]`
//!   (identical byte stride on RV32IM), and non-rustc GEP poison flags
//!   (`inbounds` without `nuw`, `nusw`, lone `nuw`) are dropped;
//! - constant-trip-count natural loops indexing `getelementptr` by a loop
//!   control value are folded (`crate::clang_fold`) into constant-offset
//!   accesses so `crate::memory` bounds and lifts them directly;
//! - the attachments of [`DROPPED`] at a body line's end are dropped.
//!
//! The strict gate then checks every rewritten line as it checks rustc's,
//! the numbering of values and labels among them (`crate::gate_names`).
//! Each refusal names the line of clang's text, not the rewritten one.

use crate::embed::{Lifted, lift_copy_with, lift_with};
use crate::error::Error;
use crate::target::Target;

/// The triples clang writes for RV32IM.
const TRIPLES: [&str; 3] = [
    "riscv32",
    "riscv32-unknown-unknown",
    "riscv32-unknown-unknown-elf",
];

/// The metadata attachments dropped from a body line's end: loop hints,
/// alias classes, branch weights, and value assumptions.
pub const DROPPED: [&str; 8] = [
    "llvm.loop",
    "tbaa",
    "tbaa.struct",
    "prof",
    "range",
    "noundef",
    "alias.scope",
    "noalias",
];

/// A clang module rewritten into rustc's shapes ([`rewrite`]).
#[derive(Debug)]
pub struct Rewritten {
    text: String,
    /// The clang line (1-based) of each rewritten line.
    lines: Vec<usize>,
}

impl Rewritten {
    /// The rewritten LLVM IR text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The clang line of rewritten line `n` (1-based; 0, the whole
    /// module, stays 0).
    pub fn source_line(&self, n: usize) -> usize {
        n.checked_sub(1)
            .and_then(|k| self.lines.get(k))
            .copied()
            .unwrap_or(n)
    }

    /// `e` with its line named in clang's text.
    fn remap(&self, e: Error) -> Error {
        match e {
            Error::Syntax { func, line, msg } => Error::Syntax {
                func,
                line: self.source_line(line),
                msg,
            },
            Error::Unsupported {
                func,
                line,
                construct,
            } => Error::Unsupported {
                func,
                line: self.source_line(line),
                construct,
            },
            Error::NotInPlace { func, line, msg } => Error::NotInPlace {
                func,
                line: self.source_line(line),
                msg,
            },
            e => e,
        }
    }
}

/// The text of `l` after its target line head `head` (`target triple = `),
/// the string unquoted.
fn target_line<'a>(l: &'a str, head: &str) -> Option<&'a str> {
    l.strip_prefix(head)?.strip_prefix('"')?.strip_suffix('"')
}

/// Is `l` a label line (`N:` or `name:`, then a comment)?
fn label(l: &str) -> bool {
    !l.starts_with(' ') && crate::gate_text::uncommented(l).trim_end().ends_with(':')
}

/// The attribute group `#N` that ends `define` line `l` before `{`.
fn define_group(l: &str) -> Option<&str> {
    let head = l.strip_suffix(" {")?;
    let g = &head[head.rfind(' ')? + 1..];
    (g.len() > 1 && g.starts_with('#') && g[1..].bytes().all(|b| b.is_ascii_digit())).then_some(g)
}

/// Split a parameter string into space-separated items outside `(...)`/`[...]`.
fn split_attr_items(s: &str) -> Option<Vec<&str>> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, None);
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' => {
                start.get_or_insert(i);
                depth += 1;
            }
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ' ' if depth == 0 => {
                if let Some(a) = start.take() {
                    out.push(&s[a..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if depth != 0 {
        return None;
    }
    if let Some(a) = start {
        out.push(&s[a..]);
    }
    Some(out)
}

/// Normalize a clang `ptr ... %v` parameter to `order` (in production,
/// `crate::gate_define::PTR_ATTRIBUTES`), dropping only pure assumption hints
/// (`nocapture`, `readnone`, `dead_on_return`, `initializes(...)`). Any
/// unknown, duplicate, or conflicting attribute leaves `p` unchanged so
/// `gate_define` fails closed.
fn normalize_ptr_param_in(p: &str, order: &[&str]) -> String {
    let Some(items) = split_attr_items(p) else {
        return p.to_string();
    };
    if items.len() < 2 || items[0] != "ptr" || !items[items.len() - 1].starts_with('%') {
        return p.to_string();
    }
    let name = items[items.len() - 1];
    let attrs = &items[1..items.len() - 1];
    let mut slots: Vec<Option<String>> = vec![None; order.len()];
    let (mut has_readonly, mut has_writeonly) = (false, false);
    let mut i = 0;
    while i < attrs.len() {
        let tok = attrs[i];
        i += 1;
        let drop_hint = matches!(tok, "nocapture" | "readnone" | "dead_on_return")
            || (tok.starts_with("dead_on_return(") && tok.ends_with(')'))
            || (tok.starts_with("initializes(") && tok.ends_with(')'));
        if drop_hint {
            continue;
        }
        let (key, val) = match tok {
            t if t.starts_with("sret(") && t.ends_with(')') => ("sret", t.to_string()),
            "align" => {
                let Some(&n) = attrs.get(i) else {
                    return p.to_string();
                };
                i += 1;
                ("align", format!("align {n}"))
            }
            "captures(none)" | "captures(address)" => ("captures", tok.to_string()),
            t if t.starts_with("dereferenceable(") && t.ends_with(')') => {
                ("dereferenceable", t.to_string())
            }
            t if !matches!(
                t,
                "sret" | "align" | "captures" | "dereferenceable" | "initializes"
            ) && order.contains(&t) =>
            {
                (t, t.to_string())
            }
            _ => return p.to_string(),
        };
        let Some(slot) = order.iter().position(|&a| a == key) else {
            return p.to_string();
        };
        if slots[slot].replace(val).is_some() {
            return p.to_string();
        }
        has_readonly |= key == "readonly";
        has_writeonly |= key == "writeonly";
    }
    if has_readonly && has_writeonly {
        return p.to_string();
    }
    let mut out = Vec::with_capacity(slots.len() + 2);
    out.push("ptr".to_string());
    out.extend(slots.into_iter().flatten());
    out.push(name.to_string());
    out.join(" ")
}

/// Normalize a clang `ptr ... %v` parameter to `gate_define::PTR_ATTRIBUTES`
/// order.
fn normalize_ptr_param(p: &str) -> String {
    normalize_ptr_param_in(p, &crate::gate_define::PTR_ATTRIBUTES)
}

/// `define` line `l` in rustc's shape, and the number of its unnamed
/// parameters (the entry block's number).
fn define(l: &str) -> (String, usize) {
    let group = define_group(l);
    let Some(at) = l.find(" @") else {
        return (l.to_string(), 0);
    };
    let head = &l[..at];
    let after_at = &l[at + 1..];
    let Some(open) = after_at.find('(') else {
        return (l.to_string(), 0);
    };
    let Some((params_raw, close_next)) = crate::parse::group(after_at, open) else {
        return (l.to_string(), 0);
    };
    let sym = &after_at[..open];
    let tail = &after_at[close_next..];
    let head_out = head
        .split(' ')
        .filter(|w| !matches!(*w, "zeroext" | "signext"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut unnamed = 0usize;
    let params_out = if params_raw.trim().is_empty() {
        String::new()
    } else {
        crate::parse::parts(params_raw)
            .into_iter()
            .map(|p| {
                if let Some(tok) = p
                    .split_whitespace()
                    .last()
                    .and_then(|w| w.strip_prefix('%'))
                    && !tok.is_empty()
                    && tok.bytes().all(|b| b.is_ascii_digit())
                {
                    unnamed += 1;
                }
                if p.starts_with("ptr ") {
                    normalize_ptr_param(p)
                } else {
                    p.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let tail_out = tail
        .split(' ')
        .filter(|w| !w.is_empty() && *w != "local_unnamed_addr" && Some(*w) != group)
        .collect::<Vec<_>>()
        .join(" ");
    (
        format!("{head_out} {sym}({params_out}) {tail_out}"),
        unnamed,
    )
}

/// Normalize a clang `getelementptr` line to rustc's byte/array stride shapes
/// (`i8` or `[N x i8]`) and allowed poison flags (`inbounds nuw` or none).
fn gep(s: &str) -> String {
    let Some((lhs, rest)) = s.split_once(" = getelementptr ") else {
        return s.to_string();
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
    let stride_ty = |t: &str| match t {
        "i8" => Some("i8"),
        "i16" => Some("[2 x i8]"),
        "i32" => Some("[4 x i8]"),
        "i64" => Some("[8 x i8]"),
        _ => None,
    };
    match ps.as_slice() {
        [ty, base, idx] => {
            let out_ty = match stride_ty(ty) {
                Some(m) => m,
                None if ty.starts_with('[') && ty.ends_with(" x i8]") => ty,
                None => return s.to_string(),
            };
            format!("{lhs} = getelementptr {flags}{out_ty}, {base}, {idx}")
        }
        [ty, base, "i32 0", idx] => {
            let Some((count, elem)) = ty
                .strip_prefix('[')
                .and_then(|t| t.strip_suffix(']'))
                .and_then(|inner| inner.split_once(" x "))
            else {
                return s.to_string();
            };
            let Some(out_ty) = stride_ty(elem.trim()) else {
                return s.to_string();
            };
            if !count.trim().parse::<u32>().is_ok_and(|n| n > 0) {
                return s.to_string();
            }
            format!("{lhs} = getelementptr {flags}{out_ty}, {base}, {idx}")
        }
        _ => s.to_string(),
    }
}

/// Body line `l` in rustc's shape: `exact` dropped after `ashr`, `udiv`
/// and `sdiv`, each attachment of [`DROPPED`] at its end dropped, and
/// `getelementptr` strides/flags normalized.
fn body(l: &str) -> String {
    let mut s = l.to_string();
    for op in ["ashr", "udiv", "sdiv"] {
        s = s.replace(&format!("= {op} exact "), &format!("= {op} "));
    }
    loop {
        let cut = DROPPED.iter().find_map(|k| {
            let at = s.rfind(&format!(", !{k} !"))?;
            let n = &s[at + k.len() + 5..];
            (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(at)
        });
        match cut {
            Some(at) => s.truncate(at),
            None => return gep(&s),
        }
    }
}

/// The module-level checks: one RV32IM data layout and an RV32IM triple.
fn module(ir: &str) -> Result<(), (usize, String)> {
    let layout = Target::Riscv32.layout();
    let mut layouts = 0;
    for (k, l) in ir.lines().enumerate() {
        if let Some(s) = target_line(l, "target datalayout = ") {
            if s != layout {
                return Err((
                    k + 1,
                    format!("clang C: a data layout that is not RV32IM's: `{s}`"),
                ));
            }
            layouts += 1;
        }
        if let Some(s) = target_line(l, "target triple = ")
            && !TRIPLES.contains(&s)
        {
            return Err((
                k + 1,
                format!("clang C: a triple that is not RV32IM's: `{s}`"),
            ));
        }
    }
    match layouts {
        1 => Ok(()),
        n => Err((0, format!("clang C: {n} data layout lines, not one"))),
    }
}

/// The refusals of function `@name` of `ir` (`crate::clang_scan`): its
/// lines, and the attribute group of every `define`.
fn refusals(ir: &str, name: &str) -> Result<(), (usize, String)> {
    let lines: Vec<&str> = ir.lines().collect();
    let want = format!("@{name}");
    let Some(start) = lines
        .iter()
        .position(|l| crate::gate_text::module_def_is(l, "define", &want))
    else {
        return Ok(());
    };
    for (k, l) in lines.iter().enumerate().skip(start) {
        if let Some(why) = crate::clang_scan::line(l) {
            return Err((k + 1, format!("clang C: {why}")));
        }
        if *l == "}" {
            break;
        }
    }
    // every `define`'s group: the rewrite drops each, and a callee the
    // inliner takes (#766) runs under its own
    for (d, l) in lines.iter().enumerate() {
        let Some(g) = l.starts_with("define ").then(|| define_group(l)).flatten() else {
            continue;
        };
        let head = format!("attributes {g} = ");
        match lines.iter().position(|l| l.starts_with(&head)) {
            Some(k) => {
                if let Some(why) = crate::clang_scan::group(lines[k]) {
                    return Err((k + 1, format!("clang C: {why}")));
                }
            }
            None => return Err((d + 1, format!("clang C: no attribute group `{g}`"))),
        }
    }
    Ok(())
}

/// Clang's RV32IM module `ir` in rustc's shapes, for function `@name`:
/// `Err` (clang's line, 1-based, 0 for the whole module, and why) when
/// the module or the function holds a construct the front refuses.
pub fn rewrite(ir: &str, name: &str) -> Result<Rewritten, (usize, String)> {
    module(ir)?;
    refusals(ir, name)?;
    let mut rows: Vec<(usize, String)> = Vec::new();
    let (mut in_body, mut entry) = (false, None);
    for (k, l) in ir.split('\n').enumerate() {
        if let Some(n) = entry.take()
            && !label(l)
        {
            rows.push((k, format!("{n}:")));
        }
        let out = if in_body {
            in_body = l != "}";
            body(l)
        } else if target_line(l, "target triple = ").is_some() {
            "target triple = \"riscv32\"".to_string()
        } else if l.starts_with("define ") && l.ends_with(" {") {
            let (d, unnamed) = define(l);
            (in_body, entry) = (true, Some(unnamed));
            d
        } else {
            l.to_string()
        };
        rows.push((k + 1, out));
    }
    let want = format!("@{name}");
    if let Some(start) = rows
        .iter()
        .position(|(_, l)| crate::gate_text::module_def_is(l, "define", &want))
        && let Some(rel_end) = rows[start..].iter().position(|(_, l)| l == "}")
    {
        let end = start + rel_end;
        let head = rows[start].1.clone();
        if (head.contains("(ptr ") || head.contains(", ptr "))
            && let Some(folded) = crate::clang_fold::fold(&head, &rows[start + 1..end])?
        {
            rows.splice(start + 1..end, folded);
        }
    }
    let (lines, text): (Vec<usize>, Vec<String>) = rows.into_iter().unzip();
    Ok(Rewritten {
        text: text.join("\n"),
        lines,
    })
}

/// The host `clang` binary: `RECANT_CLANG` when set and non-empty, else
/// `"clang"` on `PATH`.
pub fn clang_bin() -> std::ffi::OsString {
    std::env::var_os("RECANT_CLANG")
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "clang".into())
}

/// Lift function `@name` of clang's RV32IM module `ir` ([`rewrite`], then
/// [`crate::lift`]'s gate and readers).
pub fn lift_clang(ir: &str, name: &str) -> Result<Lifted, Error> {
    let r = rewrite(ir, name).map_err(|e| crate::gate_text::error(name, e))?;
    lift_with(r.text(), name, &[]).map_err(|e| r.remap(e))
}

/// [`lift_clang`] under the copy contract always (`crate::consume`).
pub fn lift_clang_copy(ir: &str, name: &str) -> Result<Lifted, Error> {
    let r = rewrite(ir, name).map_err(|e| crate::gate_text::error(name, e))?;
    lift_copy_with(r.text(), name, &[]).map_err(|e| r.remap(e))
}

#[cfg(test)]
mod tests {
    use super::{body, define, gep, normalize_ptr_param, normalize_ptr_param_in};
    use crate::gate_define::PTR_ATTRIBUTES;

    #[test]
    fn a_define_line_takes_rustc_shape() {
        let l = "define dso_local signext i16 @f(i16 noundef signext %0, i32 noundef %1) local_unnamed_addr #0 {";
        let (d, n) = define(l);
        assert_eq!(
            d,
            "define dso_local i16 @f(i16 noundef signext %0, i32 noundef %1) {"
        );
        assert_eq!(n, 2);
    }

    #[test]
    fn pointer_params_normalize_safely_and_fail_closed_on_unknowns() {
        assert_eq!(
            normalize_ptr_param(
                "ptr nocapture noalias writeonly nonnull noundef align 4 dereferenceable(16) initializes((0, 4), (8, 12)) %0"
            ),
            "ptr noalias noundef nonnull writeonly align 4 dereferenceable(16) %0"
        );
        assert_eq!(
            normalize_ptr_param(
                "ptr noalias noundef readnone align 4 captures(none) dead_on_return dereferenceable(16) %0"
            ),
            "ptr noalias noundef align 4 captures(none) dereferenceable(16) %0"
        );
        // Output order follows the supplied canonical order directly (PTR_ATTRIBUTES).
        let reversed: Vec<&str> = PTR_ATTRIBUTES.iter().copied().rev().collect();
        assert_eq!(
            normalize_ptr_param_in(
                "ptr noalias noundef readonly align 4 captures(none) dereferenceable(16) %0",
                &reversed
            ),
            "ptr dereferenceable(16) captures(none) align 4 readonly noundef noalias %0"
        );
        // Unknown, bare operand-taking, or conflicting attributes stay untouched.
        for bad in [
            "ptr noalias byval([16 x i8]) align 4 dereferenceable(16) %0",
            "ptr noalias noundef dereferenceable_or_null(16) %0",
            "ptr noalias readonly writeonly dereferenceable(16) %0",
            "ptr noalias dereferenceable %0",
            "ptr noalias initializes %0",
        ] {
            assert_eq!(normalize_ptr_param(bad), bad);
        }
    }

    #[test]
    fn body_lines_drop_hints_and_normalize_geps() {
        assert_eq!(
            body("  %4 = ashr exact i32 %3, 16"),
            "  %4 = ashr i32 %3, 16"
        );
        assert_eq!(
            body("  br i1 %15, label %5, label %6, !llvm.loop !6"),
            "  br i1 %15, label %5, label %6"
        );
        assert_eq!(
            body("  %2 = load i32, ptr %0, align 4, !tbaa !12, !alias.scope !9, !noalias !6"),
            "  %2 = load i32, ptr %0, align 4"
        );
        assert_eq!(
            body("  %4 = lshr exact i32 %0, 1"),
            "  %4 = lshr exact i32 %0, 1"
        );
        assert_eq!(
            gep("  %7 = getelementptr inbounds nuw i32, ptr %0, i32 %5"),
            "  %7 = getelementptr inbounds nuw [4 x i8], ptr %0, i32 %5"
        );
        assert_eq!(
            gep("  %8 = getelementptr inbounds i16, ptr %0, i32 %6"),
            "  %8 = getelementptr [2 x i8], ptr %0, i32 %6"
        );
        assert_eq!(
            gep("  %6 = getelementptr inbounds nuw [4 x i32], ptr %0, i32 0, i32 %4"),
            "  %6 = getelementptr inbounds nuw [4 x i8], ptr %0, i32 %4"
        );
        let bad_ptr_stride = "  %6 = getelementptr inbounds nuw ptr, ptr %0, i32 %4";
        assert_eq!(gep(bad_ptr_stride), bad_ptr_stride);
    }
}
