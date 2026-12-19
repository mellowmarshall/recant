//! The gate of the module lines a function depends on (#509). After the
//! module's text passed its rules (`crate::gate_text`: bytes, strings,
//! line kinds, one data layout, one definition per name), every module
//! line a taken function depends on must be one production of [`MODULE`]
//! whole, and LLVM's printing of its tokens ([`check`]): the definition
//! of each global a `getelementptr` or a copy reads (a table), the
//! definition of each panic-argument global (`global` or `panic_location`
//! plus its referenced `@f` file global, #584), each `declare` and
//! `attributes #N` group a function or call depends on (`crate::gate_decl`,
//! #583), and each `#dbg_*` record's `!DILocalVariable` and
//! `!DILocation` metadata nodes (#577, #582). The data layout line is checked by
//! `crate::gate_text` for every function. A `declare` and an attribute
//! group take the module's target's own shapes (#511: `dso_local`, its
//! index type, its `target-cpu` and `target-features`).
//!
//! recant-smt has the same rules, written apart (`llvm_gate_module`).

use crate::gate::{Cur, Gated};
use crate::lex::Tok;
use crate::target::Target;

/// The module productions, in the order they are tried.
pub(crate) const MODULE: [crate::gate::Production; 6] = [
    ("global", false, global),
    ("panic_location", false, panic_location),
    ("panic_vtable", false, panic_vtable),
    ("declare", false, crate::gate_decl::declare),
    ("attributes", false, crate::gate_decl_attr::attributes),
    ("datalayout", false, datalayout),
];

/// The bytes of a string's text as LLVM prints them: a byte from ` ` to
/// `~` but `"` and `\` as itself, `\` as `\\`, any other as `\XX`
/// (upper-case hex).
fn printed_bytes(s: &str) -> Option<usize> {
    let raw = |b: u8| (b' '..=b'~').contains(&b) && b != b'"' && b != b'\\';
    let b = s.as_bytes();
    let (mut i, mut n) = (0, 0);
    while i < b.len() {
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'\\') {
            i += 2;
        } else if b[i] == b'\\' {
            let hex = b.get(i + 1..i + 3)?;
            let up = |d: u8| d.is_ascii_digit() || (b'A'..=b'F').contains(&d);
            let v = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
            if !hex.iter().all(|d| up(*d)) || raw(v) || v == b'\\' {
                return None;
            }
            i += 3;
        } else if raw(b[i]) {
            i += 1;
        } else {
            return None;
        }
        n += 1;
    }
    Some(n)
}

/// `@g = private unnamed_addr|local_unnamed_addr constant [N x i8]
/// c"...", align N`: rustc's constant table, its `N` bytes as LLVM prints
/// them (`dso_local local_unnamed_addr` on RV32IM and Thumbv7em, #511, #2249).
fn global(c: &mut Cur) -> bool {
    let exported = match c.target {
        Target::X86_64 | Target::Aarch64 => "local_unnamed_addr",
        Target::Riscv32 | Target::Thumbv7em => "dso_local local_unnamed_addr",
    };
    let head = c.global()
        && c.p('=')
        && (c.attempt(|c| c.w("private unnamed_addr")) || c.w(exported))
        && c.w("constant")
        && c.p('[');
    let t = c.t;
    let n = match (head, t.get(c.i)) {
        (true, Some(Tok::Int(n))) if c.nat() => n.parse::<usize>().ok(),
        _ => None,
    };
    let body = c.w("x i8") && c.p(']') && c.w("c");
    let bytes = match (body, t.get(c.i)) {
        (true, Some(Tok::Str(s))) => {
            c.i += 1;
            printed_bytes(s)
        }
        _ => None,
    };
    n.is_some() && bytes == n && c.p(',') && c.w("align") && c.pow2()
}

/// `@g = private unnamed_addr constant <{ ptr, [N x i8] }> <{ ptr @f,
/// [N x i8] c"..." }>, align P`: rustc's `core::panic::Location` global (#584).
fn panic_location(c: &mut Cur) -> bool {
    let count = |c: &mut Cur| match c.t.get(c.i).cloned() {
        Some(Tok::Int(s)) if c.nat() => s.parse::<usize>().ok(),
        _ => None,
    };
    let head = c.global()
        && c.p('=')
        && c.w("private unnamed_addr constant")
        && c.p('<')
        && c.p('{')
        && c.w("ptr")
        && c.p(',')
        && c.p('[');
    let n1 = head.then(|| count(c)).flatten();
    let mid = n1.is_some()
        && c.w("x i8")
        && c.p(']')
        && c.p('}')
        && c.p('>')
        && c.p('<')
        && c.p('{')
        && c.w("ptr")
        && c.next(|t| {
            matches!(t, Tok::Global(f) if !f.starts_with("llvm.") && f != "rust_eh_personality")
        })
        && c.p(',')
        && c.p('[');
    let n2 = mid.then(|| count(c)).flatten();
    let tail = n2.is_some() && n1 == n2 && c.w("x i8") && c.p(']') && c.w("c");
    let bytes = match (tail, c.t.get(c.i).cloned()) {
        (true, Some(Tok::Str(s))) => {
            c.i += 1;
            printed_bytes(&s)
        }
        _ => None,
    };
    bytes.is_some() && bytes == n1 && c.p('}') && c.p('>') && c.p(',') && c.w("align") && c.pow2()
}

fn panic_vtable(c: &mut Cur) -> bool {
    let allow_vtable = match c.target {
        Target::X86_64 | Target::Aarch64 => false,
        Target::Riscv32 | Target::Thumbv7em => true,
    };
    allow_vtable
        && c.next(|t| matches!(t, Tok::Global(n) if n.strip_prefix("vtable.").is_some_and(crate::gate_define::number)))
        && c.p('=')
        && c.w("private")
        && c.opt("unnamed_addr")
        && c.w("constant")
        && c.p('<')
        && c.p('{')
        && c.p('[')
        && c.next(|t| matches!(t, Tok::Int(n) if n == "12"))
        && c.w("x i8")
        && c.p(']')
        && c.p(',')
        && c.w("ptr")
        && c.p('}')
        && c.p('>')
        && c.p('<')
        && c.p('{')
        && c.p('[')
        && c.next(|t| matches!(t, Tok::Int(n) if n == "12"))
        && c.w("x i8")
        && c.p(']')
        && c.w("c")
        && c.next(|t| matches!(t, Tok::Str(s) if printed_bytes(s) == Some(12)))
        && c.p(',')
        && c.w("ptr")
        && c.global()
        && c.p('}')
        && c.p('>')
        && c.p(',')
        && c.w("align")
        && c.next(|t| matches!(t, Tok::Int(n) if n == "4"))
}

/// `target datalayout = "..."`, rustc's layout of the module's target.
fn datalayout(c: &mut Cur) -> bool {
    let layout = c.target.layout();
    c.w("target datalayout") && c.p('=') && c.next(|t| matches!(t, Tok::Str(s) if s == layout))
}

/// The module line `text` (after `crate::line::text`) of a module of
/// `target` as production `want` of [`MODULE`], printed as LLVM prints it;
/// else why not.
pub(crate) fn line(text: &str, want: &str, target: Target) -> Result<(), String> {
    match crate::gate::matched(text, &MODULE, target) {
        Ok((p, _)) if p == want => Ok(()),
        Ok((p, _)) => Err(format!("a `{p}` line where a `{want}` line goes: `{text}`")),
        Err(e) => Err(e),
    }
}

/// The module lines function lines `gated` depend on in module `ir` of
/// `target`, each checked ([`line`]): `Err` (the module line, 1-based, and
/// why) at the first that is no allowed production.
pub(crate) fn panic_store_symbol(ir: &str, name: &str, target: Target) -> bool {
    let global = format!("@{name} = ");
    let mut definitions = ir.lines().filter(|line| line.starts_with(&global));
    if let Some(raw) = definitions.next() {
        return definitions.next().is_none()
            && !name.ends_with("5Debug3fmt")
            && crate::line::text(raw)
                .ok()
                .and_then(|t| crate::gate::matched(t, &MODULE, target).ok())
                .is_some_and(|(p, _)| matches!(p, "global" | "panic_location" | "panic_vtable"));
    }
    let linkage = if name.ends_with("5Debug3fmt") {
        "define internal"
    } else if name.ends_with("7Display3fmt") {
        "declare dso_local"
    } else {
        return false;
    };
    if !name.starts_with("_RNvX") {
        return false;
    }
    let prefix = format!("{linkage} noundef zeroext i1 @{name}(");
    ir.lines()
        .filter(|line| line.starts_with(&prefix))
        .filter(|line| linkage == "declare dso_local" || line.ends_with(" {"))
        .filter_map(|line| crate::parse::group(line, prefix.len() - 1))
        .filter(|(params, _)| {
            matches!(crate::parse::parts(params).as_slice(), [a, b] if a.starts_with("ptr ") && b.starts_with("ptr "))
        })
        .count() == 1
}

pub(crate) fn check(
    ir: &str,
    first: usize,
    gated: &[Gated],
    target: Target,
) -> Result<(), (usize, String)> {
    let mut tables: Vec<&str> = Vec::new();
    let mut panic_globals: Vec<(usize, &str)> = Vec::new();
    for (k, (p, toks)) in gated.iter().enumerate() {
        let mut globals = toks.iter().filter_map(|t| match t {
            Tok::Global(n) => Some(n.as_str()),
            _ => None,
        });
        let named = |n: &&str| !n.starts_with("llvm.") && *n != "rust_eh_personality";
        match *p {
            "getelementptr" | "memcpy" | "phi" => tables.extend(globals.filter(named)),
            "panic" if globals.next().is_some() => {
                panic_globals.extend(globals.map(|g| (first + k, g)));
            }
            _ => {}
        }
    }
    let lines: Vec<&str> = ir.lines().collect();
    let defs: std::collections::HashSet<&str> = lines
        .iter()
        .filter_map(|l| l.split_once(" = ").map(|(h, _)| h))
        .filter(|h| h.starts_with('@'))
        .collect();
    for &(line_no, g) in &panic_globals {
        if g.starts_with("llvm.") || !defs.contains(format!("@{g}").as_str()) {
            return Err((
                line_no,
                format!("the panic argument `@{g}` has no definition in the module"),
            ));
        }
    }
    let mut global_lines: Vec<usize> = Vec::new();
    let each = |want: &str, pick: &dyn Fn(&str) -> bool, what: &str, gl: &mut Vec<usize>| {
        for (k, l) in lines.iter().enumerate().filter(|(_, l)| pick(l)) {
            crate::line::text(l)
                .and_then(|t| line(t, want, target))
                .map_err(|e| (k + 1, format!("{what}: {e}")))?;
            gl.push(k);
        }
        Ok::<(), (usize, String)>(())
    };
    for g in &tables {
        let head = format!("@{g} = ");
        each(
            "global",
            &|l| l.starts_with(&head),
            &format!("the definition of `@{g}`"),
            &mut global_lines,
        )?;
    }
    for &(_, g) in &panic_globals {
        let head = format!("@{g} = ");
        let what = format!("the definition of `@{g}`");
        for (k, l) in lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.starts_with(&head))
        {
            let t = crate::line::text(l).map_err(|e| (k + 1, format!("{what}: {e}")))?;
            match crate::gate::matched(t, &MODULE, target) {
                Ok(("panic_location", toks)) => {
                    let f = toks
                        .iter()
                        .filter_map(|tk| match tk {
                            Tok::Global(n) => Some(n.as_str()),
                            _ => None,
                        })
                        .nth(1)
                        .unwrap_or_default();
                    if !defs.contains(format!("@{f}").as_str()) {
                        return Err((
                            k + 1,
                            format!("{what}: `@{f}` has no definition in the module"),
                        ));
                    }
                    let fhead = format!("@{f} = ");
                    each(
                        "global",
                        &|fl| fl.starts_with(&fhead),
                        &format!("the definition of `@{f}`"),
                        &mut global_lines,
                    )?;
                }
                Ok(("panic_vtable", toks)) => {
                    let method = toks
                        .iter()
                        .rev()
                        .find_map(|t| match t {
                            Tok::Global(n) => Some(n.as_str()),
                            _ => None,
                        })
                        .unwrap_or_default();
                    if !lines.iter().any(|l| {
                        l.starts_with("define ") && crate::parse::symbol(l, method).is_some()
                    }) {
                        return Err((
                            k + 1,
                            format!(
                                "{what}: vtable method @{method} has no definition in the module"
                            ),
                        ));
                    }
                }
                Ok(("global", _)) => {}
                Ok((p, _)) => return Err((k + 1, format!("{what}: unexpected `{p}`"))),
                Err(e) => return Err((k + 1, format!("{what}: {e}"))),
            }
            global_lines.push(k);
        }
    }
    crate::gate_decl::check(&lines, first, gated, target, &MODULE)?;
    crate::gate_meta::check(&lines, first, gated, &global_lines)
}
