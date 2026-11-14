//! The gate of the module lines a function depends on (#509). After the
//! module's text passed its rules (`crate::gate_text`: bytes, strings,
//! line kinds, one data layout, one definition per name), every module
//! line a taken function depends on must be one production of [`MODULE`]
//! whole, and LLVM's printing of its tokens ([`check`]): the definition
//! of each global a `getelementptr` or a copy reads (a table), the
//! `declare` of each function a panic calls, and the attribute group that
//! `declare` names (its `noreturn`). The data layout line is checked by
//! `crate::gate_text` for every function.
//!
//! recant-smt has the same rules, written apart (`llvm_gate_module`).

use crate::gate::{Cur, Gated};
use crate::lex::Tok;

/// The module productions, in the order they are tried.
pub(crate) const MODULE: [crate::gate::Production; 4] = [
    ("global", false, global),
    ("declare", false, declare),
    ("attributes", false, attributes),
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
/// them.
fn global(c: &mut Cur) -> bool {
    let head = c.global()
        && c.p('=')
        && (c.w("private unnamed_addr") || c.w("local_unnamed_addr"))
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

/// A `declare` parameter: `i64 noundef`, `ptr noundef nonnull`, or `ptr
/// noalias nofree noundef [nonnull] readonly [align N]
/// captures(address, read_provenance) [dereferenceable(N)]`.
fn declared(c: &mut Cur) -> bool {
    c.attempt(|c| c.w("i64 noundef"))
        || c.attempt(|c| c.w("ptr noundef nonnull"))
        || c.attempt(|c| {
            c.w("ptr noalias nofree noundef")
                && c.opt("nonnull")
                && c.w("readonly")
                && {
                    c.attempt(|c| c.w("align") && c.pow2());
                    c.w("captures")
                }
                && c.p('(')
                && c.w("address")
                && c.p(',')
                && c.w("read_provenance")
                && c.p(')')
                && {
                    c.attempt(|c| c.wn("dereferenceable"));
                    true
                }
        })
}

/// `declare void @f(P, ...) unnamed_addr #N`.
fn declare(c: &mut Cur) -> bool {
    let params = c.w("declare void")
        && c.global()
        && c.p('(')
        && (c.p(')') || {
            let mut more = declared(c);
            while more && c.p(',') {
                more = declared(c);
            }
            more && c.p(')')
        });
    params && c.w("unnamed_addr") && c.next(|t| matches!(t, Tok::Group(_)))
}

/// The words of an attribute group, in the order LLVM prints them.
const GROUP_WORDS: [&str; 7] = [
    "cold",
    "minsize",
    "noinline",
    "noreturn",
    "nonlazybind",
    "optsize",
    "uwtable",
];

/// The string attributes of an attribute group, in order.
const GROUP_STRINGS: [(&str, &str); 2] = [("probe-stack", "inline-asm"), ("target-cpu", "x86-64")];

/// `attributes #N = { words "k"="v" ... }`.
fn attributes(c: &mut Cur) -> bool {
    let head = c.w("attributes") && c.next(|t| matches!(t, Tok::Group(_))) && c.p('=') && c.p('{');
    head && {
        for w in GROUP_WORDS {
            c.opt(w);
        }
        for (k, v) in GROUP_STRINGS {
            c.attempt(|c| {
                c.next(|t| *t == Tok::Str(k.into()))
                    && c.p('=')
                    && c.next(|t| *t == Tok::Str(v.into()))
            });
        }
        c.p('}')
    }
}

/// The byte order rustc's x86-64 modules state (little-endian).
pub(crate) const DATALAYOUT: &str =
    "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

/// `target datalayout = "..."`, rustc's x86-64 layout.
fn datalayout(c: &mut Cur) -> bool {
    c.w("target datalayout") && c.p('=') && c.next(|t| *t == Tok::Str(DATALAYOUT.into()))
}

/// The module line `text` (after `crate::line::text`) as production
/// `want` of [`MODULE`], printed as LLVM prints it; else why not.
pub(crate) fn line(text: &str, want: &str) -> Result<(), String> {
    match crate::gate::matched(text, &MODULE) {
        Ok((p, _)) if p == want => Ok(()),
        Ok((p, _)) => Err(format!("a `{p}` line where a `{want}` line goes: `{text}`")),
        Err(e) => Err(e),
    }
}

/// The module lines function lines `gated` depend on, each checked
/// ([`line`]): `Err` (the module line, 1-based, and why) at the first that
/// is no allowed production.
pub(crate) fn check(ir: &str, gated: &[Gated]) -> Result<(), (usize, String)> {
    let mut tables: Vec<&str> = Vec::new();
    let mut callees: Vec<&str> = Vec::new();
    for (p, toks) in gated {
        let globals = toks.iter().filter_map(|t| match t {
            Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality" => {
                Some(n.as_str())
            }
            _ => None,
        });
        match *p {
            "getelementptr" | "memcpy" => tables.extend(globals),
            "panic" => callees.extend(globals.take(1)),
            _ => {}
        }
    }
    let lines: Vec<&str> = ir.lines().collect();
    let each = |want: &str, pick: &dyn Fn(&str) -> bool, what: &str| {
        for (k, l) in lines.iter().enumerate().filter(|(_, l)| pick(l)) {
            crate::line::text(l)
                .and_then(|t| line(t, want))
                .map_err(|e| (k + 1, format!("{what}: {e}")))?;
        }
        Ok::<(), (usize, String)>(())
    };
    for g in &tables {
        let head = format!("@{g} = ");
        each(
            "global",
            &|l| l.starts_with(&head),
            &format!("the definition of `@{g}`"),
        )?;
    }
    for f in &callees {
        let pick = |l: &str| l.starts_with("declare ") && l.contains(f);
        each("declare", &pick, &format!("the declaration of `@{f}`"))?;
        for (_, l) in lines.iter().enumerate().filter(|(_, l)| pick(l)) {
            let groups = l.rsplit(')').next().unwrap_or_default().split_whitespace();
            for g in groups.filter(|g| g.starts_with('#')) {
                let named = |a: &str| {
                    a.starts_with("attributes ")
                        && a.match_indices(g).any(|(i, _)| {
                            !a[i + g.len()..].starts_with(|d: char| d.is_ascii_digit())
                        })
                };
                each(
                    "attributes",
                    &named,
                    &format!("the attribute group `{g}` of `@{f}`"),
                )?;
            }
        }
    }
    Ok(())
}
