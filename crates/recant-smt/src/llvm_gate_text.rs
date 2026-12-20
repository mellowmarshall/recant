//! The checker's rules of the module's text (#509, its review and its
//! re-check), written apart from the lifter's (`recant_lift::gate_text`).
//! Trusted code. The checker finds definitions by raw text lines and cuts
//! a comment at `;`, so before any reading every line of the module must
//! hold exactly one top-level entity or one part of one, and LLVM's lexer
//! must read on it what these rules classified:
//!
//! 1. every byte is `\n` or printable ASCII;
//! 2. no string is open at a newline;
//! 3. every line lexes to its end (`crate::llvm_lex_line`; no `/`, so no
//!    block comment) and does not end with white space;
//! 4. every line is of an allowed kind, and no token after its own start
//!    begins another entity (a word of [`STARTS`], a name followed by `=`,
//!    a label shape outside brackets) or, outside brackets, an
//!    instruction (any word of [`OPCODES`], with a result or not, as LLVM
//!    numbers an instruction with no `%N =`, #516; `#dbg_...`), but a
//!    constant expression (an opcode, its flags, `(`); `source_filename`, `target
//!    triple` and `target datalayout` lines are whole (a word or two, `=`,
//!    one string); a label line is the label alone; brackets balance on
//!    every line but a `define` line's last `{`, the `}` line, and a
//!    `switch` line's last `[` with its `  ]` line;
//! 5. the target lines come before the first other entity;
//! 6. exactly one `target datalayout` line, rustc's string of one target
//!    of `crate::llvm_target` (the module's target, #511), and at most one
//!    `target triple` line, that target's;
//! 7. no global, `declare` or `define` name, attribute group or metadata
//!    name twice, after canonicalizing quoted and `\HH`/`\\`-escaped `@`
//!    names as LLVM unescapes them (#591; `@N` stays distinct from `@"N"`).
//!
//! The word lists are LLVM 23.1.1's (`crate::llvm_gate_words`); with the
//! `@`, `%` and `!` names followed by `=` (a `$` is no token), [`STARTS`]
//! is the list of `LLParser::parseTopLevelEntities`. The lexer ends each
//! token where LLVM ends it, refuses two tokens glued but `c"..."`, and
//! refuses an id not as LLVM prints it (#516), so a name compared as text
//! here is the number LLVM compares.
//! Each refusal names its rule ([`BYTE`], [`NEWLINE`], [`LEX`], [`KIND`],
//! [`LAYOUT`], [`TRIPLE`], [`TWICE`]) and its line.

use crate::llvm_gate_words::{EXPRESSIONS, FLAGS, OPCODES, STARTS};
use crate::llvm_lex_line::{Tok, tokens};
use crate::llvm_target::Target;

/// The refusal of a byte outside the alphabet.
pub(crate) const BYTE: &str = "a byte outside the module alphabet";
/// The refusal of a string open at a newline.
pub(crate) const NEWLINE: &str = "a string that holds a raw newline (rustc writes `\\0A`)";
/// The refusal of a line that does not lex to its end.
pub(crate) const LEX: &str = "a module line that does not lex";
/// The refusal of a line of no allowed kind.
pub(crate) const KIND: &str = "a module line of no allowed kind";
/// The refusal of a module without exactly one rustc data layout.
pub(crate) const LAYOUT: &str = "not exactly one data layout, rustc's";
/// The refusal of a triple that is not the layout's target's.
pub(crate) const TRIPLE: &str = "a target triple not the data layout's target's";
/// The refusal of a name defined twice.
pub(crate) const TWICE: &str = "a name defined twice in the module";

/// The line (1-based) where a string of `ir` is open at a newline: a `"`
/// opens or closes one, a `;` outside one starts a comment to the line's
/// end.
pub(crate) fn newline(ir: &str) -> Option<usize> {
    let mut open = false;
    for (k, l) in ir.split('\n').enumerate() {
        for c in l.bytes() {
            match c {
                b'"' => open = !open,
                b';' if !open => break,
                _ => {}
            }
        }
        if open {
            return Some(k + 1);
        }
    }
    None
}

/// `l` without its comment: from the first `;` outside a string.
pub(crate) fn code(l: &str) -> &str {
    let mut open = false;
    for (i, c) in l.bytes().enumerate() {
        match c {
            b'"' => open = !open,
            b';' if !open => return &l[..i],
            _ => {}
        }
    }
    l
}

/// The bracket depth after each token, or `None` if one closes below 0.
fn depths(t: &[Tok]) -> Option<Vec<i32>> {
    let mut d = 0;
    let mut out = Vec::with_capacity(t.len());
    for (c, x) in t {
        if *c == b'p' {
            d += match *x {
                "(" | "[" | "{" | "<" => 1,
                ")" | "]" | "}" | ">" => -1,
                _ => 0,
            };
        }
        if d < 0 {
            return None;
        }
        out.push(d);
    }
    Some(out)
}

/// Does the word at `i` open a constant expression (one of
/// [`EXPRESSIONS`], words of [`FLAGS`], then `(`), an operand?
fn constant(t: &[Tok], i: usize) -> bool {
    let flags = t[i + 1..]
        .iter()
        .take_while(|(c, x)| *c == b'w' && FLAGS.contains(x))
        .count();
    EXPRESSIONS.contains(&t[i].1) && t.get(i + 1 + flags) == Some(&(b'p', "("))
}

/// Does a token from `k` on begin another entity, or (outside brackets,
/// from `from` on) an instruction?
fn another(t: &[Tok], k: usize, from: usize) -> bool {
    let mut d = 0;
    (0..t.len()).any(|i| {
        let (c, x) = t[i];
        if c == b'p' {
            d += match x {
                "(" | "[" | "{" | "<" => 1,
                ")" | "]" | "}" | ">" => -1,
                _ => 0,
            };
        }
        let eq = t.get(i + 1) == Some(&(b'p', "="));
        let colon = t.get(i + 1) == Some(&(b'p', ":"));
        let starts = c == b'w' && STARTS.contains(&x);
        let named = b"%@$!".contains(&c) && eq;
        let label = (c == b'w' || c == b'0') && colon && d == 0;
        let opcode = ((c == b'w' && OPCODES.contains(&x) && !constant(t, i))
            || (c == b'#' && x.starts_with("#dbg")))
            && d == 0
            && i >= from;
        i >= k && (starts || named || label || opcode)
    })
}

/// LLVM's symbol key for a top-level name token `tok` (#591): numbered `@N`
/// carries tag `b'N'` (distinct from named `@"N"`), while quoted `@"..."`
/// unescapes `\\` and `\HH` hex pairs to match unquoted `@...`.
pub(crate) fn symbol_key(tok: &str) -> Vec<u8> {
    let kind = tok.as_bytes()[0];
    let rest = &tok[1..];
    let Some(quoted) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        let tag = if kind == b'@' && rest.bytes().all(|b| b.is_ascii_digit()) {
            b'N'
        } else {
            kind
        };
        let mut key = vec![tag];
        key.extend_from_slice(rest.as_bytes());
        return key;
    };
    let mut key = vec![kind];
    let mut it = quoted.bytes();
    while let Some(c) = it.next() {
        if c == b'\\' {
            let mut look = it.clone();
            if look.next() == Some(b'\\') {
                it = look;
                key.push(b'\\');
                continue;
            }
            let mut hex = it.clone();
            if let (Some(h), Some(l)) = (hex.next(), hex.next())
                && let (Some(hi), Some(lo)) = ((h as char).to_digit(16), (l as char).to_digit(16))
            {
                it = hex;
                key.push((hi * 16 + lo) as u8);
                continue;
            }
        }
        key.push(c);
    }
    key
}

/// What a module-level line (tokens `t`) is, and the name token it defines.
fn entity<'a>(t: &[Tok<'a>]) -> Option<(&'static str, Option<&'a str>)> {
    let ws: Vec<&str> = t.iter().take(2).map(|x| x.1).collect();
    let one_string = |n: usize| t.len() == n + 2 && t[n] == (b'p', "=") && t[n + 1].0 == b'"';
    match ws.as_slice() {
        ["source_filename", ..] if one_string(1) => return Some(("source", None)),
        ["target", "triple"] if one_string(2) => return Some(("triple", None)),
        ["target", "datalayout"] if one_string(2) => return Some(("layout", None)),
        _ => {}
    }
    let eq = t.get(1) == Some(&(b'p', "="));
    match t.first()? {
        (b'@', n) if eq => Some(("global", Some(*n))),
        (b'!', n) if eq && !n.starts_with("!\"") => Some(("metadata", Some(*n))),
        (b'w', w @ ("declare" | "define")) => {
            let at = t.iter().position(|x| x.0 == b'@')?;
            let called = t.get(at + 1) == Some(&(b'p', "("));
            let opened = *w == "declare" || t.last() == Some(&(b'p', "{"));
            let kind = if *w == "define" { "define" } else { "declare" };
            (called && opened).then_some((kind, Some(t[at].1)))
        }
        (b'w', "attributes") if t.get(2) == Some(&(b'p', "=")) => match t.get(1) {
            Some((b'#', g)) if g[1..].bytes().all(|b| b.is_ascii_digit()) => {
                Some(("attributes", Some(*g)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// `(kind, symbol_key)` of a named module-level line (`#583`, `#591`).
pub(crate) fn module_key(l: &str) -> Option<(&'static str, Vec<u8>)> {
    let t = (!l.starts_with(' ')).then(|| tokens(code(l), false).ok())??;
    let (kind, name) = entity(&t)?;
    Some((kind, symbol_key(name?)))
}

/// LLVM IR text that has passed the checker's module-text gate ([`gate`]):
/// its bytes, strings, line kinds, target data layout, optional matching
/// triple and unique top-level names are checked.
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

/// Run the module-text gate on `ir` once, charging `SmtIr` for the gated
/// bytes.
pub fn gate(ir: &str) -> Result<Gated<'_>, String> {
    recant_meter::charge(recant_meter::Unit::SmtIr, ir.len() as u64);
    Ok(Gated {
        ir,
        target: check(ir)?,
    })
}

/// The checks of the module doc on `ir`: the module's target (#511);
/// `Err` names the rule and the line (0: the whole module).
fn check(ir: &str) -> Result<Target, String> {
    if let Some(at) = ir
        .bytes()
        .position(|b| b != b'\n' && !(b' '..=b'~').contains(&b))
    {
        let line = 1 + ir.as_bytes()[..at].iter().filter(|b| **b == b'\n').count();
        return Err(format!("line {line}: {BYTE}: 0x{:02X}", ir.as_bytes()[at]));
    }
    if let Some(n) = newline(ir) {
        return Err(format!("line {n}: {NEWLINE}"));
    }
    let mut defined = std::collections::HashSet::new();
    let (mut body, mut cases, mut header_done) = (false, false, false);
    let mut layouts: Vec<(usize, &str)> = Vec::new();
    let mut triples: Vec<(usize, &str)> = Vec::new();
    for (k, l) in ir.split('\n').enumerate() {
        let n = k + 1;
        let refuse = |why: &str| Err(format!("line {n}: {KIND}: {why}: `{l}`"));
        if l.ends_with(' ') {
            return refuse("white space at its end");
        }
        let indented = l.starts_with(' ');
        let t = tokens(code(l), indented).map_err(|e| format!("line {n}: {LEX}: {e}: `{l}`"))?;
        if body {
            if l == "}" && !cases {
                body = false;
            } else if l.starts_with('}') {
                return refuse("a body's end that is not `}` alone");
            } else if cases && l == "  ]" {
                cases = false;
            } else if t.is_empty() {
            } else if !indented {
                if !(t.len() == 1 && t[0].0 == b'L') {
                    return refuse("a column-0 body line that is no label alone");
                }
            } else {
                let mut op = if t[0].0 == b'%' && t.get(1) == Some(&(b'p', "=")) {
                    2
                } else {
                    0
                };
                if matches!(t.get(op), Some((b'w', "tail" | "musttail" | "notail"))) {
                    op += 1;
                    if !matches!(t.get(op), Some((b'w', "call"))) {
                        return refuse("a call modifier without `call` on the same line");
                    }
                }
                if another(&t, 1, op + 1) {
                    return refuse("a second entity or instruction on a body line");
                }
                let d = depths(&t).map(|v| v.last().copied().unwrap_or(0));
                let switch = !cases && t.get(op) == Some(&(b'w', "switch"));
                match d {
                    Some(0) => {}
                    Some(1) if switch && t.last() == Some(&(b'p', "[")) => cases = true,
                    _ => return refuse("unbalanced brackets"),
                }
            }
            continue;
        }
        if t.is_empty() && !indented {
            continue;
        }
        if indented {
            return refuse("an indented module line");
        }
        let Some((what, name)) = entity(&t) else {
            return refuse("no entity of a listed kind");
        };
        let own = if what == "global" || what == "metadata" {
            2
        } else {
            1
        };
        if another(&t, own, 1) {
            return refuse("a second entity on one line");
        }
        let want = i32::from(what == "define");
        if depths(&t).map(|v| v.last().copied().unwrap_or(0)) != Some(want) {
            return refuse("unbalanced brackets");
        }
        if (what == "layout" || what == "triple") && header_done {
            return refuse("a target line after the module's first entity");
        }
        if what == "layout" {
            layouts.push((n, t[3].1));
        } else if what == "triple" {
            triples.push((n, t[3].1));
        }
        if let Some(d) = name
            && !defined.insert(symbol_key(d))
        {
            return Err(format!("line {n}: {TWICE}: `{d}`"));
        }
        header_done |= !matches!(what, "source" | "layout" | "triple");
        body = what == "define";
    }
    if body {
        return Err(format!("line 0: {KIND}: a `define` with no closing `}}`"));
    }
    let unquoted = |s: &str| {
        s.strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .map(String::from)
    };
    let target = match layouts.as_slice() {
        [(n, s)] => unquoted(s)
            .and_then(|s| Target::of(&s))
            .ok_or(format!("line {n}: {LAYOUT}: another layout string"))?,
        _ => return Err(format!("line 0: {LAYOUT}: {} lines", layouts.len())),
    };
    match triples.as_slice() {
        [] => Ok(target),
        [(_, s)] if unquoted(s).is_some_and(|u| target.triples().contains(&u.as_str())) => {
            Ok(target)
        }
        [(n, _)] => {
            let want = match target.triples() {
                [one] => format!("`{one}`"),
                many => format!("one of {}", many.join(", ")),
            };
            Err(format!("line {n}: {TRIPLE}: not {want}"))
        }
        _ => Err(format!("line 0: {TRIPLE}: {} lines", triples.len())),
    }
}
