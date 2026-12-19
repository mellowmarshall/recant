//! The name of what a line of no production holds (#516): the gate's
//! refusal names a construct by kind, not only the line, so the scan of
//! the real functions can rank the next lifter forms by their first
//! refusal. recant-smt names the same constructs apart, in the same words
//! (`llvm_gate_construct`). The name is read from the line's tokens alone:
//!
//! - an indented line: after `%v =` and `tail`/`musttail`/`notail`, its
//!   opcode: `a call` (no intrinsic; a `call void` line with no `tail`
//!   by its first argument of no production, `crate::gate_call::refused`),
//!   `intrinsic `llvm.NAME`` (its type
//!   suffixes dropped), a debug record by its word, `a line that starts
//!   with `W`` when `W` begins no instruction of LLVM 23 (a continuation
//!   line such as `to label ...`), `instruction `OP`` when no production
//!   starts with `OP`, else `` `OP T` `` with `T` the first type after the
//!   opcode (after the condition for `select`; a bracket type with its
//!   counts as `N`);
//! - a `define` line: `a `T` result` when the result's type is none of
//!   the production's, else `a `define` line with `W`` for a word before
//!   the result that is not `internal fastcc`, `noundef` or `range(...)`,
//!   else the first parameter of no production's
//!   shape (`a `ptr` parameter with `ATTRIBUTE``, `a `T` parameter`,
//!   `an `iK` parameter with `WORD``), else `a `define` line with `X``
//!   (the first token after the parameters of no production's tail), else
//!   `a `define` line of no production's order`;
//! - a module line: `a global's line`, `a `declare` line`, `a
//!   `attributes` line`; any other line: `a column-0 line`.
//!
//! The name is a diagnostic: the refusal is the gate's whatever it says.
//! This module uses `std` alone.

use crate::gate_define::PTR_ATTRIBUTES;
use crate::gate_words::INSTRUCTIONS;
use crate::lex::Tok;
use crate::target::Target;

/// The opcodes a production starts with (`crate::gate::PRODUCTIONS`).
const TAKEN: [&str; 30] = [
    "add",
    "sub",
    "mul",
    "shl",
    "lshr",
    "ashr",
    "udiv",
    "sdiv",
    "urem",
    "srem",
    "and",
    "or",
    "xor",
    "icmp",
    "select",
    "zext",
    "sext",
    "trunc",
    "freeze",
    "phi",
    "load",
    "store",
    "getelementptr",
    "alloca",
    "insertvalue",
    "extractvalue",
    "br",
    "switch",
    "ret",
    "unreachable",
];

/// Is `t` a word LLVM's lexer reads as a type?
fn type_word(t: &Tok) -> bool {
    let Tok::Word(w) = t else {
        return false;
    };
    let int = w
        .strip_prefix('i')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    int || [
        "ptr", "void", "half", "bfloat", "float", "double", "x86_fp80", "fp128", "label",
    ]
    .contains(&w.as_str())
}

/// The tokens `t` as LLVM prints them on one line (no space after `(`,
/// `[` or before `)`, `]`, `,`), counts as `N` when `counts`.
fn show(t: &[Tok], counts: bool) -> String {
    let mut out = String::new();
    for (k, x) in t.iter().enumerate() {
        let tight_after = k > 0 && matches!(t[k - 1], Tok::Punct('(' | '['));
        let tight_before = matches!(x, Tok::Punct(')' | ']' | ','))
            || (*x == Tok::Punct('(') && k > 0 && t[k - 1] != Tok::Punct(','));
        if k > 0 && !tight_after && !tight_before {
            out.push(' ');
        }
        match x {
            Tok::Int(_) if counts => out.push('N'),
            _ => out.push_str(&x.show()),
        }
    }
    out
}

/// The group that `t[at]` opens, to its closing bracket (all of `t` if
/// it does not close).
fn group(t: &[Tok], at: usize) -> &[Tok] {
    let mut d = 0;
    for (k, x) in t.iter().enumerate().skip(at) {
        match x {
            Tok::Punct('(' | '[' | '{' | '<') => d += 1,
            Tok::Punct(')' | ']' | '}' | '>') => d -= 1,
            _ => {}
        }
        if d == 0 {
            return &t[at..=k];
        }
    }
    &t[at..]
}

/// The construct a line of no production holds (module doc).
pub(crate) fn construct(t: &[Tok], indented: bool, target: Target) -> String {
    match t.first() {
        _ if indented => instruction(t, target),
        Some(Tok::Word(w)) if w == "define" => define(target, &t[1..]),
        Some(Tok::Global(_)) => "a global's line".to_string(),
        Some(Tok::Word(w)) if w == "declare" || w == "attributes" => format!("a `{w}` line"),
        _ => "a column-0 line".to_string(),
    }
}

/// An indented line's construct.
fn instruction(t: &[Tok], target: Target) -> String {
    let mut at = if matches!(t.first(), Some(Tok::Local(_))) && t.get(1) == Some(&Tok::Punct('=')) {
        2
    } else {
        0
    };
    while matches!(t.get(at), Some(Tok::Word(w)) if ["tail", "musttail", "notail"].contains(&w.as_str()))
    {
        at += 1;
    }
    let op = match t.get(at) {
        Some(Tok::Word(w)) => w.as_str(),
        Some(x) => return format!("a line that starts with `{}`", x.show()),
        None => return "a line with no opcode".to_string(),
    };
    if op == "call" {
        return match t[at..].iter().find_map(|x| match x {
            Tok::Global(g) => Some(g.as_str()),
            _ => None,
        }) {
            Some(g) if g.starts_with("llvm.") => {
                let mut parts: Vec<&str> = g.split('.').collect();
                while parts.len() > 2 && suffix(parts[parts.len() - 1]) {
                    parts.pop();
                }
                format!("intrinsic `{}`", parts.join("."))
            }
            _ if at == 0 => crate::gate_call::refused(t, target).unwrap_or("a call".into()),
            _ => "a call".to_string(),
        };
    }
    if op.starts_with("#dbg_") {
        return format!("a debug record `{op}`");
    }
    if !INSTRUCTIONS.contains(&op) {
        return format!("a line that starts with `{op}`");
    }
    if !TAKEN.contains(&op) {
        return format!("instruction `{op}`");
    }
    // a `select`'s type is its arms', after the condition
    let from = match op {
        "select" => t[at..]
            .iter()
            .position(|x| *x == Tok::Punct(','))
            .map_or(at + 1, |k| at + k + 1),
        _ => at + 1,
    };
    let ty =
        (from..t.len()).find(|&k| type_word(&t[k]) || matches!(t[k], Tok::Punct('[' | '{' | '<')));
    match ty {
        Some(k) if type_word(&t[k]) => format!("`{op} {}`", t[k].show()),
        Some(k) => format!("`{op} {}`", show(group(t, k), true)),
        None => format!("`{op}`"),
    }
}

/// Is `p` a type suffix of an intrinsic's name (`i64`, `p0`, `f64`,
/// `v4i32`)?
fn suffix(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() > 1 && b"ipfv".contains(&b[0]) && b[1].is_ascii_digit()
}

/// A `define` line's construct (after `define`).
fn define(target: Target, t: &[Tok]) -> String {
    let Some(g) = t.iter().position(|x| matches!(x, Tok::Global(_))) else {
        return "a `define` line with no name".to_string();
    };
    let result = &t[..g];
    let open = match result.last() {
        Some(Tok::Punct('}')) => result
            .iter()
            .rposition(|x| *x == Tok::Punct('{'))
            .unwrap_or(0),
        _ => result.len().saturating_sub(1),
    };
    let ty = show(&result[open..], false);
    if ![
        "void",
        "i8",
        "i16",
        "i32",
        "i64",
        "{ i8, i8 }",
        "{ i16, i16 }",
        "{ i32, i32 }",
    ]
    .contains(&ty.as_str())
    {
        return format!("a `{ty}` result");
    }
    // before the result: `internal fastcc`, then the result's `noundef`
    // and `range(...)`
    let head = &result[..open];
    let mut k = 0;
    if head.first().map(Tok::show).as_deref() == Some("internal")
        && head.get(1).map(Tok::show).as_deref() == Some("fastcc")
    {
        k = 2;
    } else if match target {
        Target::X86_64 | Target::Aarch64 => false,
        Target::Riscv32 | Target::Thumbv7em => true,
    } && head.first().map(Tok::show).as_deref() == Some("dso_local")
    {
        k = 1;
    }
    while k < head.len() {
        match head[k].show().as_str() {
            "noundef" => k += 1,
            "range" if matches!(ty.as_str(), "i8" | "i16" | "i32") => {
                k += 1 + group(head, k + 1).len()
            }
            w => return format!("a `define` line with `{w}`"),
        }
    }
    let params = if t.get(g + 1) == Some(&Tok::Punct('(')) {
        group(t, g + 1)
    } else {
        &[]
    };
    let inner = if params.len() > 1 {
        &params[1..params.len() - 1]
    } else {
        &[]
    };
    let mut from = 0;
    while from < inner.len() {
        let p = &inner[from..];
        let len = (0..p.len())
            .find(|&k| p[k] == Tok::Punct(',') && group_depth(p, k) == 0)
            .unwrap_or(p.len());
        if let Some(name) = parameter(&p[..len], target) {
            return name;
        }
        from += len + 1;
    }
    let tail = &t[(g + 1 + params.len()).min(t.len())..];
    let known = ["unnamed_addr", "personality", "ptr"];
    match tail.iter().find(|x| match x {
        Tok::Word(w) => !(known.contains(&w.as_str()) || w.starts_with('#')),
        _ => !matches!(
            x,
            Tok::Group(_) | Tok::Meta(_) | Tok::Global(_) | Tok::Punct('{' | '!')
        ),
    }) {
        Some(x) => format!("a `define` line with `{}`", x.show()),
        None => "a `define` line of no production's order".to_string(),
    }
}

/// The bracket depth just before `p[k]`.
fn group_depth(p: &[Tok], k: usize) -> i32 {
    p[..k].iter().fold(0, |d, x| match x {
        Tok::Punct('(' | '[' | '{' | '<') => d + 1,
        Tok::Punct(')' | ']' | '}' | '>') => d - 1,
        _ => d,
    })
}

/// The name of a parameter `p` of no production's shape, or `None`.
fn parameter(p: &[Tok], target: Target) -> Option<String> {
    let first = p.first()?.show();
    let words = if p.len() > 1 { &p[1..p.len() - 1] } else { &[] };
    if first == "ptr" {
        let mut k = 0;
        while k < words.len() {
            let w = words[k].show();
            let operand = words.get(k + 1) == Some(&Tok::Punct('('));
            let len = if operand {
                1 + group(words, k + 1).len()
            } else {
                1
            };
            let whole = show(&words[k..k + len], false);
            let taken = [
                "sret([N x i8])",
                "captures(none)",
                "captures(address)",
                "dereferenceable(N)",
            ];
            let shown = operand.then(|| show(&words[k..k + len], true));
            let init_ok = shown.as_deref().is_some_and(|s| {
                s.strip_prefix("initializes(")
                    .and_then(|r| r.strip_suffix(')'))
                    .is_some_and(|inner| {
                        let items: Vec<&str> = inner.split(", (").collect();
                        !items.is_empty()
                            && items.iter().enumerate().all(|(idx, seg)| {
                                if idx == 0 {
                                    *seg == "(N, N)"
                                } else {
                                    *seg == "N, N)"
                                }
                            })
                    })
            });
            match w.as_str() {
                // `align N`: the count is the next token
                "align" if !operand => k += 1,
                _ if !PTR_ATTRIBUTES.contains(&w.as_str()) => {
                    return Some(format!("a `ptr` parameter with `{w}`"));
                }
                _ if operand && !init_ok && !taken.contains(&shown.as_deref().unwrap_or("")) => {
                    return Some(format!("a `ptr` parameter with `{whole}`"));
                }
                _ => {}
            }
            k += len;
        }
        return None;
    }
    if !["i1", "i8", "i16", "i32", "i64"].contains(&first.as_str()) {
        return Some(format!("a `{first}` parameter"));
    }
    let mut k = 0;
    while k < words.len() {
        let w = words[k].show();
        match w.as_str() {
            "noundef" => k += 1,
            "zeroext" if first == "i1" => k += 1,
            "zeroext" | "signext"
                if match target {
                    Target::X86_64 | Target::Thumbv7em | Target::Aarch64 => false,
                    Target::Riscv32 => true,
                } && ["i8", "i16"].contains(&first.as_str()) =>
            {
                k += 1
            }
            "range" => k += 1 + group(words, k + 1).len(),
            _ => return Some(format!("an `{first}` parameter with `{w}`")),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::Target;
    use crate::lex::lex;

    /// The construct of each line no production takes (#516); recant-smt's
    /// twin names each the same.
    #[test]
    fn each_refused_line_names_its_construct() {
        for (line, want) in [
            ("  %len.i = load i64, ptr %2, align 8", "`load i64`"),
            ("  %_5.i = load ptr, ptr %0, align 8", "`load ptr`"),
            ("  store i64 %0, ptr %n, align 8", "`store i64`"),
            (
                "  tail call void @_RNvXs0_NtCsgFX3jaOk65H_5alloc5sliceSRSxINtB5_6ConcatxE6concat(ptr noalias nofree noundef sret([24 x i8]) align 8 %v)",
                "a call",
            ),
            (
                "  call void @f(ptr noalias nofree noundef sret([64 x i8]) align 4 captures(address) dereferenceable(64) %o, i32 noundef poison) #50",
                "a call argument `i32 noundef poison`",
            ),
            (
                "  call void @f(ptr noalias nofree noundef sret([64 x i8]) align 4 dereferenceable(64) %o, i32 noundef 0, ptr null) #50",
                "a call argument `ptr null`",
            ),
            (
                "  call void @llvm.assume(i1 true) [ \"nonnull\"(ptr %1) ]",
                "intrinsic `llvm.assume`",
            ),
            (
                "  tail call void @llvm.memset.p0.i64(ptr nonnull align 1 %self.0, i8 %value, i64 %self.1, i1 false)",
                "intrinsic `llvm.memset`",
            ),
            (
                "  %0 = tail call { i64, i1 } @llvm.umul.with.overflow.i64(i64 %a, i64 %cap)",
                "intrinsic `llvm.umul.with.overflow`",
            ),
            (
                "  %_0.i.i = sitofp i32 %_6 to double",
                "instruction `sitofp`",
            ),
            ("  invoke void @f(ptr %x)", "instruction `invoke`"),
            (
                "          to label %bb1 unwind label %cleanup",
                "a line that starts with `to`",
            ),
            ("          cleanup", "a line that starts with `cleanup`"),
            (
                "  %_33 = phi i8 [ undef, %start ], [ %x, %bb1 ]",
                "`phi i8`",
            ),
            ("  %s = select i1 %c, i64 %a, i64 %b", "`select i64`"),
            ("  %a = alloca [16 x i32], align 4", "`alloca [N x i32]`"),
            (
                "  %q = getelementptr inbounds i8, ptr %p, i64 %i",
                "`getelementptr i8`",
            ),
            ("    #dbg_label(!4, !5)", "a debug record `#dbg_label`"),
            (
                "define void @f(ptr swiftself noalias %x) unnamed_addr #0 {",
                "a `ptr` parameter with `swiftself`",
            ),
            (
                "define void @f(ptr dead_on_return noalias %x) unnamed_addr #0 {",
                "a `define` line of no production's order",
            ),
            (
                "define void @f(ptr noalias nofree readonly captures(address, read_provenance) %x) unnamed_addr #0 {",
                "a `ptr` parameter with `captures(address, read_provenance)`",
            ),
            (
                "define void @f(ptr noalias sret([4 x i32]) %x) unnamed_addr #0 {",
                "a `ptr` parameter with `sret([4 x i32])`",
            ),
            (
                "define noundef signext i1 @f(i32 %a) unnamed_addr #0 {",
                "a `i1` result",
            ),
            (
                "define { ptr, i64 } @f(i32 %a) unnamed_addr #0 {",
                "a `{ ptr, i64 }` result",
            ),
            (
                "define internal void @f(i32 %a) unnamed_addr #0 {",
                "a `define` line with `internal`",
            ),
            (
                "define void @f(double %a) unnamed_addr #0 {",
                "a `double` parameter",
            ),
            (
                "define void @f(i32 signext %a) unnamed_addr #0 {",
                "an `i32` parameter with `signext`",
            ),
            (
                "define void @f(i32 %a) local_unnamed_addr #0 {",
                "a `define` line with `local_unnamed_addr`",
            ),
            ("@g = internal global i32 0", "a global's line"),
            ("declare void @g() nounwind", "a `declare` line"),
            (
                "define noundef i32 @f(i32 noundef %a, i32 noundef { unnamed_addr #8 %b)",
                "an `i32` parameter with `{`",
            ),
        ] {
            let (indented, toks) = lex(line).expect("lexes");
            assert_eq!(
                super::construct(&toks, indented, crate::target::Target::X86_64),
                want,
                "{line}"
            );
        }
    }

    /// The same names on RV32IM (#511): its `dso_local` and a narrow
    /// parameter's extension are its production's, so the name is of what
    /// follows; on x86-64 they are the construct.
    #[test]
    fn rv32im_lines_name_the_construct_after_its_own_words() {
        for (line, rv32, x86) in [
            (
                "define dso_local void @f(ptr %_0, i128 %a) unnamed_addr #0 {",
                "a `i128` parameter",
                "a `define` line with `dso_local`",
            ),
            (
                "define dso_local noundef i32 @f(i8 noundef zeroext %a, double %b) unnamed_addr #0 {",
                "a `double` parameter",
                "a `define` line with `dso_local`",
            ),
            (
                "define void @f(i16 noundef signext %a, i32 zeroext %b) unnamed_addr #0 {",
                "an `i32` parameter with `zeroext`",
                "an `i16` parameter with `signext`",
            ),
        ] {
            for (target, want) in [(Target::Riscv32, rv32), (Target::X86_64, x86)] {
                let (indented, toks) = lex(line).expect("lexes");
                assert_eq!(
                    super::construct(&toks, indented, target),
                    want,
                    "{line} ({target:?})"
                );
            }
        }
    }
}
