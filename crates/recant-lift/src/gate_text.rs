//! The module's text, before any reading (#509, its review and its
//! re-check). Each reader finds a `define`, a global's definition, a
//! `declare`, an attribute group and the data layout by raw text lines,
//! and cuts a comment at `;`. So the module must be text where every line
//! holds exactly one top-level entity or one part of one, and where what
//! LLVM's lexer reads on a line is what these rules classified. In order:
//!
//! - **Bytes** ([`BYTE`]): `\n` and the printable ASCII bytes ` ` to `~`
//!   only (a bare `\r` ends a comment for LLVM, not for the readers).
//! - **Strings** ([`NEWLINE`]): no string is open at a newline.
//! - **Every line lexes to its end** ([`LEX`], `crate::lex_line`): its
//!   comment cut at the first `;` outside a string; no `/` (no block
//!   comment); no line ends with white space. Each token ends where LLVM's
//!   lexer ends it, no two tokens but `c"..."` are glued, and every id is
//!   LLVM's printing of its number (#516; `crate::lex_line`), so `#03` and
//!   `#3` cannot both pass as two names.
//! - **Line kinds** ([`KIND`]): at the module level a blank line, a `;`
//!   comment, or, at column 0, `source_filename = "s"`, `target triple =
//!   "s"` and `target datalayout = "s"` (each whole), a global `@g = ...`,
//!   `declare ... @f(...`, `define ... @f(... {` (`{` its last token),
//!   `attributes #N = {...}` or metadata `!m = ...`. In a body, to the line
//!   that is `}` alone: a blank line, a `;` comment, a label alone, or an
//!   indented line. After a line's own start, no token begins another
//!   entity: no word of [`STARTS`], no name followed by `=`, no label
//!   shape (`x :` outside brackets), and outside brackets no instruction
//!   word of LLVM 23's parser ([`INSTRUCTIONS`], `#dbg_...`; #516: those
//!   with a result too, as LLVM numbers an instruction written without
//!   `%N =`), but a constant expression's opcode (its flags, then `(`).
//!   Every line's brackets balance, but a `define` line's last `{`, the
//!   `}` line, and a `switch` line's last `[` with its `  ]` line (rustc's
//!   two multi-line shapes).
//! - **Header order** ([`KIND`]): the target lines come before the first
//!   global, `declare`, `define`, attribute group or metadata line.
//! - **The data layout** ([`LAYOUT`]): exactly one line, rustc's layout
//!   of one target of `crate::target`: the module's target (#511).
//! - **The triple** ([`TRIPLE`]): at most one line, the same target's.
//! - **One definition per name** ([`TWICE`]): no global, `declare` or
//!   `define` name, attribute group or metadata name twice, after
//!   canonicalizing quoted and hex-escaped `@` names as LLVM unescapes them
//!   (#591; `@N` stays distinct from `@"N"`).
//!
//! The word lists are LLVM 23.1.1's (`crate::gate_words`). recant-smt has
//! the same rules, written apart (`llvm_gate_text`).

use crate::gate_words::{EXPRESSION_FLAGS, EXPRESSIONS, INSTRUCTIONS, STARTS};
use crate::lex_line::{T, line, line_into};
use crate::target::Target;
use std::borrow::Cow;

/// Why a module with a byte outside the alphabet is refused.
pub(crate) const BYTE: &str = "a byte outside the module alphabet";
/// Why a module whose string holds a raw newline is refused.
pub(crate) const NEWLINE: &str = "a string that holds a raw newline (rustc writes `\\0A`)";
/// Why a module line that does not lex to its end is refused.
pub(crate) const LEX: &str = "a module line that does not lex";
/// Why a module with a line of no allowed kind is refused.
pub(crate) const KIND: &str = "a module line of no allowed kind";
/// Why a module without exactly one rustc data layout is refused.
pub(crate) const LAYOUT: &str = "not exactly one data layout, rustc's";
/// Why a module whose triple is not its layout's target's is refused.
pub(crate) const TRIPLE: &str = "a target triple not the data layout's target's";
/// Why a module that defines a name twice is refused.
pub(crate) const TWICE: &str = "a name defined twice in the module";

/// The first line (1-based) of `ir` that ends inside a string, outside a
/// `;` comment: LLVM's lexer reads a string to its closing `"`.
pub(crate) fn newline(ir: &str) -> Option<usize> {
    let (mut quoted, mut comment, mut line) = (false, false, 1);
    for b in ir.bytes() {
        match b {
            b'\n' if quoted => return Some(line),
            b'\n' => {
                comment = false;
                line += 1;
            }
            _ if comment => {}
            b'"' => quoted = !quoted,
            b';' if !quoted => comment = true,
            _ => {}
        }
    }
    quoted.then_some(line)
}

/// The line's text before its `;` comment (outside a string).
pub(crate) fn uncommented(l: &str) -> &str {
    let mut quoted = false;
    let at = l.char_indices().find(|&(_, c)| {
        quoted ^= c == '"';
        c == ';' && !quoted
    });
    at.map_or(l, |(i, _)| &l[..i])
}

/// The net bracket depth of `t`, or `None` when it closes one it did not
/// open.
fn depth(t: &[T<'_>]) -> Option<i32> {
    let mut d = 0;
    for x in t {
        match x {
            T::Punct('(' | '[' | '{' | '<') => d += 1,
            T::Punct(')' | ']' | '}' | '>') => d -= 1,
            _ => {}
        }
        if d < 0 {
            return None;
        }
    }
    Some(d)
}

/// Is the word at `i` a constant expression's opcode: a word of
/// [`EXPRESSIONS`], its flags, then `(`?
fn expression(t: &[T<'_>], i: usize) -> bool {
    let is = |k: usize, of: &[&str]| matches!(t.get(k), Some(T::Word(w)) if of.contains(w));
    let mut k = i + 1;
    while is(k, &EXPRESSION_FLAGS) {
        k += 1;
    }
    is(i, &EXPRESSIONS) && t.get(k) == Some(&T::Punct('('))
}

/// Does a token at `k` or later begin another entity or instruction (an
/// instruction start counts at depth 0 only, after `from`)?
fn second_start(t: &[T<'_>], k: usize, from: usize) -> bool {
    let mut d = 0;
    for (i, x) in t.iter().enumerate() {
        match x {
            T::Punct('(' | '[' | '{' | '<') => d += 1,
            T::Punct(')' | ']' | '}' | '>') => d -= 1,
            _ => {}
        }
        if i < k {
            continue;
        }
        let next = t.get(i + 1);
        let hit = match x {
            T::Word(w) if STARTS.contains(w) => true,
            T::Name(_) => next == Some(&T::Punct('=')),
            T::Word(_) | T::Num => d == 0 && next == Some(&T::Punct(':')),
            _ => false,
        };
        let opcode = match x {
            T::Word(w) => INSTRUCTIONS.contains(w) && !expression(t, i),
            T::Group(g) => g.starts_with("#dbg"),
            _ => false,
        };
        if hit || (opcode && d == 0 && i >= from) {
            return true;
        }
    }
    false
}

/// Canonical symbol identity of an entity's sigil-prefixed token `raw` (#591):
/// numbered `@N` stays distinct from named `@"N"`, while `@"x"` and hex-escaped
/// `@"\78"` match `@x` as in `LLLexer::UnEscapeLexed`.
fn canon_entity(raw: &str) -> (u8, Cow<'_, [u8]>) {
    let sigil = raw.as_bytes()[0];
    let body = &raw[1..];
    if let Some(inner) = body.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let bytes = inner.as_bytes();
        let (mut i, mut out) = (0, Vec::with_capacity(bytes.len()));
        while i < bytes.len() {
            if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'\\') {
                out.push(b'\\');
                i += 2;
            } else if bytes[i] == b'\\'
                && let Some(hx) = bytes.get(i + 1..i + 3)
                && hx.iter().all(u8::is_ascii_hexdigit)
                && let Ok(s) = std::str::from_utf8(hx)
                && let Ok(v) = u8::from_str_radix(s, 16)
            {
                out.push(v);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        (sigil, Cow::Owned(out))
    } else if sigil == b'@' && !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) {
        (b'0', Cow::Borrowed(body.as_bytes()))
    } else {
        (sigil, Cow::Borrowed(body.as_bytes()))
    }
}

/// What a module-level line is: its kind and the name it defines.
fn entity<'a>(t: &[T<'a>], l: &'a str) -> Option<(&'static str, Option<&'a str>)> {
    let word = |k: usize, w: &str| matches!(t.get(k), Some(T::Word(x)) if *x == w);
    let eq = |k: usize| t.get(k) == Some(&T::Punct('='));
    let string_line =
        |n: usize| t.len() == n + 2 && eq(n) && matches!(t.get(n + 1), Some(T::Str(_)));
    if word(0, "source_filename") && string_line(1) {
        return Some(("source", None));
    }
    if word(0, "target") && word(1, "triple") && string_line(2) {
        return Some(("triple", None));
    }
    if word(0, "target") && word(1, "datalayout") && string_line(2) {
        return Some(("layout", None));
    }
    // the first `sigil` token outside string literals, cut at its closing
    // quote or at the first character outside `[-$._A-Za-z0-9]` (` `, `(`, `=`)
    let named = |sigil: u8| -> Option<&'a str> {
        let s = uncommented(l);
        let mut q = false;
        let at = s.bytes().enumerate().find_map(|(i, b)| {
            let hit = !q && b == sigil;
            q ^= b == b'"';
            hit.then_some(i)
        })?;
        let rest = &s[at..];
        let end = if rest.as_bytes().get(1) == Some(&b'"') {
            2 + rest[2..].find('"')? + 1
        } else {
            1 + rest[1..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'$' | b'.' | b'_'))
                .count()
        };
        Some(&rest[..end])
    };
    match t.first()? {
        T::Name('@') if eq(1) => Some(("global", named(b'@'))),
        T::Name('!') if eq(1) => {
            let n = named(b'!')?;
            (!n.starts_with("!\"")).then_some(("metadata", Some(n)))
        }
        T::Word(w @ ("declare" | "define")) => {
            let at = t.iter().position(|x| *x == T::Name('@'))?;
            let call = t.get(at + 1) == Some(&T::Punct('('));
            let kind = if *w == "define" { "define" } else { "declare" };
            let body = kind == "declare" || t.last() == Some(&T::Punct('{'));
            (call && body).then(|| (kind, named(b'@')))
        }
        T::Word("attributes") if eq(2) => match t.get(1) {
            Some(T::Group(g)) if g[1..].bytes().all(|b| b.is_ascii_digit()) => {
                Some(("attributes", Some(*g)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Whether module line `l` defines entity `want_raw` of kind `want_kind` (`#583`, `#591`).
pub(crate) fn module_def_is(l: &str, want_kind: &str, want_raw: &str) -> bool {
    let Some(t) = (!l.starts_with(' '))
        .then(|| line(uncommented(l), false).ok())
        .flatten()
    else {
        return false;
    };
    matches!(entity(&t, l), Some((k, Some(n))) if k == want_kind && canon_entity(n) == canon_entity(want_raw))
}

/// LLVM IR text that has passed the module-text gate ([`gate`]): its
/// bytes, strings, line kinds, target data layout, optional matching triple
/// and unique top-level names are checked.
#[derive(Debug)]
pub struct Gated<'a> {
    ir: &'a str,
    target: Target,
}

impl<'a> Gated<'a> {
    /// The gated LLVM IR text.
    pub(crate) fn ir(&self) -> &'a str {
        self.ir
    }

    /// The target named by the module's data layout.
    pub(crate) fn target(&self) -> Target {
        self.target
    }
}

/// Run the module-text gate on `ir` once, charging `LiftIr` for the gated
/// bytes.
pub fn gate(ir: &str) -> Result<Gated<'_>, (usize, String)> {
    recant_meter::charge(recant_meter::Unit::LiftIr, ir.len() as u64);
    Ok(Gated {
        ir,
        target: text(ir)?,
    })
}

/// Map a module-text gate refusal to `Error::Unsupported` for `name`.
pub(crate) fn error(name: &str, (line, construct): (usize, String)) -> crate::error::Error {
    crate::error::Error::Unsupported {
        func: name.to_string(),
        line,
        construct,
    }
}

/// The module text `ir` by the rules of the module doc, in order: its
/// target; `Err`: the line (1-based; 0 for the whole module) and why.
fn text(ir: &str) -> Result<Target, (usize, String)> {
    let mut line_no = 1;
    for b in ir.bytes() {
        match b {
            b'\n' => line_no += 1,
            b' '..=b'~' => {}
            _ => return Err((line_no, format!("{BYTE}: 0x{b:02X}"))),
        }
    }
    if let Some(n) = newline(ir) {
        return Err((n, NEWLINE.to_string()));
    }
    // 0: module level, 1: a body, 2: a `switch`'s cases
    let (mut state, mut entities, mut layouts, mut triples) = (0, false, Vec::new(), Vec::new());
    let mut names = std::collections::HashSet::new();
    let mut t = Vec::new();
    for (k, l) in ir.split('\n').enumerate() {
        let n = k + 1;
        let kind = |why: &str| Err((n, format!("{KIND}: {why}: `{l}`")));
        if l.ends_with(' ') {
            return kind("white space at its end");
        }
        let indented = l.starts_with(' ');
        line_into(uncommented(l), indented, &mut t)
            .map_err(|e| (n, format!("{LEX}: {e}: `{l}`")))?;
        match state {
            1 | 2 if l == "}" && state == 1 => state = 0,
            1 | 2 if l.starts_with('}') => return kind("a body's end that is not `}` alone"),
            2 if l == "  ]" => state = 1,
            1 | 2 if t.is_empty() => {}
            1 | 2 if !indented => {
                if t != [T::Label] {
                    return kind("a column-0 body line that is no label alone");
                }
            }
            1 | 2 => {
                let mut from = usize::from(
                    matches!(t.first(), Some(T::Name('%'))) && t.get(1) == Some(&T::Punct('=')),
                ) * 2;
                if matches!(t.get(from), Some(T::Word("tail" | "musttail" | "notail"))) {
                    from += 1;
                    if !matches!(t.get(from), Some(T::Word("call"))) {
                        return kind("a call modifier without `call` on the same line");
                    }
                }
                if second_start(&t, 1, from + 1) {
                    return kind("a second entity or instruction on a body line");
                }
                let switch = state == 1 && matches!(t.get(from), Some(T::Word("switch")));
                match depth(&t) {
                    Some(0) => {}
                    Some(1) if switch && t.last() == Some(&T::Punct('[')) => state = 2,
                    _ => return kind("unbalanced brackets"),
                }
            }
            _ if t.is_empty() && !indented => {}
            _ if indented => return kind("an indented module line"),
            _ => {
                let Some((what, name)) = entity(&t, l) else {
                    return kind("no entity of a listed kind");
                };
                let own = if matches!(what, "global" | "metadata") {
                    2
                } else {
                    1
                };
                if second_start(&t, own, 1) {
                    return kind("a second entity on one line");
                }
                let open = if what == "define" { Some(1) } else { Some(0) };
                if depth(&t) != open {
                    return kind("unbalanced brackets");
                }
                if matches!(what, "layout" | "triple") && entities {
                    return kind("a target line after the module's first entity");
                }
                match what {
                    "layout" => layouts.push((n, t[3])),
                    "triple" => triples.push((n, t[3])),
                    _ => {}
                }
                if let Some(d) = name
                    && !names.insert(canon_entity(d))
                {
                    return Err((n, format!("{TWICE}: `{d}`")));
                }
                entities |= !matches!(what, "source" | "layout" | "triple");
                state = usize::from(what == "define");
            }
        }
    }
    if state != 0 {
        return Err((0, format!("{KIND}: a `define` with no closing `}}`")));
    }
    let matches_quoted = |tok: T<'_>, want: &str| match tok {
        T::Str(s) => s.strip_prefix('"').and_then(|r| r.strip_suffix('"')) == Some(want),
        _ => false,
    };
    let target = match layouts.as_slice() {
        [(n, s)] => Target::ALL
            .into_iter()
            .find(|t| matches_quoted(*s, t.layout()))
            .ok_or_else(|| (*n, format!("{LAYOUT}: another layout string")))?,
        _ => return Err((0, format!("{LAYOUT}: {} lines", layouts.len()))),
    };
    match triples.as_slice() {
        [] => Ok(target),
        [(_, s)] if target.triples().iter().any(|tr| matches_quoted(*s, tr)) => Ok(target),
        [(n, _)] => {
            let want = match target.triples() {
                [one] => format!("`{one}`"),
                many => format!("one of {}", many.join(", ")),
            };
            Err((*n, format!("{TRIPLE}: not {want}")))
        }
        _ => Err((0, format!("{TRIPLE}: {} lines", triples.len()))),
    }
}
