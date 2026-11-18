//! The gate of the module lines a function depends on (#509). After the
//! module's text passed its rules (`crate::gate_text`: bytes, strings,
//! line kinds, one data layout, one definition per name), every module
//! line a taken function depends on must be one production of [`MODULE`]
//! whole, and LLVM's printing of its tokens ([`check`]): the definition
//! of each global a `getelementptr` or a copy reads (a table), the
//! definition of each panic-argument global (`global` or `panic_location`
//! plus its referenced `@f` file global, #584), the `declare` of each
//! function a panic calls and the attribute group that `declare` names
//! (its `noreturn`), and each `#dbg_*` record's `!DILocalVariable` and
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
pub(crate) const MODULE: [crate::gate::Production; 5] = [
    ("global", false, global),
    ("panic_location", false, panic_location),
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
/// them (`dso_local local_unnamed_addr` on RV32IM, #511).
fn global(c: &mut Cur) -> bool {
    let exported = match c.target {
        Target::X86_64 => "local_unnamed_addr",
        Target::Riscv32 => "dso_local local_unnamed_addr",
    };
    let head = c.global()
        && c.p('=')
        && (c.w("private unnamed_addr") || c.w(exported))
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

/// A `declare` parameter: `IX noundef` (`IX` the target's index type),
/// `ptr noundef nonnull`, or `ptr noalias nofree noundef [nonnull]
/// readonly [align N] captures(address, read_provenance)
/// [dereferenceable(N)]`.
fn declared(c: &mut Cur) -> bool {
    c.attempt(|c| c.index() && c.w("noundef"))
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

/// `declare void @f(P, ...) unnamed_addr #N`; `declare dso_local void`
/// on RV32IM.
fn declare(c: &mut Cur) -> bool {
    let local = |c: &mut Cur| c.target != Target::Riscv32 || c.w("dso_local");
    let params = c.w("declare")
        && local(c)
        && c.w("void")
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

/// The words of an attribute group on `target`, in the order LLVM prints
/// them.
fn group_words(target: Target) -> &'static [&'static str] {
    match target {
        Target::X86_64 => &[
            "cold",
            "minsize",
            "noinline",
            "noreturn",
            "nonlazybind",
            "optsize",
            "uwtable",
        ],
        Target::Riscv32 => &[
            "cold", "minsize", "noinline", "noreturn", "nounwind", "optsize",
        ],
    }
}

/// The string attributes of an attribute group on `target`, in order.
fn group_strings(target: Target) -> [(&'static str, &'static str); 2] {
    match target {
        Target::X86_64 => [("probe-stack", "inline-asm"), ("target-cpu", "x86-64")],
        Target::Riscv32 => [
            ("target-cpu", "generic-rv32"),
            ("target-features", "+m,+forced-atomics"),
        ],
    }
}

/// `attributes #N = { words "k"="v" ... }`.
fn attributes(c: &mut Cur) -> bool {
    let head = c.w("attributes") && c.next(|t| matches!(t, Tok::Group(_))) && c.p('=') && c.p('{');
    head && {
        for w in group_words(c.target) {
            c.opt(w);
        }
        for (k, v) in group_strings(c.target) {
            c.attempt(|c| {
                c.next(|t| *t == Tok::Str(k.into()))
                    && c.p('=')
                    && c.next(|t| *t == Tok::Str(v.into()))
            });
        }
        c.p('}')
    }
}

/// `target datalayout = "..."`, rustc's layout of the module's target.
fn datalayout(c: &mut Cur) -> bool {
    let layout = c.target.layout();
    c.w("target datalayout") && c.p('=') && c.next(|t| *t == Tok::Str(layout.into()))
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

/// Is metadata definition `rhs` (uncommented, trimmed) `[distinct ]<head>(non-empty)`?
fn di_node(rhs: &str, head: &str) -> bool {
    let s = rhs.strip_prefix("distinct ").map_or(rhs, str::trim_start);
    let Some(rest) = s.strip_prefix(head).and_then(|r| r.strip_prefix('(')) else {
        return false;
    };
    let (mut q, mut d) = (false, 1usize);
    rest.bytes()
        .position(|b| {
            match b {
                b'"' => q = !q,
                b'(' if !q => d += 1,
                b')' if !q => d -= 1,
                _ => {}
            }
            d == 0
        })
        .is_some_and(|i| !rest[..i].trim().is_empty() && i + 1 == rest.len())
}

/// The module lines function lines `gated` depend on in module `ir` of
/// `target`, each checked ([`line`]): `Err` (the module line, 1-based, and
/// why) at the first that is no allowed production.
pub(crate) fn check(
    ir: &str,
    first: usize,
    gated: &[Gated],
    target: Target,
) -> Result<(), (usize, String)> {
    let mut tables: Vec<&str> = Vec::new();
    let mut callees: Vec<&str> = Vec::new();
    let mut panic_globals: Vec<(usize, &str)> = Vec::new();
    let mut debug_metas: Vec<(usize, &str, &str)> = Vec::new();
    for (k, (p, toks)) in gated.iter().enumerate() {
        let mut globals = toks.iter().filter_map(|t| match t {
            Tok::Global(n) => Some(n.as_str()),
            _ => None,
        });
        let named = |n: &&str| !n.starts_with("llvm.") && *n != "rust_eh_personality";
        match *p {
            "getelementptr" | "memcpy" => tables.extend(globals.filter(named)),
            "panic" => {
                if let Some(c) = globals.next() {
                    if named(&c) {
                        callees.push(c);
                    }
                    panic_globals.extend(globals.map(|g| (first + k, g)));
                }
            }
            "debug" => {
                let mut metas = toks.iter().filter_map(|t| match t {
                    Tok::Meta(n) if crate::gate_define::number(n) => Some(n.as_str()),
                    _ => None,
                });
                for kind in ["!DILocalVariable", "!DILocation"] {
                    if let Some(m) = metas.next() {
                        debug_metas.push((first + k, m, kind));
                    }
                }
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
    let meta_defs: std::collections::HashMap<&str, &str> = lines
        .iter()
        .filter(|l| l.starts_with('!'))
        .filter_map(|l| crate::gate_text::uncommented(l).split_once('='))
        .map(|(h, r)| (h.trim_end(), r.trim()))
        .collect();
    for &(line_no, g) in &panic_globals {
        if g.starts_with("llvm.") || !defs.contains(format!("@{g}").as_str()) {
            return Err((
                line_no,
                format!("the panic argument `@{g}` has no definition in the module"),
            ));
        }
    }
    for (line_no, m, kind) in debug_metas {
        match meta_defs.get(format!("!{m}").as_str()) {
            None => {
                return Err((
                    line_no,
                    format!("the debug record metadata `!{m}` has no definition in the module"),
                ));
            }
            Some(rhs) if !di_node(rhs, kind) => {
                return Err((
                    line_no,
                    format!("the debug record metadata `!{m}` is not a `{kind}`"),
                ));
            }
            Some(_) => {}
        }
    }
    let each = |want: &str, pick: &dyn Fn(&str) -> bool, what: &str| {
        for (k, l) in lines.iter().enumerate().filter(|(_, l)| pick(l)) {
            crate::line::text(l)
                .and_then(|t| line(t, want, target))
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
                    )?;
                }
                Ok(("global", _)) => {}
                Ok((p, _)) => return Err((k + 1, format!("{what}: unexpected `{p}`"))),
                Err(e) => return Err((k + 1, format!("{what}: {e}"))),
            }
        }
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
