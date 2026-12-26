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

use crate::gate_dispatch::{candidates, indent, is_glued, matches_printed};
use crate::gate_index::ModuleIndex;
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
pub(crate) const PRODUCTIONS: [Production; 52] = [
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
    ("call_arr", true, crate::gate_call::call_arr),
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
        if !is_glued(toks, k, spaced) {
            out.push(' ');
        }
        out.push_str(&t.show());
    }
    out
}

/// What a line read by the gate is: its production and its tokens as both
/// gates print them.
pub(crate) type Gated = (&'static str, Vec<Tok>);

fn finish_match(
    text: &str,
    indented: bool,
    toks: Vec<Tok>,
    found: Option<&Production>,
    target: Target,
) -> Result<Gated, String> {
    match found {
        Some((p, _, _)) if !matches_printed(text, indent(indented, p), &toks, *p == "phi") => {
            Err(format!("{NOT_PRINTED}: `{}`", text.trim()))
        }
        Some((p, _, _)) => Ok((p, toks)),
        None => Err(no_shape(text, &toks, target)),
    }
}

/// The production line `text` (after `crate::line::text`) matches, and its
/// tokens; `Err` naming why it matches none. A line that matches must also
/// be byte for byte LLVM's printing of its tokens ([`printed`]), so every
/// text split after the gate (`" = "`, `' '`, `'@'`, `'('`, the commas)
/// cuts exactly between the gate's tokens.
pub(crate) fn gate(text: &str, target: Target) -> Result<Gated, String> {
    let (indented, toks) = lex(text)?;
    let found = candidates(indented, &toks)
        .iter()
        .map(|&idx| &PRODUCTIONS[idx])
        .find(|(_, ind, m)| {
            let mut c = Cur {
                t: &toks,
                i: 0,
                target,
            };
            *ind == indented && m(&mut c) && c.end()
        });
    finish_match(text, indented, toks, found, target)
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
    finish_match(text, indented, toks, found, target)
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
    index: &ModuleIndex<'_>,
    first: usize,
    lines: &[&str],
    meta_lines: &[&str],
    target: Target,
    calls: bool,
) -> Result<bool, (usize, String)> {
    let mut gated = Vec::with_capacity(lines.len());
    let mut has_call = false;
    for (k, raw) in lines.iter().enumerate() {
        let g = crate::line::text(raw)
            .and_then(|t| gate(t, target))
            .map_err(|e| (first + k, e))?;
        has_call |= g.0 == "call" || g.0 == "call_arr";
        gated.push(g);
    }
    crate::gate_names::check(first, &gated)?;
    crate::gate_phi::check(first, &gated)?;
    crate::gate_call::check(index, first, &gated, target, calls)?;
    crate::gate_module::check(index, first, meta_lines, &gated, target)?;
    Ok(has_call)
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
