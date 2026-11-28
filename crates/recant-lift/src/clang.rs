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
//!   (`crate::clang_ptr`) to match `crate::gate_define::PTR_ATTRIBUTES`
//!   without ever inventing `noalias` or `dereferenceable` or dropping
//!   unknown attributes;
//! - the entry block LLVM numbers without a label (`%N`, `N` the number
//!   of unnamed parameters) gets its label line `N:`;
//! - `exact` after `ashr`, `udiv` and `sdiv` is dropped (a poison flag);
//! - module-level `%struct.Name = type { ... }` declarations are parsed
//!   under RV32IM ABI alignment (`crate::clang_struct`) and omitted from
//!   the rewritten module text;
//! - referenced `static const` integer-array globals (`[N x i8|i16|i32]`,
//!   `c"..."`, `zeroinitializer`) are normalized (`crate::clang_const`) to
//!   little-endian `private unnamed_addr constant [B x i8] c"...", align A`,
//!   failing closed on mutable, external, float/pointer, or malformed globals;
//! - entry-block fixed integer-array `alloca`s and 2-argument
//!   `llvm.lifetime.{start,end}.p0` calls/declarations are normalized
//!   (`crate::clang_local`) to `[B x i8]` and 1-argument lifetime calls,
//!   failing closed on non-entry, VLA, misaligned, or escaping `alloca`s;
//! - loops whose counter runs from 0 by 1 to a run-time bound clamped to a
//!   `[static restrict CAP]` capacity (`umin(n, CAP)`) are rewritten
//!   (`crate::clang_bound`) into `CAP` passes that hold their carried values
//!   past the bound, failing closed on an unclamped bound, a clamp above the
//!   capacity, or a counter that can wrap;
//! - constant-trip-count natural loops indexing `getelementptr` by a loop
//!   control value or stepped `phi ptr` are folded (`crate::clang_fold`)
//!   into constant-offset accesses;
//! - scalar, fixed-array, `@const_global`, and `%struct.T` `getelementptr`
//!   forms are normalized (`crate::clang_gep`) into canonical `i8` / `[K x i8]`
//!   shapes accepted by `crate::gate_mem`, failing closed on unsupported
//!   struct layouts, non-zero first index, mismatched constant-global element
//!   widths, or out-of-bounds indices;
//!   `static` C helpers are supported when `clang -O1` inlines them into
//!   the target function (surviving calls fail closed in the strict gate);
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
                    crate::clang_ptr::normalize_ptr_param(p)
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

/// Body line `l` with `exact` dropped after `ashr`, `udiv` and `sdiv`, and each
/// attachment of [`DROPPED`] at its end dropped.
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
            None => return s,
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
    let mut structs = crate::clang_struct::StructTable::parse(ir)?;
    let consts = crate::clang_const::ConstTable::parse(ir)?;
    let mut rows: Vec<(usize, String)> = Vec::new();
    let (mut in_body, mut entry) = (false, None);
    for (k, l) in ir.split('\n').enumerate() {
        let line_no = k + 1;
        if let Some(n) = entry.take()
            && !label(l)
        {
            rows.push((k, format!("{n}:")));
        }
        if !in_body && structs.is_decl_line(line_no) {
            continue;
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
        } else if l.starts_with("declare void @llvm.lifetime.") {
            crate::clang_local::normalize_lifetime_declare(l)
        } else {
            l.to_string()
        };
        rows.push((line_no, out));
    }
    let want = format!("@{name}");
    if let Some(start) = rows
        .iter()
        .position(|(_, l)| crate::gate_text::module_def_is(l, "define", &want))
        && let Some(rel_end) = rows[start..].iter().position(|(_, l)| l == "}")
    {
        let end = start + rel_end;
        let head = rows[start].1.clone();
        let mut body_rows = rows[start + 1..end].to_vec();
        let allocas = crate::clang_local::normalize_allocas(&mut body_rows)?;
        crate::clang_bound::predicate(&head, &mut body_rows)?;
        let should_fold = head.contains("(ptr ")
            || head.contains(", ptr ")
            || !allocas.is_empty()
            || body_rows
                .iter()
                .any(|(_, l)| l.contains(" = getelementptr "));
        if should_fold && let Some(folded) = crate::clang_fold::fold(&head, &body_rows)? {
            body_rows = folded;
        }
        crate::clang_local::normalize_lifetimes_and_check_escapes(&mut body_rows, &allocas, ir)?;
        let const_replacements = consts.used_in_body(&body_rows)?;
        crate::clang_gep::rewrite_body(&head, &mut body_rows, &mut structs, &allocas, &consts)?;
        rows.splice(start + 1..end, body_rows);
        if !const_replacements.is_empty() {
            for (line_no, text) in &mut rows {
                if let Some(norm) = const_replacements.get(line_no)
                    && text.starts_with('@')
                {
                    *text = norm.clone();
                }
            }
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

/// Normalize host/scratch paths in LLVM module headers and `!DIFile` entries
/// and strip a leading Playbook §4 `; GENERATED from ...` marker line while
/// keeping all instructions, attributes, metadata, and checksums intact.
pub fn normalize_ir(ir: &str) -> String {
    let mut lines = ir.lines().peekable();
    if lines
        .peek()
        .is_some_and(|l| l.starts_with("; GENERATED from "))
    {
        lines.next();
    }
    lines
        .map(|l| {
            if l.starts_with("; ModuleID = ") {
                "; ModuleID = <path>".to_string()
            } else if l.starts_with("source_filename = ") {
                "source_filename = \"<path>\"".to_string()
            } else if let Some((head, tail)) = l.split_once("!DIFile(filename: \"")
                && let Some((_, rest)) = tail.split_once("\", directory: \"")
                && let Some((_, after_dir)) = rest.split_once('"')
            {
                format!("{head}!DIFile(filename: \"<path>\", directory: \"<dir>\"{after_dir}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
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
    use super::{body, define, normalize_ir};

    #[test]
    fn normalize_ir_strips_marker_and_paths_only() {
        let with_marker = "\
; GENERATED from crates/recant-lift/tests/data/clang_c99/refused.c (sha256=abc, flags=-g) by crates/recant-lift (recant-clang-ir); do not edit
; ModuleID = 'refused.c'
source_filename = \"refused.c\"
!1 = !DIFile(filename: \"refused.c\", directory: \".\", checksumkind: CSK_MD5, checksum: \"deadbeef\")
define i32 @f() { ret i32 0 }";
        let raw = "\
; ModuleID = '/tmp/scratch/rg.c'
source_filename = \"/tmp/scratch/rg.c\"
!1 = !DIFile(filename: \"rg.c\", directory: \"/tmp/scratch\", checksumkind: CSK_MD5, checksum: \"deadbeef\")
define i32 @f() { ret i32 0 }";
        assert_eq!(normalize_ir(with_marker), normalize_ir(raw));
        assert!(normalize_ir(with_marker).contains("checksum: \"deadbeef\""));
        assert!(!normalize_ir(with_marker).contains("GENERATED"));
    }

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
    fn body_lines_drop_hints_and_poison_exact() {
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
    }
}
