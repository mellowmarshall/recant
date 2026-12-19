//! Attribute-group (`attributes #N`) production and helpers for
//! `crate::gate_decl` (#509, #583, #2249).

use crate::gate::Cur;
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

const X86_GROUP_STRINGS: [(&str, &str); 2] =
    [("probe-stack", "inline-asm"), ("target-cpu", "x86-64")];

const RV32_GROUP_STRINGS: [(&str, &str); 2] = [
    ("target-cpu", "generic-rv32"),
    ("target-features", "+m,+zmmul,+forced-atomics"),
];

const THUMBV7EM_GROUP_STRINGS: [(&str, &str); 3] = [
    ("frame-pointer", "all"),
    ("target-cpu", "generic"),
    ("target-features", "+vfp4d16sp"),
];

const AARCH64_GROUP_STRINGS: [(&str, &str); 4] = [
    ("frame-pointer", "non-leaf"),
    ("probe-stack", "inline-asm"),
    ("target-cpu", "generic"),
    ("target-features", "+v8a,+outline-atomics"),
];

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

fn group_strings(target: Target) -> &'static [(&'static str, &'static str)] {
    match target {
        Target::X86_64 => &X86_GROUP_STRINGS,
        Target::Riscv32 => &RV32_GROUP_STRINGS,
        Target::Thumbv7em => &THUMBV7EM_GROUP_STRINGS,
        Target::Aarch64 => &AARCH64_GROUP_STRINGS,
    }
}

/// `attributes #N = { <non-empty ordered attributes> }` (#583).
pub(crate) fn attributes(c: &mut Cur) -> bool {
    let head = c.w("attributes") && c.next(|t| matches!(t, Tok::Group(_))) && c.p('=') && c.p('{');
    if !head {
        return false;
    }
    let mark = c.i;
    let allow_nonlazybind = match c.target {
        Target::X86_64 => true,
        Target::Riscv32 | Target::Thumbv7em | Target::Aarch64 => false,
    };
    for w in GROUP_WORDS {
        if w == "nonlazybind" && !allow_nonlazybind {
            continue;
        }
        c.opt(w);
    }
    c.attempt(memory_clause);
    match c.target {
        Target::X86_64 | Target::Aarch64 => {
            c.opt("uwtable");
        }
        Target::Riscv32 | Target::Thumbv7em => {}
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
        || match target {
            Target::X86_64 => matches!(w, "nonlazybind" | "uwtable"),
            Target::Aarch64 => w == "uwtable",
            Target::Riscv32 | Target::Thumbv7em => w == "nounwind",
        }
}

pub(crate) fn panic_group_allows(toks: &[Tok], target: Target) -> bool {
    toks[4..toks.len() - 1].iter().all(|t| match t {
        Tok::Word(w) => panic_word(w, target),
        _ => true,
    })
}

pub(crate) fn argmem_allows_write(toks: &[Tok]) -> bool {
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
