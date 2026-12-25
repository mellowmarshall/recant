//! Declaration (`declare`) production and cross-line checks for declarations
//! and attribute groups (#509, #583).

use crate::gate::{Cur, Gated, Production, matched};
use crate::gate_decl_attr::{argmem_allows_write, panic_group_allows};
use crate::gate_index::ModuleIndex;
use crate::lex::Tok;
use crate::target::Target;
use std::collections::{HashMap, HashSet};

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
/// and AArch64), or a panic callee (`dso_local` on RV32IM and Thumbv7em, #511,
/// #583, #1129, #2249).
pub(crate) fn declare(c: &mut Cur) -> bool {
    let group = |c: &mut Cur| c.next(|t| matches!(t, Tok::Group(_)));
    let allow_personality = match c.target {
        Target::X86_64 | Target::Aarch64 => true,
        Target::Riscv32 | Target::Thumbv7em => false,
    };
    let require_dso_local = match c.target {
        Target::X86_64 | Target::Aarch64 => false,
        Target::Riscv32 | Target::Thumbv7em => true,
    };
    c.w("declare")
        && (c.attempt(intrinsic_declare)
            || c.attempt(|c| {
                allow_personality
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
                let params = (!require_dso_local || c.w("dso_local"))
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

/// Check the declaration and attribute group of each intrinsic the panic
/// pass drops with its line (`crate::panic_alloca`: a panic block's
/// lifetime markers, #991): `body` the function's lines as written, `kept`
/// its lines after the pass, one for one. `llvm-as` reads a dropped line's
/// `declare` as it reads a kept one's, so the gate does too.
pub(crate) fn dropped(
    index: &ModuleIndex<'_>,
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
                if !crate::gate_module::panic_store_symbol(index, name, target) {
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
    if gated.is_empty() {
        return Ok(());
    }
    check(index, first, &gated, target, &crate::gate_module::MODULE)
}

type CalleeKey<'g> = (&'g str, bool, Option<Vec<&'g str>>);

struct Checker<'m, 'ir, 'g, 't> {
    index: &'m ModuleIndex<'ir>,
    target: Target,
    table: &'t [Production],
    seen_groups: HashSet<(usize, bool, bool)>,
    seen_callees: HashMap<CalleeKey<'g>, bool>,
}

impl<'g> Checker<'_, '_, 'g, '_> {
    fn gate_line(
        &self,
        k: usize,
        raw: &str,
        want: &str,
        what: &str,
    ) -> Result<Vec<Tok>, (usize, String)> {
        if crate::gate_meta::has_tail(raw) {
            return Err((
                k + 1,
                format!("{what}: a metadata attachment on a `{want}` line"),
            ));
        }
        let t = crate::line::text(raw).map_err(|e| (k + 1, format!("{what}: {e}")))?;
        match matched(t, self.table, self.target) {
            Ok((p, toks)) if p == want => Ok(toks),
            Ok((p, _)) => Err((
                k + 1,
                format!("{what}: a `{p}` line where a `{want}` line goes: `{t}`"),
            )),
            Err(e) => Err((k + 1, format!("{what}: {e}"))),
        }
    }

    fn gate_group(
        &mut self,
        num: &str,
        what: &str,
        panic_only: bool,
        writable: bool,
    ) -> Result<(), (usize, String)> {
        let Some(ak) = self.index.attr(num) else {
            return Ok(());
        };
        let key = (ak, panic_only, writable);
        if self.seen_groups.contains(&key) {
            return Ok(());
        }
        let al = self.index.lines()[ak];
        let toks = self.gate_line(ak, al, "attributes", what)?;
        if panic_only && !panic_group_allows(&toks, self.target) {
            return Err((ak + 1, format!("{what}: non-panic attribute in `#{num}`")));
        }
        if writable && !argmem_allows_write(&toks) {
            return Err((
                ak + 1,
                format!("{what}: `memory` without `argmem: write` on a `writable` parameter"),
            ));
        }
        self.seen_groups.insert(key);
        Ok(())
    }

    fn gate_callee(
        &mut self,
        sym: &'g str,
        panic_only: bool,
        want_types: Option<Vec<&'g str>>,
    ) -> Result<bool, (usize, String)> {
        let key = (sym, panic_only, want_types);
        if let Some(&seen) = self.seen_callees.get(&key) {
            return Ok(seen);
        }
        let seen = if let Some(k) = self.index.declare(sym) {
            let l = self.index.lines()[k];
            let what = format!("the declaration of `@{sym}`");
            let toks = self.gate_line(k, l, "declare", &what)?;
            if let Some(want) = key.2.as_deref()
                && call_base_types(&toks) != want
            {
                return Err((
                    k + 1,
                    format!("{what}: parameter types do not match the call"),
                ));
            }
            for n in toks.iter().filter_map(|t| match t {
                Tok::Group(n) => Some(n.as_str()),
                _ => None,
            }) {
                let gwhat = format!("the attribute group `#{n}` of `@{sym}`");
                self.gate_group(n, &gwhat, panic_only, false)?;
            }
            true
        } else {
            false
        };
        self.seen_callees.insert(key, seen);
        Ok(seen)
    }
}

/// Check every declaration and attribute group `gated` depends on (#583).
pub(crate) fn check(
    index: &ModuleIndex<'_>,
    first: usize,
    gated: &[Gated],
    target: Target,
    table: &[Production],
) -> Result<(), (usize, String)> {
    let mut checker = Checker {
        index,
        target,
        table,
        seen_groups: HashSet::new(),
        seen_callees: HashMap::new(),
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
                    && !checker.gate_callee("rust_eh_personality", false, None)?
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
                if let Some(n) = toks.iter().find_map(|t| match t {
                    Tok::Group(n) => Some(n.as_str()),
                    _ => None,
                }) {
                    let gwhat = format!("the attribute group `#{n}` of `@{fn_name}`");
                    checker.gate_group(n, &gwhat, false, writable)?;
                }
            }
            "intrinsic" | "memcpy" | "memset" | "lifetime" | "assume" | "scope" => {
                for intr in globals.filter(|g| g.starts_with("llvm.")) {
                    checker.gate_callee(intr, false, None)?;
                }
            }
            "panic" => {
                if let Some(cal) = globals.next() {
                    if !cal.starts_with("llvm.") && cal != "rust_eh_personality" {
                        let types = call_base_types(toks);
                        checker.gate_callee(cal, true, Some(types))?;
                    }
                    if let Some(n) = toks.iter().find_map(|t| match t {
                        Tok::Group(n) => Some(n.as_str()),
                        _ => None,
                    }) {
                        let gwhat = format!("the attribute group `#{n}` of call to `@{cal}`");
                        checker.gate_group(n, &gwhat, true, false)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
