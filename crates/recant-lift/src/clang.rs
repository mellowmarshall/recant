//! The clang front (#4, #51): C99 compiled by clang for RV32IM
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
//!   group `#N` and a result's `zeroext` or `signext` are dropped (the
//!   result's bits are the same; the extension is the caller's ABI);
//! - the entry block LLVM numbers without a label (`%N`, `N` the number
//!   of unnamed parameters) gets its label line `N:`;
//! - `exact` after `ashr`, `udiv` and `sdiv` is dropped (a poison flag);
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
pub const DROPPED: [&str; 6] = [
    "llvm.loop",
    "tbaa",
    "tbaa.struct",
    "prof",
    "range",
    "noundef",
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
    let at = l.find(" @").unwrap_or(l.len());
    let (mut out, mut offset): (Vec<&str>, usize) = (Vec::new(), 0);
    for w in l.split(' ') {
        let result_ext = offset < at && (w == "zeroext" || w == "signext");
        offset += w.len() + 1;
        if w == "local_unnamed_addr" || result_ext || Some(w) == group {
            continue;
        }
        out.push(w);
    }
    let unnamed = l
        .split(' ')
        .filter_map(|w| w.strip_prefix('%'))
        .map(|w| w.trim_end_matches([',', ')']))
        .filter(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()))
        .count();
    (out.join(" "), unnamed)
}

/// Body line `l` in rustc's shape: `exact` dropped after `ashr`, `udiv`
/// and `sdiv`, and each attachment of [`DROPPED`] at its end.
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
    let (mut text, mut lines) = (Vec::new(), Vec::new());
    let (mut in_body, mut entry) = (false, None);
    for (k, l) in ir.split('\n').enumerate() {
        if let Some(n) = entry.take()
            && !label(l)
        {
            text.push(format!("{n}:"));
            lines.push(k);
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
        text.push(out);
        lines.push(k + 1);
    }
    Ok(Rewritten {
        text: text.join("\n"),
        lines,
    })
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
    use super::{body, define};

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
    fn body_lines_drop_hints_and_poison_flags() {
        assert_eq!(
            body("  %4 = ashr exact i32 %3, 16"),
            "  %4 = ashr i32 %3, 16"
        );
        assert_eq!(
            body("  br i1 %15, label %5, label %6, !llvm.loop !6"),
            "  br i1 %15, label %5, label %6"
        );
        assert_eq!(
            body("  %2 = load i32, ptr %0, align 4, !tbaa !12"),
            "  %2 = load i32, ptr %0, align 4"
        );
        assert_eq!(
            body("  %4 = lshr exact i32 %0, 1"),
            "  %4 = lshr exact i32 %0, 1"
        );
    }
}
