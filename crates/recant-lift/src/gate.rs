//! The lifter's gate (#503's fourth re-check; #509 for every function): an
//! allow list, not a deny list. Every line of every function the reader
//! takes (its `define` line, each label, each body line, its `}`), after
//! the comment cut and the tail parser (`crate::line::text`), must lex
//! into LLVM's tokens (`crate::lex`) and match ONE production of
//! [`PRODUCTIONS`], token by token, to its end. Nothing is skipped: an
//! operand is a type, attributes and flags from its kind's explicit set,
//! and exactly one value token (a local name, a global name, an integer
//! as LLVM prints it for its type, or one of the kind's keywords); a
//! constant expression matches no production but the one shape a real
//! panic call holds. A line that matches must also be byte for byte LLVM's
//! printing of its tokens ([`printed`]), so a split at `" = "`, `' '`,
//! `'@'`, `'('` or a comma reads a gate-passed line as its tokens do.
//!
//! The productions are the line shapes rustc writes in the real functions
//! both readers take (#509's scan: 154 functions, 5,566 lines), one per
//! instruction kind (`crate::gate_define`, `gate_int`, `gate_mem`,
//! `gate_flow`, and `gate_call` for a call the inliner replaces, #766); the module lines a function depends on have their own
//! (`crate::gate_module`). A function the local arrays' pass rewrites must
//! also keep to #503's narrower shapes (`crate::gate_touched`). recant-smt
//! has the same gate, written apart (`llvm_gate`). These modules use `std`
//! alone (the differential fuzzer of the two gates compiles them as they
//! are).

use crate::lex::{Tok, lex};
use crate::target::Target;

/// LLVM's constant-expression opcodes: one of them before `(` names the
/// refusal of a line that holds one (no production takes one, but the
/// real panic argument `inttoptr (i64 N to ptr)`).
pub(crate) const CONSTANT_EXPRESSIONS: [&str; 18] = [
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

/// The globals the productions name: none of them is a function's symbol,
/// a table, a copy's side or a panic's callee (each target's copy
/// intrinsic, `Target::memcpy`, too).
const NAMED: [&str; 7] = [
    "llvm.memcpy.p0.p0.i64",
    "llvm.memcpy.p0.p0.i32",
    "llvm.memset.p0.i64",
    "llvm.memset.p0.i32",
    "llvm.lifetime.start.p0",
    "llvm.lifetime.end.p0",
    "rust_eh_personality",
];

/// A production: its name, whether its line is indented, its matcher.
pub(crate) type Production = (&'static str, bool, fn(&mut Cur) -> bool);

/// The productions of a function's lines, in the order they are tried.
pub(crate) const PRODUCTIONS: [Production; 51] = [
    ("define", false, crate::gate_define::define),
    ("label", false, crate::gate_flow::label),
    ("end", false, crate::gate_flow::end),
    ("blank", false, crate::gate_flow::blank),
    ("binary", true, crate::gate_int::binary),
    ("icmp", true, crate::gate_int::icmp),
    ("select", true, crate::gate_int::select),
    ("cast", true, crate::gate_int::cast),
    ("freeze", true, crate::gate_int::freeze),
    ("intrinsic", true, crate::gate_int::intrinsic),
    ("extractvalue", true, crate::gate_int::extractvalue),
    ("phi", true, crate::gate_flow::phi),
    ("load", true, crate::gate_mem::load),
    ("store", true, crate::gate_mem::store),
    ("load", true, crate::gate_wide128::load),
    ("binary", true, crate::gate_wide128::and),
    ("store", true, crate::gate_wide128::store),
    ("binary", true, crate::gate_wide128::lshr),
    ("binary", true, crate::gate_wide128::ashr),
    ("cast", true, crate::gate_wide128::trunc),
    ("binary", true, crate::gate_wide128::shl),
    ("binary", true, crate::gate_wide128::or),
    ("binary", true, crate::gate_wide128::add),
    ("binary", true, crate::gate_wide128::mul),
    ("icmp", true, crate::gate_wide128::icmp),
    ("cast", true, crate::gate_wide128::zext),
    ("cast", true, crate::gate_wide128::sext),
    ("binary", true, crate::gate_wide128::sub),
    ("binary", true, crate::gate_wide128::sdiv),
    ("freeze", true, crate::gate_wide128::freeze),
    ("intrinsic", true, crate::gate_wide128::abs),
    ("select", true, crate::gate_wide128::select),
    ("phi", true, crate::gate_wide128::phi),
    ("getelementptr", true, crate::gate_mem::getelementptr),
    ("alloca", true, crate::gate_mem::alloca),
    ("insertvalue", true, crate::gate_mem::insertvalue),
    ("lifetime", true, crate::gate_mem::lifetime),
    ("memcpy", true, crate::gate_mem::memcpy),
    ("memset", true, crate::gate_mem::memset),
    ("assume", true, crate::gate_flow::assume),
    ("scope", true, crate::gate_flow::scope),
    ("panic", true, crate::gate_flow::panic),
    ("call", true, crate::gate_call::call),
    ("scall", true, crate::gate_scall::scall),
    ("br", true, crate::gate_flow::br),
    ("switch_head", true, crate::gate_flow::switch_head),
    ("switch_case", true, crate::gate_flow::switch_case),
    ("switch_end", true, crate::gate_flow::switch_end),
    ("ret", true, crate::gate_flow::ret),
    ("unreachable", true, crate::gate_flow::unreachable),
    ("debug", true, crate::gate_flow::debug),
];

/// A cursor over a line's tokens, in a module of `target` (#511: the
/// productions read the widths that follow from the pointer from it).
/// Each matcher moves it only past what it takes; [`Cur::attempt`] puts
/// it back when a branch fails.
pub(crate) struct Cur<'t> {
    pub(crate) t: &'t [Tok],
    pub(crate) i: usize,
    pub(crate) target: Target,
}

impl Cur<'_> {
    pub(crate) fn next(&mut self, ok: impl Fn(&Tok) -> bool) -> bool {
        let hit = self.t.get(self.i).is_some_and(ok);
        self.i += usize::from(hit);
        hit
    }
    /// The words of `words` (one space apart), in order.
    pub(crate) fn w(&mut self, words: &str) -> bool {
        words
            .split(' ')
            .all(|x| self.next(|t| matches!(t, Tok::Word(w) if w == x)))
    }
    /// `words` if they come next (the cursor stays when they do not).
    pub(crate) fn opt(&mut self, words: &str) -> bool {
        self.attempt(|c| c.w(words));
        true
    }
    pub(crate) fn p(&mut self, c: char) -> bool {
        self.next(|t| *t == Tok::Punct(c))
    }
    pub(crate) fn local(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Local(_)))
    }
    /// A global that is none of the productions' own names (a function's
    /// symbol, a table, a copy's side).
    pub(crate) fn global(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Global(n) if !NAMED.contains(&n.as_str())))
    }
    pub(crate) fn global_is(&mut self, n: &str) -> bool {
        self.next(|t| matches!(t, Tok::Global(g) if g == n))
    }
    /// The name of the global that comes next, taken.
    pub(crate) fn global_name(&mut self) -> Option<String> {
        let n = match self.t.get(self.i) {
            Some(Tok::Global(n)) => n.clone(),
            _ => return None,
        };
        self.i += 1;
        Some(n)
    }
    /// Any integer token (#503's touched shapes).
    pub(crate) fn int(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Int(_)))
    }
    /// An integer as LLVM prints a count: `0` or no leading zero, no sign.
    pub(crate) fn nat(&mut self) -> bool {
        self.next(|t| matches!(t, Tok::Int(n) if printed_int(n) && !n.starts_with('-')))
    }
    /// An alignment: a power of two, at most `2^32` (LLVM's largest).
    pub(crate) fn pow2(&mut self) -> bool {
        self.next(|t| {
            matches!(t, Tok::Int(n) if printed_int(n)
                && n.parse::<u64>().is_ok_and(|v| v.is_power_of_two() && v <= 1 << 32))
        })
    }
    /// An integer of `iw` as LLVM prints it: signed, in its range (`i1`
    /// has none: LLVM prints `true` and `false`).
    pub(crate) fn int_of(&mut self, w: u32) -> bool {
        self.next(|t| match t {
            Tok::Int(n) if (2..=64).contains(&w) && printed_int(n) => {
                let lo = -(1i128 << (w - 1));
                n.parse::<i128>().is_ok_and(|v| v >= lo && v < -lo)
            }
            _ => false,
        })
    }
    /// One value token of `iw`: a local name, `true`/`false` (`i1`), or an
    /// integer ([`Cur::int_of`]).
    pub(crate) fn val(&mut self, w: u32) -> bool {
        self.local() || (w == 1 && (self.w("true") || self.w("false"))) || self.int_of(w)
    }
    /// An integer type of the subset's widths: its width.
    pub(crate) fn ty_int(&mut self) -> Option<u32> {
        let w = match self.t.get(self.i) {
            Some(Tok::Word(x)) => match x.as_str() {
                "i1" => 1,
                "i8" => 8,
                "i16" => 16,
                "i32" => 32,
                "i64" => 64,
                _ => return None,
            },
            _ => return None,
        };
        self.i += 1;
        Some(w)
    }
    /// The target's index type (`Target::index`): a `usize`, a
    /// `getelementptr` index, a copy's length.
    pub(crate) fn index(&mut self) -> bool {
        let t = self.target.index();
        self.w(t)
    }
    /// `word(N)` with `N` a count.
    pub(crate) fn wn(&mut self, w: &str) -> bool {
        self.w(w) && self.p('(') && self.nat() && self.p(')')
    }
    /// `range(iK lo, hi)`: `K` (`lo != hi`, non-empty), or `None` (the
    /// cursor back) when it is not.
    pub(crate) fn range(&mut self) -> Option<u32> {
        let at = self.i;
        let k = (self.w("range") && self.p('('))
            .then(|| self.ty_int())
            .flatten()
            .filter(|&k| {
                self.int_of(k)
                    && self.p(',')
                    && self.int_of(k)
                    && self.t[self.i - 3] != self.t[self.i - 1]
                    && self.p(')')
            });
        if k.is_none() {
            self.i = at;
        }
        k
    }
    /// `%v =`: a defined value.
    pub(crate) fn def(&mut self) -> bool {
        self.local() && self.p('=')
    }
    /// Run `f`; on `false`, put the cursor back.
    pub(crate) fn attempt(&mut self, f: impl FnOnce(&mut Self) -> bool) -> bool {
        let at = self.i;
        let ok = f(self);
        if !ok {
            self.i = at;
        }
        ok
    }
    pub(crate) fn end(&self) -> bool {
        self.i == self.t.len()
    }
}

/// Is `n` an integer as LLVM prints one: `0`, or digits with no leading
/// zero, after at most one `-` (never `-0`)?
pub(crate) fn printed_int(n: &str) -> bool {
    let d = n.strip_prefix('-').unwrap_or(n);
    !d.is_empty()
        && d.bytes().all(|b| b.is_ascii_digit())
        && ((d == "0" && d == n) || !d.starts_with('0'))
}

/// Why a line whose tokens match a production is refused when its text is
/// not as LLVM prints them.
pub(crate) const NOT_PRINTED: &str = "a line not as LLVM prints its tokens";

/// The line LLVM's printer writes for `toks`: two spaces before a body
/// line (four before a debug record, `debug`), one space between tokens, none before `(`, `)`, `]` or `,` and
/// none after `(` or `[`; but a phi's `[ v, %l ]` is spaced inside
/// (`spaced`), a constant expression's opcode is followed by ` (`, `c` and
/// its string are one (`c"..."`), and so are a string attribute's
/// `"k"="v"`. A name is unquoted: the alphabet needs no quotes.
pub(crate) fn printed(indent: &str, toks: &[Tok], spaced: bool) -> String {
    let mut out = String::from(indent);
    for (k, t) in toks.iter().enumerate() {
        let before = k.checked_sub(1).map(|j| &toks[j]);
        let glued = match (before, t) {
            (None, _) => true,
            (Some(Tok::Word(w)), Tok::Punct('(')) => !CONSTANT_EXPRESSIONS.contains(&w.as_str()),
            (Some(Tok::Punct(',')), Tok::Punct('(')) => false,
            (_, Tok::Punct('(' | ')' | ',' | ':')) => true,
            (_, Tok::Punct(']')) => !spaced,
            (Some(Tok::Punct('(')), _) => true,
            (Some(Tok::Punct('[')), _) => !spaced,
            (Some(Tok::Punct('<')), Tok::Punct('{')) | (Some(Tok::Punct('}')), Tok::Punct('>')) => {
                true
            }
            (Some(Tok::Word(w)), Tok::Str(_)) => w == "c",
            (Some(Tok::Str(_)), Tok::Punct('=')) => true,
            (Some(Tok::Punct('=')), Tok::Str(_)) => k >= 2 && matches!(toks[k - 2], Tok::Str(_)),
            _ => false,
        };
        if !glued {
            out.push(' ');
        }
        out.push_str(&t.show());
    }
    out
}

/// The indent LLVM prints before a line of production `p`.
fn indent(indented: bool, p: &str) -> &'static str {
    match (indented, p) {
        (false, _) => "",
        (true, "debug" | "switch_case") => "    ",
        (true, _) => "  ",
    }
}

/// What a line read by the gate is: its production and its tokens as both
/// gates print them.
pub(crate) type Gated = (&'static str, Vec<Tok>);

/// The production line `text` (after `crate::line::text`) matches, and its
/// tokens; `Err` naming why it matches none. A line that matches must also
/// be byte for byte LLVM's printing of its tokens ([`printed`]), so every
/// text split after the gate (`" = "`, `' '`, `'@'`, `'('`, the commas)
/// cuts exactly between the gate's tokens.
pub(crate) fn gate(text: &str, target: Target) -> Result<Gated, String> {
    matched(text, &PRODUCTIONS, target)
}

/// The production of `table` that `text` matches whole in a module of
/// `target`, printed as LLVM prints it ([`gate`]); `Err` naming why none.
pub(crate) fn matched(text: &str, table: &[Production], target: Target) -> Result<Gated, String> {
    let (indented, toks) = lex(text)?;
    let found = table.iter().find(|(_, ind, m)| {
        let mut c = Cur {
            t: &toks,
            i: 0,
            target,
        };
        *ind == indented && m(&mut c) && c.end()
    });
    match found {
        Some((p, _, _)) if text != printed(indent(indented, p), &toks, *p == "phi") => {
            Err(format!("{NOT_PRINTED}: `{}`", text.trim()))
        }
        Some((p, _, _)) => Ok((p, toks)),
        None => Err(no_shape(text, &toks, target)),
    }
}

/// The refusal of a line of no production: a constant expression (an
/// opcode, its flag words, then `(`) by name, else its shape with the
/// name of its construct (`crate::gate_construct`, #516).
pub(crate) fn no_shape(text: &str, toks: &[Tok], target: Target) -> String {
    let expr = toks.iter().enumerate().find_map(|(i, t)| match t {
        Tok::Word(x) if CONSTANT_EXPRESSIONS.contains(&x.as_str()) => {
            // its flag words: words that start with a letter or `_` (a
            // debug record's `#dbg_...` is none, as for recant-smt)
            let flag = |t: &&Tok| matches!(t, Tok::Word(w) if !w.starts_with('#'));
            let next = toks[i + 1..].iter().find(|t| !flag(t));
            (next == Some(&Tok::Punct('('))).then(|| x.clone())
        }
        _ => None,
    });
    match expr {
        Some(x) => format!("a constant expression operand (`{x} (`): `{}`", text.trim()),
        None => {
            let what = crate::gate_construct::construct(
                toks,
                text.starts_with(char::is_whitespace),
                target,
            );
            format!("a line of no allowed shape: `{}` ({what})", text.trim())
        }
    }
}

/// The gate of the function whose lines are `lines` (the first is line
/// `first`, 1-based: its `define` line, up to its `}`) in module `ir` of
/// `target`: each line one production ([`gate`]), each local name at the
/// type of its one definition (`crate::gate_names`, #566), then the module
/// lines they depend on (`crate::gate_module::check`); each `call` of a
/// function of the module (`crate::gate_call`, #766) taken only when
/// `calls`. `Err`: the line and why.
pub(crate) fn function(
    ir: &str,
    first: usize,
    lines: &[&str],
    target: Target,
    calls: bool,
) -> Result<(), (usize, String)> {
    let mut gated = Vec::with_capacity(lines.len());
    for (k, raw) in lines.iter().enumerate() {
        let g = crate::line::text(raw).and_then(|t| gate(t, target));
        gated.push(g.map_err(|e| (first + k, e))?);
    }
    crate::gate_names::check(first, &gated)?;
    crate::gate_phi::check(first, &gated)?;
    let module: Vec<&str> = ir.lines().collect();
    crate::gate_call::check(&module, first, &gated, target, calls)?;
    crate::gate_module::check(ir, first, &gated, target)
}

#[cfg(test)]
mod tests {
    use super::{Target, Tok, gate as read};

    /// The production and the printed tokens of `text` (x86-64).
    fn gate(text: &str) -> Result<(&'static str, Vec<String>), String> {
        read(text, Target::X86_64).map(|(p, t)| (p, t.iter().map(Tok::show).collect()))
    }

    #[test]
    fn the_allowed_shapes_and_no_more() {
        let ok = [
            ("start:", "label"),
            ("}", "end"),
            ("", "blank"),
            ("  %s = alloca [48 x i8], align 4", "alloca"),
            (
                "  call void @llvm.lifetime.end.p0(ptr nonnull %s)",
                "lifetime",
            ),
            (
                "  tail call void @llvm.memcpy.p0.p0.i64(ptr noundef nonnull align 4 dereferenceable(12) %d, ptr noundef nonnull align 1 dereferenceable(12) @g, i64 12, i1 false)",
                "memcpy",
            ),
            (
                "  %p = getelementptr inbounds nuw i8, ptr %_0, i64 48",
                "getelementptr",
            ),
            ("  store i32 %counter, ptr %p, align 4", "store"),
            ("  ret void", "ret"),
            ("  %x = add nuw nsw i32 %a, -7", "binary"),
            ("  %c = icmp samesign ult i32 %a, %b", "icmp"),
            ("  %s = select i1 %c, i1 %a, i1 false", "select"),
            ("  %z = zext nneg i8 %a to i64", "cast"),
            (
                "  %r = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 16)",
                "intrinsic",
            ),
            ("  %p = phi i32 [ 0, %start ], [ %x, %bb1 ]", "phi"),
            ("  switch i16 %0, label %def [", "switch_head"),
            ("    i16 2, label %bb4", "switch_case"),
            ("    i16 -1, label %bb4", "switch_case"),
            ("  ]", "switch_end"),
            (
                "    #dbg_value(!DIArgList(i32 %a, i32 poison), !4, !DIExpression(DW_OP_LLVM_arg, 0), !5)",
                "debug",
            ),
            (
                "define void @f(i32 noundef %c, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %n) unnamed_addr #1 personality ptr @rust_eh_personality !guid !2 {",
                "define",
            ),
        ];
        for (line, p) in ok {
            assert_eq!(gate(line).map(|g| g.0), Ok(p), "{line}");
        }
        for (line, why) in [
            ("  ret void i32", "no allowed shape"),
            ("  ret", "no allowed shape"),
            ("ret void", "no allowed shape"),
            (
                "  store i32 %c, ptr getelementptr inbounds (i8, ptr %p, i64 4), align 4",
                "constant expression",
            ),
            (
                "  %\"a = b\" = getelementptr inbounds nuw i8, ptr %_0, i64 48",
                "a name outside",
            ),
            ("é  ret void", "outside LLVM's tokens"),
            ("  store i32 %c, ptr %p, align", "no allowed shape"),
            ("  store i32 %c, ptr %p, align 3", "no allowed shape"),
            ("  %x = add i8 %a, 128", "no allowed shape"),
            ("  %x = add i32 %a, 07", "no allowed shape"),
            // #516: LLVM ends `%7` at its digits and reads `%07` as `%7`
            ("  %x = add i32 %7x, 1", "no allowed shape"),
            ("  %x = add i32 %07, 1", "not as LLVM prints it"),
            ("  %x = add i32x %a, 1", "(`add i32`)"),
            ("  switch i64 %0, label %def [", "(`switch i64`)"),
            ("  i16 2, label %bb4", "not as LLVM prints it"),
            ("    i16 32768, label %bb4", "no allowed shape"),
            // a debug record's word is no constant expression's flag
            (
                "  sext #dbg_value(ptr %d, !1, !DIExpression(), !2)",
                "no allowed shape",
            ),
            ("  %x = add i32 %a, -0", "no allowed shape"),
            ("  %x = and i1 %a, 1", "no allowed shape"),
            ("  %x = add exact i32 %a, %b", "no allowed shape"),
            ("  %z = zext i32 %a to i8", "no allowed shape"),
            (
                "    #dbg_value(i32 !DIArgList(i32 %a), !4, !DIExpression(), !5)",
                "no allowed shape",
            ),
            (
                "  store i32 %a, ptr %p, align 4 store i32 %b, ptr %p, align 4",
                "no allowed shape",
            ),
            ("  %\"open = alloca [4 x i8], align 4", "unclosed"),
            (
                "  %p=getelementptr inbounds nuw i8, ptr %_0, i64 48",
                "not as LLVM prints",
            ),
            ("  %\"s\" = alloca [48 x i8], align 4", "not as LLVM prints"),
            ("\tret void", "not as LLVM prints"),
            ("  ret  void", "not as LLVM prints"),
            (
                "  %p = phi i32 [0, %start], [ %x, %bb1 ]",
                "not as LLVM prints",
            ),
            (
                "  call void @llvm.lifetime.end.p0 (ptr nonnull %s)",
                "not as LLVM prints",
            ),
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
