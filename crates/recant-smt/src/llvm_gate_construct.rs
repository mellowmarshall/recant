//! The checker's name of the construct on a line of no production (#516),
//! written apart from the lifter's (`recant_lift::gate_construct`), in the
//! same words, so that both readers name one refusal alike and the scan
//! can rank the real functions by their first refusal. Read from the
//! line's token texts alone:
//!
//! - indented: past `%v =` and the call markers, the opcode: `a call`
//!   (a `call void` line with no marker by its first argument of no
//!   production, `crate::llvm_gate_call::refused`), an
//!   `intrinsic `llvm.NAME`` (type suffixes such as `.i64`, `.p0` cut), `a
//!   debug record `#dbg_X``, `a line that starts with `W`` (`W` begins no
//!   LLVM 23 instruction: a continuation such as `to label ...`),
//!   `instruction `OP`` (no production starts with it), or `` `OP T` ``
//!   (`T` the first type after it, after the condition for `select`;
//!   counts in a bracket type as `N`);
//! - `define`: `a `T` result` (a type no production's result has), else
//!   `a `define` line with `W`` for a word before the result other than
//!   `internal fastcc`, `noundef` and `range(...)`, else
//!   the first parameter no production takes (`a `ptr` parameter with
//!   `A``, `a `T` parameter`, `an `iK` parameter with `W``), else `a
//!   `define` line with `X``, else `a `define` line of no production's
//!   order`;
//! - a module line by its kind (`a global's line`, `a `declare` line`,
//!   `a `attributes` line`), else `a column-0 line`.
//!
//! A diagnostic only: the gate refuses the line whatever its name. This
//! module uses `std` alone.

use crate::llvm_gate_words::OPCODES as LLVM_OPCODES;
use crate::llvm_target::Target;

/// The opcodes with a production (`crate::llvm_gate::PRODUCTIONS`), but
/// `call` (named by its callee).
const OPCODES: [&str; 30] = [
    "add",
    "alloca",
    "and",
    "ashr",
    "br",
    "extractvalue",
    "freeze",
    "getelementptr",
    "icmp",
    "insertvalue",
    "load",
    "lshr",
    "mul",
    "or",
    "phi",
    "ret",
    "sdiv",
    "select",
    "sext",
    "shl",
    "srem",
    "store",
    "sub",
    "switch",
    "trunc",
    "udiv",
    "unreachable",
    "urem",
    "xor",
    "zext",
];

/// A pointer parameter's attribute words and the operands the `define`
/// production takes after them (`N` a count).
const POINTER: [(&str, &str); 14] = [
    ("dead_on_unwind", ""),
    ("noalias", ""),
    ("nofree", ""),
    ("noundef", ""),
    ("nonnull", ""),
    ("writable", ""),
    ("readonly", ""),
    ("writeonly", ""),
    ("sret", "([N x i8])"),
    ("align", ""),
    ("captures", "(none)|(address)"),
    ("dead_on_return", ""),
    ("dereferenceable", "(N)"),
    ("initializes", "((N, N))"),
];

fn is_type(s: &str) -> bool {
    let int = s.len() > 1 && s.starts_with('i') && s[1..].bytes().all(|b| b.is_ascii_digit());
    int || matches!(
        s,
        "ptr" | "void" | "half" | "bfloat" | "float" | "double" | "x86_fp80" | "fp128" | "label"
    )
}

/// `w` printed as LLVM prints it on a line, integers as `N` when `counts`.
fn joined(w: &[&str], counts: bool) -> String {
    let mut s = String::new();
    for (k, x) in w.iter().enumerate() {
        let after_open = k > 0 && matches!(w[k - 1], "(" | "[");
        let tight_before = matches!(*x, ")" | "]" | ",") || (*x == "(" && k > 0 && w[k - 1] != ",");
        if k > 0 && !after_open && !tight_before {
            s.push(' ');
        }
        let int = x.trim_start_matches('-');
        let int = !int.is_empty() && int.bytes().all(|b| b.is_ascii_digit());
        s.push_str(if counts && int { "N" } else { x });
    }
    s
}

/// The length of the bracket group that opens at `w[0]` (all of `w` when
/// it does not close).
fn span(w: &[&str]) -> usize {
    let mut depth = 0;
    for (k, x) in w.iter().enumerate() {
        depth += match *x {
            "(" | "[" | "{" | "<" => 1,
            ")" | "]" | "}" | ">" => -1,
            _ => 0,
        };
        if depth == 0 {
            return k + 1;
        }
    }
    w.len()
}

/// The construct of the line of tokens `w` (module doc).
pub(crate) fn construct(w: &[&str], indented: bool, target: Target) -> String {
    if indented {
        opcode(w)
    } else {
        match w.first() {
            Some(&"define") => define(target, &w[1..]),
            Some(&k @ ("declare" | "attributes")) => format!("a `{k}` line"),
            Some(g) if g.starts_with('@') => "a global's line".to_string(),
            _ => "a column-0 line".to_string(),
        }
    }
}

fn opcode(w: &[&str]) -> String {
    let mut at = usize::from(w.len() > 1 && w[0].starts_with('%') && w[1] == "=") * 2;
    while w
        .get(at)
        .is_some_and(|x| matches!(*x, "tail" | "musttail" | "notail"))
    {
        at += 1;
    }
    let Some(&op) = w.get(at) else {
        return "a line with no opcode".to_string();
    };
    if !(op.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') || op.starts_with("#dbg_")) {
        return format!("a line that starts with `{op}`");
    }
    if op == "call" {
        let callee = w[at..].iter().find(|x| x.starts_with('@'));
        return match callee.and_then(|c| c.strip_prefix("@llvm.")) {
            Some(name) => {
                let mut cut = name;
                while let Some((head, last)) = cut.rsplit_once('.') {
                    let b = last.as_bytes();
                    if !(b.len() > 1 && b"ipfv".contains(&b[0]) && b[1].is_ascii_digit()) {
                        break;
                    }
                    cut = head;
                }
                format!("intrinsic `llvm.{cut}`")
            }
            None if at == 0 => crate::llvm_gate_call::refused(w).unwrap_or("a call".into()),
            None => "a call".to_string(),
        };
    }
    if op.starts_with("#dbg_") {
        return format!("a debug record `{op}`");
    }
    if !LLVM_OPCODES.contains(&op) {
        return format!("a line that starts with `{op}`");
    }
    if !OPCODES.contains(&op) {
        return format!("instruction `{op}`");
    }
    // a `select` is named by its arms' type, past its condition
    let skip = match op {
        "select" => w[at..].iter().position(|x| *x == ",").map_or(1, |c| c + 1),
        _ => 1,
    };
    let rest = &w[at + skip..];
    match rest
        .iter()
        .position(|x| is_type(x) || matches!(*x, "[" | "{" | "<"))
    {
        Some(k) if is_type(rest[k]) => format!("`{op} {}`", rest[k]),
        Some(k) => format!("`{op} {}`", joined(&rest[k..k + span(&rest[k..])], true)),
        None => format!("`{op}`"),
    }
}

fn define(target: Target, w: &[&str]) -> String {
    let Some(name) = w.iter().position(|x| x.starts_with('@')) else {
        return "a `define` line with no name".to_string();
    };
    let head = &w[..name];
    let open = if head.last() == Some(&"}") {
        head.iter().rposition(|x| *x == "{").unwrap_or(0)
    } else {
        head.len().saturating_sub(1)
    };
    let result = joined(&head[open..], false);
    if !matches!(
        result.as_str(),
        "void" | "i8" | "i16" | "i32" | "i64" | "{ i8, i8 }" | "{ i16, i16 }" | "{ i32, i32 }"
    ) {
        return format!("a `{result}` result");
    }
    // the words before the result: `internal fastcc`, and the result's own
    // `noundef` and `range(...)`
    let mut words = &head[..open];
    if words.starts_with(&["internal", "fastcc"]) {
        words = &words[2..];
    } else if match target {
        Target::X86_64 | Target::Aarch64 => false,
        Target::Riscv32 | Target::Thumbv7em => true,
    } && words.first() == Some(&"dso_local")
    {
        words = &words[1..];
    }
    while let Some((&first, rest)) = words.split_first() {
        words = match first {
            "noundef" => rest,
            "range" if matches!(result.as_str(), "i8" | "i16" | "i32") => &rest[span(rest)..],
            other => return format!("a `define` line with `{other}`"),
        };
    }
    let after = &w[name + 1..];
    let params = if after.first() == Some(&"(") {
        span(after)
    } else {
        0
    };
    if params > 1 {
        let inner = &after[1..params - 1];
        let mut depth = 0;
        let mut start = 0;
        for k in 0..=inner.len() {
            // the list's end closes the last parameter, its brackets
            // balanced or not
            let x = inner.get(k).copied().unwrap_or(",");
            if x == "," && (depth == 0 || k == inner.len()) {
                if let Some(n) = param(&inner[start..k], target) {
                    return n;
                }
                start = k + 1;
            }
            depth += match x {
                "(" | "[" | "{" | "<" => 1,
                ")" | "]" | "}" | ">" => -1,
                _ => 0,
            };
        }
    }
    let odd = after[params..].iter().find(|x| {
        !(matches!(**x, "unnamed_addr" | "personality" | "ptr" | "{")
            || x.starts_with('#')
            || x.starts_with('!')
            || x.starts_with('@'))
    });
    match odd {
        Some(x) => format!("a `define` line with `{x}`"),
        None => "a `define` line of no production's order".to_string(),
    }
}

/// The name of a parameter of no production's shape, or `None`.
fn param(p: &[&str], target: Target) -> Option<String> {
    let (&ty, rest) = p.split_first()?;
    let attrs = &rest[..rest.len().saturating_sub(1)];
    let mut k = 0;
    if ty == "ptr" {
        while k < attrs.len() {
            let word = attrs[k];
            let len = if attrs.get(k + 1) == Some(&"(") {
                1 + span(&attrs[k + 1..])
            } else {
                1
            };
            let Some((_, operands)) = POINTER.iter().find(|(a, _)| *a == word) else {
                return Some(format!("a `ptr` parameter with `{word}`"));
            };
            let ok_init = word == "initializes" && len > 1 && {
                let s = joined(&attrs[k + 1..k + len], true);
                s.strip_prefix('(')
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
            };
            if len > 1
                && !ok_init
                && !operands
                    .split('|')
                    .any(|o| joined(&attrs[k + 1..k + len], true) == o)
            {
                return Some(format!(
                    "a `ptr` parameter with `{}`",
                    joined(&attrs[k..k + len], false)
                ));
            }
            k += if word == "align" { 2 } else { len };
        }
        return None;
    }
    if !matches!(ty, "i1" | "i8" | "i16" | "i32" | "i64") {
        return Some(format!("a `{ty}` parameter"));
    }
    while k < attrs.len() {
        k += match attrs[k] {
            "noundef" => 1,
            "zeroext" if ty == "i1" => 1,
            "zeroext" | "signext"
                if match target {
                    Target::X86_64 | Target::Thumbv7em | Target::Aarch64 => false,
                    Target::Riscv32 => true,
                } && matches!(ty, "i8" | "i16") =>
            {
                1
            }
            "range" => 1 + span(&attrs[k + 1..]),
            other => return Some(format!("an `{ty}` parameter with `{other}`")),
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::Target;
    /// The construct of each line no production takes (#516), as the
    /// lifter names it.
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
            let (indented, toks) = crate::llvm_lex::tokens(line).expect("lexes");
            let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
            assert_eq!(
                super::construct(&words, indented, crate::llvm_target::Target::X86_64),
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
                let (indented, toks) = crate::llvm_lex::tokens(line).expect("lexes");
                let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
                assert_eq!(
                    super::construct(&words, indented, target),
                    want,
                    "{line} ({target:?})"
                );
            }
        }
    }
}
