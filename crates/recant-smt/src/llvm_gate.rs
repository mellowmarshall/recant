//! The checker's gate (#503's fourth re-check; #509 for every function),
//! written apart from the lifter's (`recant_lift::gate`). Trusted code,
//! with [`crate::llvm_ir`]. An allow list: each line of every function the
//! checker reads (the `define` line, each label, each body line, the `}`),
//! after the comment cut and the tail parser (`crate::llvm_tail::text`),
//! lexes into LLVM's tokens (`crate::llvm_lex`) and must be ONE production
//! of [`PRODUCTIONS`] whole: each production reads the line's token texts
//! as a slice, takes what it allows from the front and must leave nothing.
//! An operand is a type, attributes and flags from its kind's explicit
//! set, and ONE value token (a local name, a global name, an integer as
//! LLVM prints it for its type, or one of the kind's keywords); a `(`
//! where a value goes (a constant expression) is no production, but the
//! one shape a real panic call holds. A line of a production must be
//! LLVM's printing of its tokens byte for byte ([`llvm_printed`]), so
//! every split of the line's text after the gate cuts it between this
//! gate's tokens.
//!
//! The productions are the lines rustc writes in the real functions both
//! readers take (#509's scan: 154 functions, 5,566 lines), one per
//! instruction kind (`crate::llvm_gate_define`, `llvm_gate_int`,
//! `llvm_gate_mem`, `llvm_gate_flow`, and `llvm_gate_call` for a call the
//! inliner replaces, #766); the module lines a function depends
//! on have their own (`crate::llvm_gate_module`); a function
//! `crate::llvm_alloca` rewrites keeps to #503's narrower shapes too
//! (`crate::llvm_gate_touched`). These modules use `std` alone (the
//! gates' differential fuzzer compiles them as they are).

use crate::llvm_lex::{NAMED, Token, tokens};
use crate::llvm_target::Target;

/// The opcodes of LLVM's constant expressions (they name a refusal, and
/// LLVM prints ` (` after one).
pub(crate) const EXPRESSIONS: [&str; 18] = [
    "getelementptr",
    "bitcast",
    "ptrtoint",
    "inttoptr",
    "addrspacecast",
    "trunc",
    "zext",
    "sext",
    "icmp",
    "select",
    "add",
    "sub",
    "mul",
    "shl",
    "lshr",
    "ashr",
    "and",
    "or",
];

/// A production: its name, whether its line is indented, and whether a
/// line's token texts are it whole.
pub(crate) type Production = (&'static str, bool, fn(&[&str], Target) -> bool);

/// The productions of a function's lines, in the order they are tried.
pub(crate) const PRODUCTIONS: [Production; 51] = [
    ("define", false, crate::llvm_gate_define::define),
    ("label", false, crate::llvm_gate_flow::label),
    ("end", false, crate::llvm_gate_flow::end),
    ("blank", false, crate::llvm_gate_flow::blank),
    ("binary", true, crate::llvm_gate_int::binary),
    ("icmp", true, crate::llvm_gate_int::icmp),
    ("select", true, crate::llvm_gate_int::select),
    ("cast", true, crate::llvm_gate_int::cast),
    ("freeze", true, crate::llvm_gate_int::freeze),
    ("intrinsic", true, crate::llvm_gate_int::intrinsic),
    ("extractvalue", true, crate::llvm_gate_int::extractvalue),
    ("phi", true, crate::llvm_gate_flow::phi),
    ("load", true, crate::llvm_gate_mem::load),
    ("store", true, crate::llvm_gate_mem::store),
    ("load", true, crate::llvm_gate_wide128::load),
    ("binary", true, crate::llvm_gate_wide128::and),
    ("store", true, crate::llvm_gate_wide128::store),
    ("binary", true, crate::llvm_gate_wide128::lshr),
    ("binary", true, crate::llvm_gate_wide128::ashr),
    ("cast", true, crate::llvm_gate_wide128::trunc),
    ("binary", true, crate::llvm_gate_wide128::shl),
    ("binary", true, crate::llvm_gate_wide128::or),
    ("binary", true, crate::llvm_gate_wide128::add),
    ("binary", true, crate::llvm_gate_wide128::mul),
    ("icmp", true, crate::llvm_gate_wide128::icmp),
    ("cast", true, crate::llvm_gate_wide128::zext),
    ("cast", true, crate::llvm_gate_wide128::sext),
    ("binary", true, crate::llvm_gate_wide128::sub),
    ("binary", true, crate::llvm_gate_wide128::sdiv),
    ("freeze", true, crate::llvm_gate_wide128::freeze),
    ("intrinsic", true, crate::llvm_gate_wide128::abs),
    ("select", true, crate::llvm_gate_wide128::select),
    ("phi", true, crate::llvm_gate_wide128::phi),
    ("getelementptr", true, crate::llvm_gate_mem::getelementptr),
    ("alloca", true, crate::llvm_gate_mem::alloca),
    ("insertvalue", true, crate::llvm_gate_mem::insertvalue),
    ("lifetime", true, crate::llvm_gate_mem::lifetime),
    ("memcpy", true, crate::llvm_gate_mem::memcpy),
    ("memset", true, crate::llvm_gate_mem::memset),
    ("assume", true, crate::llvm_gate_flow::assume),
    ("scope", true, crate::llvm_gate_flow::scope),
    ("panic", true, crate::llvm_gate_flow::panic),
    ("call", true, crate::llvm_gate_call::call),
    ("scall", true, crate::llvm_gate_scall::scall),
    ("br", true, crate::llvm_gate_flow::br),
    ("switch_head", true, crate::llvm_gate_flow::switch_head),
    ("switch_case", true, crate::llvm_gate_flow::switch_case),
    ("switch_end", true, crate::llvm_gate_flow::switch_end),
    ("ret", true, crate::llvm_gate_flow::ret),
    ("unreachable", true, crate::llvm_gate_flow::unreachable),
    ("debug", true, crate::llvm_gate_flow::debug),
];

/// The tokens after `words` (one space apart), when `t` starts with them.
pub(crate) fn lit<'a, 'b>(t: &'a [&'b str], words: &str) -> Option<&'a [&'b str]> {
    words.split(' ').try_fold(t, |t, w| match t.split_first() {
        Some((h, rest)) if *h == w => Some(rest),
        _ => None,
    })
}

/// `t` after `words` when it starts with them, else `t`.
pub(crate) fn opt<'a, 'b>(t: &'a [&'b str], words: &str) -> &'a [&'b str] {
    lit(t, words).unwrap_or(t)
}

/// The tokens after one token that `ok` takes.
pub(crate) fn one<'a, 'b>(t: &'a [&'b str], ok: impl Fn(&str) -> bool) -> Option<&'a [&'b str]> {
    match t.split_first() {
        Some((h, rest)) if ok(h) => Some(rest),
        _ => None,
    }
}

pub(crate) fn local(s: &str) -> bool {
    s.starts_with('%')
}

/// An attribute group `#N`.
pub(crate) fn group(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A global other than the named ones.
pub(crate) fn global(s: &str) -> bool {
    s.strip_prefix('@').is_some_and(|n| !NAMED.contains(&n))
}

/// Digits as LLVM prints an integer: `0`, or no leading zero, after at
/// most one `-` (never `-0`).
fn printed(s: &str) -> bool {
    let (neg, d) = match s.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, s),
    };
    !d.is_empty()
        && d.bytes().all(|b| b.is_ascii_digit())
        && if d.starts_with('0') {
            d == "0" && !neg
        } else {
            true
        }
}

/// A count: an unsigned integer as LLVM prints it.
pub(crate) fn nat(s: &str) -> bool {
    printed(s) && !s.starts_with('-')
}

/// An alignment: a power of two up to `2^32`.
pub(crate) fn pow2(s: &str) -> bool {
    nat(s)
        && s.parse::<u64>()
            .is_ok_and(|v| v.is_power_of_two() && v <= 1 << 32)
}

/// An integer of width `w` (2 to 64) as LLVM prints it: signed.
pub(crate) fn int_of(s: &str, w: u32) -> bool {
    let half = match w {
        2..=64 => 1i128 << (w - 1),
        _ => return false,
    };
    printed(s) && s.parse::<i128>().is_ok_and(|v| -half <= v && v < half)
}

/// One value token of `iw`: a local, `true`/`false` (`i1`), an integer.
pub(crate) fn value<'a, 'b>(t: &'a [&'b str], w: u32) -> Option<&'a [&'b str]> {
    one(t, |s| {
        local(s) || (w == 1 && matches!(s, "true" | "false")) || int_of(s, w)
    })
}

/// An integer type of the subset: its width, and the rest.
pub(crate) fn width<'a, 'b>(t: &'a [&'b str]) -> Option<(u32, &'a [&'b str])> {
    let (h, rest) = t.split_first()?;
    let w = match *h {
        "i1" => 1,
        "i8" => 8,
        "i16" => 16,
        "i32" => 32,
        "i64" => 64,
        _ => return None,
    };
    Some((w, rest))
}

/// `range(iK lo, hi)`: `K` (`lo != hi`, non-empty), and the rest.
pub(crate) fn range<'a, 'b>(t: &'a [&'b str]) -> Option<(u32, &'a [&'b str])> {
    let (k, t) = width(lit(t, "range (")?)?;
    let (lo, t) = t.split_first().filter(|(s, _)| int_of(s, k))?;
    let (hi, t) = lit(t, ",")?.split_first().filter(|(s, _)| int_of(s, k))?;
    (lo != hi).then_some(())?;
    Some((k, lit(t, ")")?))
}

/// `%v =`.
pub(crate) fn def<'a, 'b>(t: &'a [&'b str]) -> Option<&'a [&'b str]> {
    lit(one(t, local)?, "=")
}

/// Is `rest` all that is left (nothing)?
pub(crate) fn whole(rest: Option<&[&str]>) -> bool {
    rest.is_some_and(<[&str]>::is_empty)
}

/// The text LLVM's printer writes for printed tokens `words`: a body line
/// indented by two spaces (a debug record, `record`, by four), the tokens apart by one space, except that
/// `(`, `)`, `]` and `,` follow the token before them and a token follows
/// `(` or `[` directly; a phi's `[ v, %l ]` is spaced inside (`spaced`);
/// ` (` follows a constant expression's opcode; `c"..."` and a string
/// attribute's `"k"="v"` are one.
pub(crate) fn llvm_printed(indented: bool, record: bool, words: &[&str], spaced: bool) -> String {
    let mut text = String::new();
    if indented {
        text.push_str(if record { "    " } else { "  " });
    }
    let string = |s: &str| s.starts_with('"');
    let word = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    for (k, w) in words.iter().enumerate() {
        let before = if k > 0 { words[k - 1] } else { "" };
        let tight = k == 0
            || match (before, *w) {
                (b, "(") if word(b) => !EXPRESSIONS.contains(&b),
                (",", "(") => false,
                (_, "(" | ")" | "," | ":") => true,
                (_, "]") => !spaced,
                ("(", _) => true,
                ("[", _) => !spaced,
                ("<", "{") | ("}", ">") => true,
                (b, s) if word(b) && string(s) => b == "c",
                (b, "=") if string(b) => true,
                ("=", s) if string(s) => k >= 2 && string(words[k - 2]),
                _ => false,
            };
        if !tight {
            text.push(' ');
        }
        text.push_str(w);
    }
    text
}

/// The production `line` (after `crate::llvm_tail::text`) is, and its
/// tokens; `Err` naming why it is none. A line of a production must be
/// LLVM's printing of its tokens byte for byte ([`llvm_printed`]): then
/// the checker's text splits after the gate (`" = "`, `' '`, `'@'`, `'('`,
/// [`crate::llvm_ir::split_top`]) cut the line between this gate's tokens.
pub(crate) fn gate(line: &str, target: Target) -> Result<(&'static str, Vec<Token>), String> {
    matched(line, &PRODUCTIONS, target)
}

/// The production of `table` `line` of a module of `target` is whole,
/// printed as LLVM prints it.
pub(crate) fn matched(
    line: &str,
    table: &[Production],
    target: Target,
) -> Result<(&'static str, Vec<Token>), String> {
    let (indented, toks) = tokens(line)?;
    let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
    match table
        .iter()
        .find(|(_, ind, m)| *ind == indented && m(&words, target))
    {
        Some((p, _, _))
            if llvm_printed(
                indented,
                matches!(*p, "debug" | "switch_case"),
                &words,
                *p == "phi",
            ) != line =>
        {
            Err(format!(
                "a line not as LLVM prints its tokens: `{}`",
                line.trim()
            ))
        }
        Some((p, _, _)) => Ok((p, toks)),
        None => Err(shapeless(line, &words, target)),
    }
}

/// Why a line of no production is refused: a constant expression (an
/// opcode, its flag words, then `(`) by name, else its shape and the
/// name of its construct (`crate::llvm_gate_construct`, #516).
pub(crate) fn shapeless(line: &str, names: &[&str], target: Target) -> String {
    // a word starts with a letter or `_`
    let word = |n: &&str| n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let opcode = (0..names.len()).find(|&i| {
        EXPRESSIONS.contains(&names[i])
            && names[i + 1..]
                .iter()
                .find(|n| !word(n))
                .is_some_and(|n| *n == "(")
    });
    match opcode.map(|i| names[i]) {
        Some(w) => format!("a constant expression operand (`{w} (`): `{}`", line.trim()),
        None => {
            let indented = line.starts_with(char::is_whitespace);
            let what = crate::llvm_gate_construct::construct(names, indented, target);
            format!("a line of no allowed shape: `{}` ({what})", line.trim())
        }
    }
}

/// The gate of the function whose lines are `lines` (the first is line
/// `first`, 1-based: the `define` line, up to its `}`) in module `ir` of
/// `target`: each line a production ([`gate`]), each local name at the
/// type of its one definition (`crate::llvm_gate_names`, #566), then the
/// module lines they depend on (`crate::llvm_gate_module::check`); a
/// `call` of a function of the module (`crate::llvm_gate_call`, #766)
/// taken only when `calls`. `Err`: the line and why.
pub(crate) fn function(
    ir: &str,
    first: usize,
    lines: &[&str],
    target: Target,
    calls: bool,
) -> Result<(), String> {
    let mut read = Vec::new();
    for (n, raw) in (first..).zip(lines) {
        let g = crate::llvm_tail::text(raw).and_then(|t| gate(t, target));
        read.push(g.map_err(|e| format!("line {n}: {e}"))?);
    }
    crate::llvm_gate_names::check(first, &read)?;
    crate::llvm_gate_phi::check(first, &read)?;
    let module: Vec<&str> = ir.lines().collect();
    crate::llvm_gate_call::check(&module, first, &read, calls)?;
    crate::llvm_gate_module::check(ir, first, &read, target)
}

#[cfg(test)]
mod tests {
    use super::gate as read;
    use crate::llvm_target::Target;

    /// The gate on an x86-64 module's line.
    fn gate(line: &str) -> Result<(&'static str, Vec<super::Token>), String> {
        read(line, Target::X86_64)
    }

    #[test]
    fn a_line_is_an_allowed_shape_whole() {
        for (line, p) in [
            ("start:", "label"),
            ("}", "end"),
            ("", "blank"),
            ("  %a = alloca [48 x i8], align 4", "alloca"),
            (
                "  call void @llvm.lifetime.start.p0(ptr nonnull %a)",
                "lifetime",
            ),
            (
                "  call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(16) %a, ptr noundef nonnull align 4 dereferenceable(16) @g, i64 16, i1 false)",
                "memcpy",
            ),
            (
                "  %q = getelementptr inbounds nuw i8, ptr %a, i64 16",
                "getelementptr",
            ),
            ("  store i32 %c, ptr %q, align 4", "store"),
            ("  ret void", "ret"),
            ("  %x = sub nuw i8 %a, %b", "binary"),
            ("  %c = icmp eq ptr %a, %b", "icmp"),
            ("  %s = select i1 %c, i8 -3, i8 %b", "select"),
            ("  %t = trunc nsw i64 %a to i16", "cast"),
            (
                "  %r = tail call noundef range(i32 0, -2147483648) i32 @llvm.abs.i32(i32 %a, i1 false)",
                "intrinsic",
            ),
            ("  %p = phi i1 [ %a, %b ], [ true, %c ]", "phi"),
            ("  switch i16 %0, label %def [", "switch_head"),
            ("    i16 2, label %bb4", "switch_case"),
            ("    i16 -1, label %bb4", "switch_case"),
            ("  ]", "switch_end"),
            (
                "    #dbg_declare(ptr poison, !4, !DIExpression(), !5)",
                "debug",
            ),
            (
                "define void @f(ptr noalias nofree noundef readonly captures(none) dereferenceable(32) %key, i32 noundef %c) unnamed_addr #14 personality ptr @rust_eh_personality !guid !328 {",
                "define",
            ),
        ] {
            assert_eq!(gate(line).map(|g| g.0), Ok(p), "{line}");
        }
        for (line, why) in [
            ("  ret void void", "no allowed shape"),
            ("  store i32 %c, ptr %q", "no allowed shape"),
            ("  store i32 %c, ptr %q, align 6", "no allowed shape"),
            ("  %x = mul i16 %a, 32768", "no allowed shape"),
            ("  %x = xor i32 %a, 00", "no allowed shape"),
            // #516: LLVM ends `%7` at its digits and reads `%07` as `%7`
            ("  %x = xor i32 %7x, 1", "no allowed shape"),
            ("  %x = xor i32 %07, 1", "not as LLVM prints it"),
            ("  %x = xor i32x %a, 1", "(`xor i32`)"),
            ("  switch i64 %0, label %def [", "(`switch i64`)"),
            ("  i16 2, label %bb4", "not as LLVM prints it"),
            ("    i16 32768, label %bb4", "no allowed shape"),
            // a debug record's word is no constant expression's flag
            (
                "  sext #dbg_value(ptr %d, !1, !DIExpression(), !2)",
                "no allowed shape",
            ),
            ("  %x = or i1 %a, 0", "no allowed shape"),
            ("  %x = ashr exact i32 %a, 1", "no allowed shape"),
            ("  %z = sext i32 %a to i32", "no allowed shape"),
            (
                "    #dbg_value(ptr !DIArgList(ptr %a), !4, !DIExpression(), !5)",
                "no allowed shape",
            ),
            ("  br label %a br label %b", "no allowed shape"),
            (
                "  call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(16) %a, ptr noundef nonnull align 4 dereferenceable(16) getelementptr inbounds (i8, ptr @g, i64 4), i64 16, i1 false)",
                "constant expression",
            ),
            (
                "  %\"x = y\" = getelementptr inbounds nuw i8, ptr %a, i64 1",
                "a name outside",
            ),
            ("\u{e9}ret void", "outside LLVM's tokens"),
            (
                "  %a = alloca [48 x i8], align 4, addrspace(5)",
                "no allowed shape",
            ),
            ("  %\"x = alloca [4 x i8]", "unclosed"),
            (
                "  %q =  getelementptr inbounds nuw i8, ptr %a, i64 16",
                "not as LLVM prints",
            ),
            ("  %\"a\" = alloca [48 x i8], align 4", "not as LLVM prints"),
            ("   ret void", "not as LLVM prints"),
            ("start :", "no allowed shape"),
            ("  store i32 %c , ptr %q, align 4", "not as LLVM prints"),
            ("  %p = phi i8 [ 0, %a ],[ %x, %b ]", "not as LLVM prints"),
        ] {
            assert!(gate(line).unwrap_err().contains(why), "{line}");
        }
    }

    /// The productions the second target added (#511), each on the line
    /// alone: taken on its target, refused on the other.
    #[test]
    fn each_target_takes_its_own_index_type_and_copy() {
        let gep = |t: &str| format!("  %p = getelementptr inbounds nuw i8, ptr %_0, {t} 48");
        let copy = |t: &str, n: &str| {
            format!(
                "  call void @llvm.memcpy.p0.p0.{t}(ptr noundef nonnull align 4 dereferenceable(48) %d, ptr noundef nonnull align 4 dereferenceable(48) %s, {n} 48, i1 false)"
            )
        };
        for (line, ours, theirs) in [
            (gep("i64"), Target::X86_64, Target::Riscv32),
            (gep("i32"), Target::Riscv32, Target::X86_64),
            (copy("i64", "i64"), Target::X86_64, Target::Riscv32),
            (copy("i32", "i32"), Target::Riscv32, Target::X86_64),
        ] {
            assert!(read(&line, ours).is_ok(), "{line} ({ours:?})");
            let e = read(&line, theirs).expect_err(&line);
            assert!(e.contains("no allowed shape"), "{line} ({theirs:?}): {e}");
        }
        // one target's intrinsic with the other's length: refused on both
        for line in [copy("i64", "i32"), copy("i32", "i64")] {
            for t in [Target::X86_64, Target::Riscv32] {
                let e = read(&line, t).expect_err(&line);
                assert!(e.contains("no allowed shape"), "{line} ({t:?}): {e}");
            }
        }
    }
}
