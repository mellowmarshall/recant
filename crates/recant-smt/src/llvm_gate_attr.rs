//! The checker's `attributes #N` group productions and argmem writability
//! checks (#509, #583), split along the attribute-group domain seam from
//! `crate::llvm_gate_decl`. Trusted code.

use crate::llvm_gate::{Production, group, lit, one, opt, whole};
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

const PANIC_THUMB: [&str; 9] = [
    "cold",
    "minsize",
    "noinline",
    "noreturn",
    "nounwind",
    "optsize",
    "\"frame-pointer\" = \"all\"",
    "\"target-cpu\" = \"generic\"",
    "\"target-features\" = \"+vfp4d16sp\"",
];

const PANIC_AARCH64: [&str; 10] = [
    "cold",
    "minsize",
    "noinline",
    "noreturn",
    "optsize",
    "uwtable",
    "\"frame-pointer\" = \"non-leaf\"",
    "\"probe-stack\" = \"inline-asm\"",
    "\"target-cpu\" = \"generic\"",
    "\"target-features\" = \"+v8a,+outline-atomics\"",
];

pub(crate) const PANIC_TABLE: [Production; 1] = [("attributes", false, panic_attributes)];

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
        Target::Thumbv7em => (
            &PRE_MEMORY_RV32,
            &[
                "\"frame-pointer\" = \"all\"",
                "\"target-cpu\" = \"generic\"",
                "\"target-features\" = \"+vfp4d16sp\"",
            ],
        ),
        Target::Aarch64 => (
            &PRE_MEMORY_RV32,
            &[
                "uwtable",
                "\"frame-pointer\" = \"non-leaf\"",
                "\"probe-stack\" = \"inline-asm\"",
                "\"target-cpu\" = \"generic\"",
                "\"target-features\" = \"+v8a,+outline-atomics\"",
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
        Target::Thumbv7em => &PANIC_THUMB,
        Target::Aarch64 => &PANIC_AARCH64,
    };
    let read = || {
        let body = lit(one(lit(t, "attributes")?, group)?, "= {")?;
        let rest = allowed.iter().fold(body, |acc, item| opt(acc, item));
        (rest.len() < body.len()).then_some(())?;
        lit(rest, "}")
    };
    whole(read())
}

/// Effective `(argmem_readable, argmem_writable)` permissions from an
/// `attributes #N` token stream (LLVM defaults to `(true, true)` when no
/// `memory(...)` clause restricts argument memory).
pub(crate) fn effective_argmem_access(toks: &[Token]) -> (bool, bool) {
    let words: Vec<&str> = toks.iter().map(|tk| tk.0.as_str()).collect();
    let Some(m_pos) = words.iter().position(|&w| w == "memory") else {
        return (true, true);
    };
    let rest = &words[m_pos + 2..];
    let close = rest.iter().position(|&w| w == ")").unwrap_or(rest.len());
    let mut default_mode = "none";
    let mut argmem_mode = None;
    for item in rest[..close].split(|&w| w == ",") {
        match item {
            [m] => default_mode = m,
            ["argmem", ":", m] => argmem_mode = Some(*m),
            _ => {}
        }
    }
    let mode = argmem_mode.unwrap_or(default_mode);
    (
        matches!(mode, "read" | "readwrite"),
        matches!(mode, "write" | "readwrite"),
    )
}

pub(crate) fn effective_argmem_writable(toks: &[Token]) -> bool {
    effective_argmem_access(toks).1
}
