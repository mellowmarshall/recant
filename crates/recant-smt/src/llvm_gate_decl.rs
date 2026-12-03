//! The checker's declaration (`declare`) and attribute-group (`attributes #N`)
//! productions and cross-line checks (#509, #583), written apart from
//! `recant_lift::gate_decl`. Trusted code.

use std::collections::BTreeMap;

use crate::llvm_gate::{Production, group, lit, matched, nat, one, opt, pow2, whole, width};
use crate::llvm_gate_text::{module_key, symbol_key};
use crate::llvm_lex::Token;
use crate::llvm_target::Target;

const PRE_MEMORY_X86: [&str; 16] = [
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

const PRE_MEMORY_RV32: [&str; 15] = [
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
    "optsize",
    "speculatable",
    "willreturn",
];

const PANIC_X86: [&str; 9] = [
    "cold",
    "minsize",
    "noinline",
    "noreturn",
    "nonlazybind",
    "optsize",
    "uwtable",
    "\"probe-stack\" = \"inline-asm\"",
    "\"target-cpu\" = \"x86-64\"",
];

const PANIC_RV32: [&str; 8] = [
    "cold",
    "minsize",
    "noinline",
    "noreturn",
    "nounwind",
    "optsize",
    "\"target-cpu\" = \"generic-rv32\"",
    "\"target-features\" = \"+m,+zmmul,+forced-atomics\"",
];

const PANIC_TABLE: [Production; 1] = [("attributes", false, panic_attributes)];

fn panic_param<'a, 'b>(t: &'a [&'b str], target: Target) -> Option<&'a [&'b str]> {
    let usize_arg = format!("{} noundef", target.usize_type());
    if let Some(rest) = lit(t, &usize_arg).or_else(|| lit(t, "ptr noundef nonnull")) {
        return Some(rest);
    }
    let t = lit(
        opt(lit(t, "ptr noalias nofree noundef")?, "nonnull"),
        "readonly",
    )?;
    let t = lit(t, "align").and_then(|r| one(r, pow2)).unwrap_or(t);
    let t = lit(t, "captures ( address , read_provenance )")?;
    Some(
        lit(t, "dereferenceable (")
            .and_then(|r| lit(one(r, nat)?, ")"))
            .unwrap_or(t),
    )
}

/// `llvm.memset.p0.i64`'s declaration, on every target (#1031).
const MEMSET_I64: &str =
    "@llvm.memset.p0.i64 ( ptr writeonly captures ( none ) , i8 , i64 , i1 immarg )";

fn intrinsic_after_declare<'a, 'b>(t: &'a [&'b str], target: Target) -> Option<&'a [&'b str]> {
    if let Some(vt) = lit(t, "void") {
        let memcpy_pat = format!(
            "@{} ( ptr noalias writeonly captures ( none ) , ptr noalias readonly captures ( none ) , {} , i1 immarg )",
            target.memcpy(),
            target.usize_type()
        );
        let memset_pat = format!(
            "@{} ( ptr writeonly captures ( none ) , i8 , {} , i1 immarg )",
            target.memset(),
            target.usize_type()
        );
        let tail = lit(vt, "@llvm.assume ( i1 noundef )")
            .or_else(|| lit(vt, "@llvm.experimental.noalias.scope.decl ( metadata )"))
            .or_else(|| lit(vt, "@llvm.lifetime.start.p0 ( ptr captures ( none ) )"))
            .or_else(|| lit(vt, "@llvm.lifetime.end.p0 ( ptr captures ( none ) )"))
            .or_else(|| lit(vt, &memcpy_pat))
            .or_else(|| lit(vt, &memset_pat))
            .or_else(|| lit(vt, MEMSET_I64))?;
        return one(tail, group);
    }
    if let Some(rt) = lit(t, "range (") {
        let (w, rt) = width(rt)?;
        (w > 1).then_some(())?;
        let rt = lit(rt, "-1 , 2 )")?;
        let (rw, rt) = width(rt)?;
        (rw == w).then_some(())?;
        let pat = format!("@llvm.scmp.i{w}.i{w} ( i{w} , i{w} )");
        return one(lit(rt, &pat)?, group);
    }
    if let Some(ot) = lit(t, "{ i32 , i1 }") {
        let tail = lit(ot, "@llvm.sadd.with.overflow.i32 ( i32 , i32 )")
            .or_else(|| lit(ot, "@llvm.ssub.with.overflow.i32 ( i32 , i32 )"))?;
        return one(tail, group);
    }
    let (w, t) = width(t)?;
    (w > 1).then_some(())?;
    let (sym, mut t) = t.split_first()?;
    let (_, arity, has_immarg) = crate::llvm_gate_int::value_intrinsic(sym, w)?;
    t = lit(t, "(")?;
    let ty = format!("i{w}");
    for idx in 0..arity {
        if idx > 0 {
            t = lit(t, ",")?;
        }
        t = lit(t, &ty)?;
    }
    if has_immarg {
        t = lit(t, ", i1 immarg")?;
    }
    one(lit(t, ")")?, group)
}

/// `declare ...` for an `@llvm.*` intrinsic, `@rust_eh_personality` (x86-64
/// only), or a panic callee (`dso_local` on RV32IM, #509, #583).
pub(crate) fn declare(t: &[&str], target: Target) -> bool {
    let read = || {
        let after_kw = lit(t, "declare")?;
        if let Some(rest) = intrinsic_after_declare(after_kw, target) {
            return Some(rest);
        }
        if target == Target::X86_64
            && let Some(pt) = lit(after_kw, "i32 @rust_eh_personality ( ... ) unnamed_addr")
                .or_else(|| {
                    lit(
                        after_kw,
                        "noundef range ( i32 0 , 10 ) i32 @rust_eh_personality ( i32 noundef , i32 noundef , i64 noundef , ptr noundef , ptr noundef ) unnamed_addr",
                    )
                })
        {
            return one(pt, group);
        }
        let after_loc = match target {
            Target::X86_64 => after_kw,
            Target::Riscv32 => lit(after_kw, "dso_local")?,
        };
        let vt = lit(after_loc, "void")?;
        let mut pt = lit(
            one(vt, |s| {
                s.strip_prefix('@')
                    .is_some_and(|n| !n.starts_with("llvm.") && n != "rust_eh_personality")
            })?,
            "(",
        )?;
        if let Some(rest) = lit(pt, ")") {
            pt = rest;
        } else {
            pt = panic_param(pt, target)?;
            while let Some(more) = lit(pt, ",") {
                pt = panic_param(more, target)?;
            }
            pt = lit(pt, ")")?;
        }
        one(lit(pt, "unnamed_addr")?, group)
    };
    whole(read())
}

fn memory_opt<'a, 'b>(t: &'a [&'b str]) -> &'a [&'b str] {
    let full_mode = |s: &str| matches!(s, "none" | "read" | "write" | "readwrite");
    let def_mode = |s: &str| matches!(s, "read" | "write" | "readwrite");
    let parse = || -> Option<&'a [&'b str]> {
        let open = lit(t, "memory (")?;
        if let Some(done) = lit(open, "none )") {
            return Some(done);
        }
        let (mut cur, mut has_item) = match one(open, def_mode) {
            Some(after) => (after, true),
            None => (open, false),
        };
        for loc in ["argmem", "inaccessiblemem", "target_mem"] {
            let step = if has_item { lit(cur, ",") } else { Some(cur) };
            if let Some(after_loc) = step
                .and_then(|s| lit(s, loc))
                .and_then(|s| lit(s, ":"))
                .and_then(|s| one(s, full_mode))
            {
                cur = after_loc;
                has_item = true;
            }
        }
        has_item.then_some(())?;
        lit(cur, ")")
    };
    parse().unwrap_or(t)
}

/// `attributes #N = { <non-empty ordered attributes> }` (#583).
pub(crate) fn attributes(t: &[&str], target: Target) -> bool {
    let (pre, post): (&[&str], &[&str]) = match target {
        Target::X86_64 => (
            &PRE_MEMORY_X86,
            &[
                "uwtable",
                "\"probe-stack\" = \"inline-asm\"",
                "\"target-cpu\" = \"x86-64\"",
            ],
        ),
        Target::Riscv32 => (
            &PRE_MEMORY_RV32,
            &[
                "\"target-cpu\" = \"generic-rv32\"",
                "\"target-features\" = \"+m,+zmmul,+forced-atomics\"",
            ],
        ),
    };
    let read = || {
        let body = lit(one(lit(t, "attributes")?, group)?, "= {")?;
        let cur = pre.iter().fold(body, |acc, w| opt(acc, w));
        let cur = memory_opt(cur);
        let cur = post.iter().fold(cur, |acc, w| opt(acc, w));
        (cur.len() < body.len()).then_some(())?;
        lit(cur, "}")
    };
    whole(read())
}

fn panic_attributes(t: &[&str], target: Target) -> bool {
    let allowed: &[&str] = match target {
        Target::X86_64 => &PANIC_X86,
        Target::Riscv32 => &PANIC_RV32,
    };
    let read = || {
        let body = lit(one(lit(t, "attributes")?, group)?, "= {")?;
        let rest = allowed.iter().fold(body, |acc, item| opt(acc, item));
        (rest.len() < body.len()).then_some(())?;
        lit(rest, "}")
    };
    whole(read())
}

#[derive(Clone, Copy)]
enum GroupRule {
    General,
    WritableFn,
    Panic,
    /// The group of a `call` the inliner replaces (#766): `{ nounwind }`
    /// alone, and defined in the module.
    Call,
}

fn effective_argmem_writable(toks: &[Token]) -> bool {
    let words: Vec<&str> = toks.iter().map(|tk| tk.0.as_str()).collect();
    let Some(m_pos) = words.iter().position(|&w| w == "memory") else {
        return true;
    };
    let rest = &words[m_pos + 2..];
    let close = rest.iter().position(|&w| w == ")").unwrap_or(rest.len());
    let mut mode = "none";
    for item in rest[..close].split(|&w| w == ",") {
        match item {
            [m] => mode = m,
            ["argmem", ":", m] => mode = m,
            _ => {}
        }
    }
    matches!(mode, "write" | "readwrite")
}

/// Check every declaration and attribute group `read` depends on (#583).
/// The declarations and attribute groups of the intrinsics on the lines
/// the panic-setup pass (`crate::llvm_panic_alloca`) drops from
/// `fn_lines` (`after` the lines it leaves, line for line), checked as a
/// gated line's: a panic block's `@llvm.lifetime.*` markers (#991), whose
/// `declare` `llvm-as` reads although no reader reads the marker.
pub(crate) fn dropped(
    ir: &str,
    first: usize,
    fn_lines: &[&str],
    after: &[String],
    target: Target,
) -> Result<(), String> {
    let mut read: Vec<(&str, Vec<Token>)> = Vec::new();
    for (n, (was, now)) in (first..).zip(fn_lines.iter().zip(after)) {
        if was == now {
            continue;
        }
        let (_, toks) = crate::llvm_tail::text(was)
            .and_then(crate::llvm_lex::tokens)
            .map_err(|e| format!("line {n}: {e}"))?;
        if toks.first().is_some_and(|t| t.0 == "store") {
            for name in toks.iter().filter_map(|t| t.0.strip_prefix('@')) {
                if !crate::llvm_gate_module::panic_store_symbol(ir, name, target) {
                    return Err(format!("line {n}: invalid panic store symbol @{name}"));
                }
            }
        }
        let named: Vec<Token> = toks
            .into_iter()
            .filter(|t| t.0.starts_with("@llvm."))
            .collect();
        if !named.is_empty() {
            read.push(("lifetime", named));
        }
    }
    let lines: Vec<&str> = ir.lines().collect();
    check(
        &lines,
        first,
        &read,
        target,
        &crate::llvm_gate_module::MODULE,
    )
}

pub(crate) fn check(
    lines: &[&str],
    first: usize,
    read: &[(&str, Vec<Token>)],
    target: Target,
    table: &[Production],
) -> Result<(), String> {
    let mut decl_index: BTreeMap<Vec<u8>, Vec<(usize, &str)>> = BTreeMap::new();
    let mut group_index: BTreeMap<Vec<u8>, Vec<(usize, &str)>> = BTreeMap::new();
    for (idx, &l) in lines.iter().enumerate() {
        match module_key(l) {
            Some(("declare", key)) => decl_index.entry(key).or_default().push((idx, l)),
            Some(("attributes", key)) => group_index.entry(key).or_default().push((idx, l)),
            _ => {}
        }
    }
    let mut need_pers = false;
    let mut callees: Vec<(&str, bool)> = Vec::new();
    let mut group_jobs: Vec<(String, String, GroupRule)> = Vec::new();
    for (prod, toks) in read {
        let mut gs = toks.iter().filter_map(|t| t.0.strip_prefix('@'));
        match *prod {
            "define" => {
                let fn_sym = gs.next().unwrap_or_default();
                if gs.any(|g| g == "rust_eh_personality") {
                    need_pers = true;
                    if !callees.contains(&("rust_eh_personality", false)) {
                        callees.push(("rust_eh_personality", false));
                    }
                }
                let rule = if toks.iter().any(|t| t.0 == "writable") {
                    GroupRule::WritableFn
                } else {
                    GroupRule::General
                };
                if let Some(grp) = toks.iter().map(|t| t.0.as_str()).find(|s| group(s)) {
                    group_jobs.push((
                        grp.to_string(),
                        format!("the attribute group `{grp}` of `@{fn_sym}`"),
                        rule,
                    ));
                }
            }
            "intrinsic" | "memcpy" | "memset" | "lifetime" | "assume" | "scope" => {
                for g in gs.filter(|g| g.starts_with("llvm.")) {
                    if !callees.contains(&(g, false)) {
                        callees.push((g, false));
                    }
                }
            }
            "call" | "scall" => {
                let cal = gs.next().unwrap_or_default();
                if let Some(cg) = toks.iter().map(|t| t.0.as_str()).find(|s| group(s)) {
                    group_jobs.push((
                        cg.to_string(),
                        format!("the attribute group `{cg}` of the call to `@{cal}`"),
                        GroupRule::Call,
                    ));
                }
            }
            "panic" => {
                if let Some(cal) = gs.next() {
                    if !cal.starts_with("llvm.")
                        && cal != "rust_eh_personality"
                        && !callees.contains(&(cal, true))
                    {
                        callees.push((cal, true));
                    }
                    if let Some(cg) = toks.iter().map(|t| t.0.as_str()).find(|s| group(s)) {
                        group_jobs.push((
                            cg.to_string(),
                            format!("the attribute group `{cg}` of call to `@{cal}`"),
                            GroupRule::Panic,
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    let run_prod = |idx: usize,
                    raw: &str,
                    want: &str,
                    what: &str,
                    tbl: &[Production]|
     -> Result<Vec<Token>, String> {
        if crate::llvm_gate_meta::has_tail(raw) {
            return Err(format!(
                "line {}: {what}: a metadata attachment on a `{want}` line",
                idx + 1
            ));
        }
        match crate::llvm_tail::text(raw).and_then(|t| matched(t, tbl, target)) {
            Ok((p, toks)) if p == want => Ok(toks),
            Ok((p, _)) => Err(format!(
                "line {}: {what}: a `{p}` line where a `{want}` line goes",
                idx + 1
            )),
            Err(e) => Err(format!("line {}: {what}: {e}", idx + 1)),
        }
    };
    if need_pers && !decl_index.contains_key(&symbol_key("@rust_eh_personality")) {
        return Err(format!(
            "line {first}: the personality `@rust_eh_personality` has no declaration in the module"
        ));
    }
    let mut callee_group_jobs = Vec::new();
    for (sym, is_panic) in callees {
        let key = symbol_key(&format!("@{sym}"));
        let what = format!("the declaration of `@{sym}`");
        let rule = if is_panic {
            GroupRule::Panic
        } else {
            GroupRule::General
        };
        if let Some(entries) = decl_index.get(&key) {
            for &(idx, raw) in entries {
                let toks = run_prod(idx, raw, "declare", &what, table)?;
                for grp in toks.iter().map(|t| t.0.as_str()).filter(|s| group(s)) {
                    callee_group_jobs.push((
                        grp.to_string(),
                        format!("the attribute group `{grp}` of `@{sym}`"),
                        rule,
                    ));
                }
            }
        }
    }
    for (grp, gwhat, rule) in callee_group_jobs.into_iter().chain(group_jobs) {
        let entries = group_index.get(&symbol_key(&grp));
        if matches!(rule, GroupRule::Call) && entries.is_none() {
            return Err(format!(
                "line {first}: {gwhat} has no definition in the module"
            ));
        }
        if let Some(entries) = entries {
            let tbl = match rule {
                GroupRule::Panic => &PANIC_TABLE[..],
                GroupRule::General | GroupRule::WritableFn | GroupRule::Call => table,
            };
            for &(aidx, al) in entries {
                let toks = run_prod(aidx, al, "attributes", &gwhat, tbl)?;
                let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
                if matches!(rule, GroupRule::Call)
                    && words.get(3..) != Some(&["{", "nounwind", "}"][..])
                {
                    return Err(format!(
                        "line {}: {gwhat}: not `{{ nounwind }}` alone",
                        aidx + 1
                    ));
                }
                if matches!(rule, GroupRule::WritableFn) && !effective_argmem_writable(&toks) {
                    return Err(format!(
                        "line {}: {gwhat}: `memory` without `argmem: write` on a `writable` parameter",
                        aidx + 1
                    ));
                }
            }
        }
    }
    Ok(())
}
