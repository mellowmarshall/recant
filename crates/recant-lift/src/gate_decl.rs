//! Declaration (`declare`) and attribute-group (`attributes #N`) productions
//! and cross-line checks (#509, #583).

use crate::gate::{Cur, Gated, Production, matched};
use crate::lex::Tok;
use crate::target::Target;

const GROUP_WORDS: [&str; 16] = [
    "cold",
    "inlinehint",
    "minsize",
    "mustprogress",
    "nocallback",
    "nocreateundeforpoison",
    "nofree",
    "noinline",
    "norecurse",
    "noreturn",
    "nosync",
    "nounwind",
    "nonlazybind",
    "optsize",
    "speculatable",
    "willreturn",
];

/// A panic `declare` parameter (`crate::gate_module`).
fn declared(c: &mut Cur) -> bool {
    c.attempt(|c| c.index() && c.w("noundef"))
        || c.attempt(|c| c.w("i8 noundef zeroext") && c.range() == Some(8))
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
        || c.attempt(|c| c.w("ptr noundef") && c.opt("nonnull"))
        || c.w("ptr")
}

/// Top-level argument or parameter base types (`i8`, `i32`, `i64`, `ptr`)
/// inside the first `(...)` list of a `call` or `declare`.
fn call_base_types(toks: &[Tok]) -> Vec<&str> {
    let Some(open) = toks.iter().position(|t| *t == Tok::Punct('(')) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut depth = 1usize;
    let mut expect = true;
    for t in &toks[open + 1..] {
        match t {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Tok::Punct(',') if depth == 1 => expect = true,
            Tok::Word(w) if depth == 1 && expect => {
                out.push(w.as_str());
                expect = false;
            }
            _ => {}
        }
    }
    out
}

/// An `@llvm.*` intrinsic declaration after `declare` (#583).
fn intrinsic_declare(c: &mut Cur) -> bool {
    let group = |c: &mut Cur| c.next(|t| matches!(t, Tok::Group(_)));
    let void_intr = |c: &mut Cur| {
        c.w("void")
            && (c.attempt(|c| {
                c.global_is("llvm.assume") && c.p('(') && c.w("i1 noundef") && c.p(')')
            }) || c.attempt(|c| {
                c.global_is("llvm.experimental.noalias.scope.decl")
                    && c.p('(')
                    && c.w("metadata")
                    && c.p(')')
            }) || c.attempt(|c| {
                (c.global_is("llvm.lifetime.start.p0") || c.global_is("llvm.lifetime.end.p0"))
                    && c.p('(')
                    && c.w("ptr captures")
                    && c.p('(')
                    && c.w("none")
                    && c.p(')')
                    && c.p(')')
            }) || c.attempt(|c| {
                c.global_is(c.target.memcpy())
                    && c.p('(')
                    && c.w("ptr noalias writeonly captures")
                    && c.p('(')
                    && c.w("none")
                    && c.p(')')
                    && c.p(',')
                    && c.w("ptr noalias readonly captures")
                    && c.p('(')
                    && c.w("none")
                    && c.p(')')
                    && c.p(',')
                    && c.index()
                    && c.p(',')
                    && c.w("i1 immarg")
                    && c.p(')')
            }) || c.attempt(|c| {
                // `llvm.memset.p0.i64` on every target (#1031)
                let wide = c.attempt(|c| c.global_is("llvm.memset.p0.i64"));
                (wide || c.global_is(c.target.memset()))
                    && c.p('(')
                    && c.w("ptr writeonly captures")
                    && c.p('(')
                    && c.w("none")
                    && c.p(')')
                    && c.p(',')
                    && c.w("i8")
                    && c.p(',')
                    && (if wide { c.w("i64") } else { c.index() })
                    && c.p(',')
                    && c.w("i1 immarg")
                    && c.p(')')
            }))
            && group(c)
    };
    let scmp_intr = |c: &mut Cur| {
        if !(c.w("range") && c.p('(')) {
            return false;
        }
        let Some(w) = c.ty_int().filter(|&w| w > 1) else {
            return false;
        };
        c.next(|t| matches!(t, Tok::Int(s) if s == "-1"))
            && c.p(',')
            && c.next(|t| matches!(t, Tok::Int(s) if s == "2"))
            && c.p(')')
            && c.ty_int() == Some(w)
            && c.global_is(&format!("llvm.scmp.i{w}.i{w}"))
            && c.p('(')
            && c.ty_int() == Some(w)
            && c.p(',')
            && c.ty_int() == Some(w)
            && c.p(')')
            && group(c)
    };
    let val_intr = |c: &mut Cur| {
        let Some(w) = c.ty_int().filter(|&w| w > 1) else {
            return false;
        };
        let Some(name) = c.global_name() else {
            return false;
        };
        let Some((n, flag)) = crate::gate_int::value_intrinsic(&name, w) else {
            return false;
        };
        let mut ok = c.p('(');
        for j in 0..n {
            ok = ok && (j == 0 || c.p(',')) && c.ty_int() == Some(w);
        }
        if flag {
            ok = ok && c.p(',') && c.w("i1 immarg");
        }
        ok && c.p(')') && group(c)
    };
    let overflow_intr = |c: &mut Cur| {
        c.p('{')
            && c.w("i32")
            && c.p(',')
            && c.w("i1")
            && c.p('}')
            && (c.global_is("llvm.sadd.with.overflow.i32")
                || c.global_is("llvm.ssub.with.overflow.i32"))
            && c.p('(')
            && c.w("i32")
            && c.p(',')
            && c.w("i32")
            && c.p(')')
            && group(c)
    };
    let abs128_intr = |c: &mut Cur| {
        c.w("i128")
            && c.global_is("llvm.abs.i128")
            && c.p('(')
            && c.w("i128")
            && c.p(',')
            && c.w("i1 immarg")
            && c.p(')')
            && group(c)
    };
    c.attempt(void_intr)
        || c.attempt(scmp_intr)
        || c.attempt(overflow_intr)
        || c.attempt(abs128_intr)
        || c.attempt(val_intr)
}

/// `declare ...` for an `@llvm.*` intrinsic, `@rust_eh_personality` (x86-64
/// only), or a panic callee (`dso_local` on RV32IM, #511, #583).
pub(crate) fn declare(c: &mut Cur) -> bool {
    let group = |c: &mut Cur| c.next(|t| matches!(t, Tok::Group(_)));
    c.w("declare")
        && (c.attempt(intrinsic_declare)
            || c.attempt(|c| {
                c.target == Target::X86_64
                    && (c.attempt(|c| {
                        c.w("i32")
                            && c.global_is("rust_eh_personality")
                            && c.p('(')
                            && c.w("...")
                            && c.p(')')
                    }) || (c.w("noundef range")
                        && c.p('(')
                        && c.w("i32")
                        && c.next(|t| matches!(t, Tok::Int(s) if s == "0"))
                        && c.p(',')
                        && c.next(|t| matches!(t, Tok::Int(s) if s == "10"))
                        && c.p(')')
                        && c.w("i32")
                        && c.global_is("rust_eh_personality")
                        && c.p('(')
                        && c.w("i32 noundef")
                        && c.p(',')
                        && c.w("i32 noundef")
                        && c.p(',')
                        && c.w("i64 noundef")
                        && c.p(',')
                        && c.w("ptr noundef")
                        && c.p(',')
                        && c.w("ptr noundef")
                        && c.p(')')))
                    && c.w("unnamed_addr")
                    && group(c)
            })
            || {
                let params = (c.target != Target::Riscv32 || c.w("dso_local"))
                    && c.w("void")
                    && c.next(|t| {
                        matches!(t, Tok::Global(n) if !n.starts_with("llvm.") && n != "rust_eh_personality")
                    })
                    && c.p('(')
                    && (c.p(')') || {
                        let mut more = declared(c);
                        while more && c.p(',') {
                            more = declared(c);
                        }
                        more && c.p(')')
                    });
                params && c.w("unnamed_addr") && group(c)
            })
}

fn memory_clause(c: &mut Cur) -> bool {
    let any_mode = |c: &mut Cur| {
        ["none", "read", "write", "readwrite"]
            .iter()
            .any(|m| c.w(m))
    };
    if !(c.w("memory") && c.p('(')) {
        return false;
    }
    if c.attempt(|c| c.w("none") && c.p(')')) {
        return true;
    }
    let mut any = ["read", "write", "readwrite"].iter().any(|m| c.w(m));
    for loc in ["argmem", "inaccessiblemem", "target_mem"] {
        if c.attempt(|c| (!any || c.p(',')) && c.w(loc) && c.p(':') && any_mode(c)) {
            any = true;
        }
    }
    any && c.p(')')
}

fn group_strings(target: Target) -> [(&'static str, &'static str); 2] {
    match target {
        Target::X86_64 => [("probe-stack", "inline-asm"), ("target-cpu", "x86-64")],
        Target::Riscv32 => [
            ("target-cpu", "generic-rv32"),
            ("target-features", "+m,+zmmul,+forced-atomics"),
        ],
    }
}

/// `attributes #N = { <non-empty ordered attributes> }` (#583).
pub(crate) fn attributes(c: &mut Cur) -> bool {
    let head = c.w("attributes") && c.next(|t| matches!(t, Tok::Group(_))) && c.p('=') && c.p('{');
    if !head {
        return false;
    }
    let mark = c.i;
    for w in GROUP_WORDS {
        if w == "nonlazybind" && c.target != Target::X86_64 {
            continue;
        }
        c.opt(w);
    }
    c.attempt(memory_clause);
    if c.target == Target::X86_64 {
        c.opt("uwtable");
    }
    for (k, v) in group_strings(c.target) {
        c.attempt(|c| {
            c.next(|t| matches!(t, Tok::Str(s) if s == k))
                && c.p('=')
                && c.next(|t| matches!(t, Tok::Str(s) if s == v))
        });
    }
    c.i > mark && c.p('}')
}

fn panic_word(w: &str, target: Target) -> bool {
    matches!(w, "cold" | "minsize" | "noinline" | "noreturn" | "optsize")
        || (target == Target::X86_64 && matches!(w, "nonlazybind" | "uwtable"))
        || (target == Target::Riscv32 && w == "nounwind")
}

fn panic_group_allows(toks: &[Tok], target: Target) -> bool {
    toks[4..toks.len() - 1].iter().all(|t| match t {
        Tok::Word(w) => panic_word(w, target),
        _ => true,
    })
}

fn argmem_allows_write(toks: &[Tok]) -> bool {
    let Some(mi) = toks
        .iter()
        .position(|t| matches!(t, Tok::Word(w) if w == "memory"))
    else {
        return true;
    };
    let rest = &toks[mi + 2..];
    let end = rest
        .iter()
        .position(|t| *t == Tok::Punct(')'))
        .unwrap_or(rest.len());
    let inner = &rest[..end];
    if let Some(aj) = inner
        .iter()
        .position(|t| matches!(t, Tok::Word(w) if w == "argmem"))
    {
        return matches!(inner.get(aj + 2), Some(Tok::Word(m)) if m == "write" || m == "readwrite");
    }
    matches!(inner.first(), Some(Tok::Word(m)) if m == "write" || m == "readwrite")
}

/// Check the declaration and attribute group of each intrinsic the panic
/// pass drops with its line (`crate::panic_alloca`: a panic block's
/// lifetime markers, #991): `body` the function's lines as written, `kept`
/// its lines after the pass, one for one. `llvm-as` reads a dropped line's
/// `declare` as it reads a kept one's, so the gate does too.
pub(crate) fn dropped(
    ir: &str,
    first: usize,
    body: &[&str],
    kept: &[String],
    target: Target,
) -> Result<(), (usize, String)> {
    let mut gated: Vec<Gated> = Vec::new();
    for (k, (raw, now)) in body.iter().zip(kept).enumerate() {
        if now == raw {
            continue;
        }
        let (_, toks) = crate::line::text(raw)
            .and_then(crate::lex::lex)
            .map_err(|e| (first + k, e))?;
        if matches!(toks.first(), Some(Tok::Word(w)) if w == "store") {
            for name in toks.iter().filter_map(|t| match t {
                Tok::Global(name) => Some(name.as_str()),
                _ => None,
            }) {
                if !crate::gate_module::panic_store_symbol(ir, name, target) {
                    return Err((first + k, format!("invalid panic store symbol @{name}")));
                }
            }
        }
        let intrinsics: Vec<Tok> = toks
            .into_iter()
            .filter(|t| matches!(t, Tok::Global(n) if n.starts_with("llvm.")))
            .collect();
        if !intrinsics.is_empty() {
            gated.push(("lifetime", intrinsics));
        }
    }
    let lines: Vec<&str> = ir.lines().collect();
    check(&lines, first, &gated, target, &crate::gate_module::MODULE)
}

/// Check every declaration and attribute group `gated` depends on (#583).
pub(crate) fn check(
    lines: &[&str],
    first: usize,
    gated: &[Gated],
    target: Target,
    table: &[Production],
) -> Result<(), (usize, String)> {
    let gate_line =
        |k: usize, raw: &str, want: &str, what: &str| -> Result<Vec<Tok>, (usize, String)> {
            if crate::gate_meta::has_tail(raw) {
                return Err((
                    k + 1,
                    format!("{what}: a metadata attachment on a `{want}` line"),
                ));
            }
            let t = crate::line::text(raw).map_err(|e| (k + 1, format!("{what}: {e}")))?;
            match matched(t, table, target) {
                Ok((p, toks)) if p == want => Ok(toks),
                Ok((p, _)) => Err((
                    k + 1,
                    format!("{what}: a `{p}` line where a `{want}` line goes: `{t}`"),
                )),
                Err(e) => Err((k + 1, format!("{what}: {e}"))),
            }
        };
    let gate_group = |g: &str, what: &str, panic_only: bool, writable: bool| {
        for (ak, al) in lines.iter().enumerate() {
            if crate::gate_text::module_def_is(al, "attributes", g) {
                let toks = gate_line(ak, al, "attributes", what)?;
                if panic_only && !panic_group_allows(&toks, target) {
                    return Err((ak + 1, format!("{what}: non-panic attribute in `{g}`")));
                }
                if writable && !argmem_allows_write(&toks) {
                    return Err((
                        ak + 1,
                        format!(
                            "{what}: `memory` without `argmem: write` on a `writable` parameter"
                        ),
                    ));
                }
            }
        }
        Ok(())
    };
    let gate_callee = |sym: &str,
                       panic_only: bool,
                       want_types: Option<&[&str]>|
     -> Result<bool, (usize, String)> {
        let key = format!("@{sym}");
        let what = format!("the declaration of `@{sym}`");
        let mut seen = false;
        for (k, l) in lines.iter().enumerate() {
            if crate::gate_text::module_def_is(l, "declare", &key) {
                seen = true;
                let toks = gate_line(k, l, "declare", &what)?;
                if let Some(want) = want_types
                    && call_base_types(&toks) != want
                {
                    return Err((
                        k + 1,
                        format!("{what}: parameter types do not match the call"),
                    ));
                }
                for g in toks.iter().filter_map(|t| match t {
                    Tok::Group(n) => Some(format!("#{n}")),
                    _ => None,
                }) {
                    let gwhat = format!("the attribute group `{g}` of `@{sym}`");
                    gate_group(&g, &gwhat, panic_only, false)?;
                }
            }
        }
        Ok(seen)
    };
    for (p, toks) in gated {
        let mut globals = toks.iter().filter_map(|t| match t {
            Tok::Global(n) => Some(n.as_str()),
            _ => None,
        });
        match *p {
            "define" => {
                let fn_name = globals.next().unwrap_or_default();
                if globals.any(|g| g == "rust_eh_personality")
                    && !gate_callee("rust_eh_personality", false, None)?
                {
                    return Err((
                        first,
                        "the personality `@rust_eh_personality` has no declaration in the module"
                            .to_string(),
                    ));
                }
                let writable = toks
                    .iter()
                    .any(|t| matches!(t, Tok::Word(w) if w == "writable"));
                if let Some(g) = toks.iter().find_map(|t| match t {
                    Tok::Group(n) => Some(format!("#{n}")),
                    _ => None,
                }) {
                    let gwhat = format!("the attribute group `{g}` of `@{fn_name}`");
                    gate_group(&g, &gwhat, false, writable)?;
                }
            }
            "intrinsic" | "memcpy" | "memset" | "lifetime" | "assume" | "scope" => {
                for intr in globals.filter(|g| g.starts_with("llvm.")) {
                    gate_callee(intr, false, None)?;
                }
            }
            "panic" => {
                if let Some(cal) = globals.next() {
                    if !cal.starts_with("llvm.") && cal != "rust_eh_personality" {
                        let types = call_base_types(toks);
                        gate_callee(cal, true, Some(&types))?;
                    }
                    if let Some(g) = toks.iter().find_map(|t| match t {
                        Tok::Group(n) => Some(format!("#{n}")),
                        _ => None,
                    }) {
                        let gwhat = format!("the attribute group `{g}` of call to `@{cal}`");
                        gate_group(&g, &gwhat, true, false)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
