//! The lexer: runs the lexical productions of the grammar over characters.
//! Before each token it skips `layout`; then it takes the longest token
//! that matches: a terminal of the syntactic productions, an `identifier`
//! or a `number` (grammar.ebnf, header).
//!
//! A lexical error does not stop it: the bad text becomes one
//! [`Kind::Error`] token (a run of characters that start no token, or a
//! bad number with the name characters it runs into), its diagnostic is
//! recorded, and lexing goes on after it.

mod fallback;
mod tables;
#[cfg(test)]
mod tests;

use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

use crate::grammar::{KW_EDITION, KW_LEN, MUTABLE_QUALIFIER};
use tables::{AsciiSet, Tables, tables};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A terminal of the syntactic productions (a keyword or a symbol).
    Terminal,
    /// An `identifier`.
    Identifier,
    /// A `number`, with its value.
    Number(u32),
    #[doc = "An integer magnitude above u32::MAX."]
    WideNumber(u64),
    #[doc = "A single byte written as a character literal."]
    Character(u8),
    #[doc = "An ASCII byte string with optional escapes."]
    ByteString,
    /// A `string literal` (double-quoted text).
    String,
    /// Text with a lexical error. The parser reads it as a token of any
    /// class (an identifier or a number), so the error does not also give
    /// a syntax error.
    Error,
}

/// One token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// What it is.
    pub kind: Kind,
    /// Its text.
    pub text: String,
    /// Its bytes in the source.
    pub span: Span,
}

impl Token {
    #[doc = "Whether this token matches a grammar terminal, including contextual edition."]
    pub fn matches_terminal(&self, text: &str) -> bool {
        self.text == text
            && (self.kind == Kind::Terminal
                || (self.kind == Kind::Identifier && is_contextual(text)))
    }
}

fn is_contextual(text: &str) -> bool {
    matches!(
        text,
        KW_EDITION
            | "at"
            | KW_LEN
            | MUTABLE_QUALIFIER
            | "as"
            | "impl"
            | "self"
            | "retag"
            | "needs"
            | "fails"
            | "while"
            | "break"
            | "continue"
            | "q16"
            | "q32"
            | "qmul"
            | "splat"
            | "swap"
            | "rotl_lanes"
            | "rotr_lanes"
            | "swap_lanes"
    )
}

fn value(text: &str, radix: u32) -> Option<u64> {
    let digits = match radix {
        10 => text.as_bytes(),
        _ => text.as_bytes().get(2..)?,
    };
    let base = u64::from(radix);
    let mut acc = 0u64;
    for &byte in digits {
        if byte == b'_' {
            continue;
        }
        let digit = match byte {
            b'0'..=b'9' => u64::from(byte - b'0'),
            b'a'..=b'f' => u64::from(byte - b'a' + 10),
            b'A'..=b'F' => u64::from(byte - b'A' + 10),
            _ => return None,
        };
        if digit >= base {
            return None;
        }
        acc = acc.checked_mul(base)?.checked_add(digit)?;
    }
    Some(acc)
}

/// Why `whole`, a number of `radix` whose literal is the first `len`
/// characters, is a bad literal: it runs into the characters after them.
fn run_on(whole: &str, len: usize, radix: u32) -> String {
    let (lit, tail) = whole.split_at(len);
    let why = if lit == "0" && tail.starts_with(['x', 'X', 'b', 'B']) {
        format!(
            "the prefix `{}` must be followed directly by a digit",
            &whole[..2]
        )
    } else if tail.starts_with('_') {
        "a digit separator `_` stands only between two digits, one at a time".to_string()
    } else if radix == 2 && tail.starts_with(|c: char| c.is_ascii_digit()) {
        "a binary literal has only the digits 0 and 1".to_string()
    } else {
        format!("a number runs into `{tail}`")
    };
    format!("bad literal `{whole}`: {why}")
}

/// The tokens of a source and its lexical errors.
#[derive(Clone, Debug)]
pub struct Lexed {
    /// The tokens, an [`Kind::Error`] token for each lexical error.
    pub tokens: Vec<Token>,
    /// The lexical errors, in order.
    pub errors: Vec<Diagnostic>,
    /// The byte just after the last token (where "the end of input" is
    /// reported).
    pub end: usize,
}

/// What starts at one character.
enum Next {
    /// A token of this kind, up to this character.
    Token(Kind, usize),
    /// A lexical error up to this character.
    Bad(Code, usize, String),
}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    modern: bool,
    spatial: bool,
    tables: &'static Tables,
}

impl Lexer<'_> {
    fn is_method(&self, i: usize, text: &str) -> bool {
        let dot = |at: usize| at.checked_sub(1).and_then(|k| self.bytes.get(k)) == Some(&b'.');
        self.modern && text == "skip" && dot(i) && !dot(i.saturating_sub(1))
    }

    fn match_terminal(&self, i: usize, lead: u8) -> usize {
        if !lead.is_ascii() {
            return i;
        }
        let rest = &self.bytes[i..];
        for &entry in &self.tables.by_byte[usize::from(lead)] {
            if !self.modern && entry.modern_only || !self.spatial && entry.spatial_only {
                continue;
            }
            if rest.starts_with(entry.text.as_bytes()) {
                return i + entry.text.len();
            }
        }
        i
    }

    fn scan_digits(&self, mut j: usize, digits: AsciiSet, sep: u8) -> usize {
        let bytes = self.bytes;
        while j < bytes.len() {
            let b = bytes[j];
            if digits.contains(b) {
                j += 1;
            } else if b == sep && bytes.get(j + 1).is_some_and(|&next| digits.contains(next)) {
                j += 2;
            } else {
                break;
            }
        }
        j
    }

    fn scan_number(&self, i: usize) -> (usize, u32) {
        let bytes = self.bytes;
        let t = self.tables;
        if bytes[i] == t.hex_lead
            && bytes.get(i + 1).is_some_and(|&b| t.hex_tag.contains(b))
            && bytes.get(i + 2).is_some_and(|&b| t.hex_digit.contains(b))
        {
            return (self.scan_digits(i + 3, t.hex_digit, t.hex_sep), 16);
        }
        if bytes[i] == t.bin_lead
            && bytes.get(i + 1).is_some_and(|&b| t.bin_tag.contains(b))
            && bytes.get(i + 2).is_some_and(|&b| t.bin_digit.contains(b))
        {
            return (self.scan_digits(i + 3, t.bin_digit, t.bin_sep), 2);
        }
        (self.scan_digits(i + 1, t.digit, t.dec_sep), 10)
    }

    fn scan_string(&self, i: usize) -> usize {
        let bytes = self.bytes;
        let delim = self.tables.string_delim;
        let mut j = i + 1;
        while j < bytes.len() {
            let b = bytes[j];
            if b == b'\n' || b == b'\r' {
                return i;
            }
            if b == delim {
                return j + 1;
            }
            j += 1;
        }
        i
    }

    fn next(&self, i: usize) -> Next {
        let bytes = self.bytes;
        let t = self.tables;
        if let Some((end, byte_string)) = crate::literals::quoted_extent(bytes, i) {
            let text = &self.src[i..end];
            let rule_ok =
                t.fast_quoted || fallback::match_quoted_rule(self.src, i, end, byte_string);
            if rule_ok && let Some(decoded) = crate::literals::decode(text, byte_string) {
                let kind = if byte_string {
                    Kind::ByteString
                } else {
                    Kind::Character(decoded[0])
                };
                return Next::Token(kind, end);
            }
            return Next::Bad(
                Code::Syntax,
                end,
                "invalid character or byte-string literal".into(),
            );
        }

        let lead = bytes[i];

        if t.name_start.contains(lead) {
            let mut name_end = i + 1;
            while name_end < bytes.len() && t.name_cont.contains(bytes[name_end]) {
                name_end += 1;
            }
            let name_len = name_end - i;
            let rest = &bytes[i..];
            for &entry in &t.by_byte[usize::from(lead)] {
                let len = entry.text.len();
                if len < name_len {
                    break;
                }
                if !self.modern && entry.modern_only || !self.spatial && entry.spatial_only {
                    continue;
                }
                if len == name_len {
                    if &bytes[i..name_end] == entry.text.as_bytes() {
                        let named = is_contextual(entry.text) || self.is_method(i, entry.text);
                        let kind = if named {
                            Kind::Identifier
                        } else {
                            Kind::Terminal
                        };
                        return Next::Token(kind, name_end);
                    }
                } else if !entry.pure_name && rest.starts_with(entry.text.as_bytes()) {
                    return Next::Token(Kind::Terminal, i + len);
                }
            }
            return Next::Token(Kind::Identifier, name_end);
        }

        if t.digit.contains(lead) {
            let term = self.match_terminal(i, lead);
            let (num_end, radix) = self.scan_number(i);
            if term >= num_end {
                return Next::Token(Kind::Terminal, term);
            }
            let mut tail = num_end;
            while tail < bytes.len() && t.name_cont.contains(bytes[tail]) {
                tail += 1;
            }
            let text = &self.src[i..num_end];
            if tail > num_end {
                let whole = &self.src[i..tail];
                let msg = run_on(whole, text.len(), radix);
                return Next::Bad(Code::BadLiteral, tail, msg);
            }
            return match value(text, radix) {
                Some(v) => Next::Token(
                    u32::try_from(v).map_or(Kind::WideNumber(v), Kind::Number),
                    num_end,
                ),
                None => Next::Bad(
                    Code::BadLiteral,
                    num_end,
                    format!("bad literal `{text}`: a number must be below 2^64"),
                ),
            };
        }

        if lead == t.string_delim {
            let term = self.match_terminal(i, lead);
            let str_end = self.scan_string(i);
            let end = term.max(str_end);
            if end > i {
                let kind = if end == str_end && end > term {
                    Kind::String
                } else {
                    Kind::Terminal
                };
                return Next::Token(kind, end);
            }
        } else {
            let term = self.match_terminal(i, lead);
            if term > i {
                return Next::Token(Kind::Terminal, term);
            }
        }

        let ch = self.src[i..]
            .chars()
            .next()
            .expect("token start is in bounds");
        Next::Bad(
            Code::BadCharacter,
            i + ch.len_utf8(),
            format!("no token starts with {ch:?}"),
        )
    }

    fn stray(&self, i: usize) -> bool {
        i < self.bytes.len()
            && self.layout(i) == i
            && matches!(self.next(i), Next::Bad(Code::BadCharacter, ..))
    }

    fn layout(&self, mut i: usize) -> usize {
        let bytes = self.bytes;
        let ws = self.tables.whitespace;
        let comment = self.tables.comment_prefix;
        while i < bytes.len() {
            if ws.contains(bytes[i]) {
                i += 1;
                continue;
            }
            if bytes[i..].starts_with(comment) {
                i += comment.len();
                while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                continue;
            }
            break;
        }
        i
    }
}

/// Split `src` into tokens.
pub fn lex(src: &str) -> Lexed {
    let t = tables();
    if !t.fast_lex {
        return fallback::lex_reference(src);
    }
    let bytes = src.as_bytes();
    let mut lx = Lexer {
        src,
        bytes,
        modern: false,
        spatial: false,
        tables: t,
    };
    let mut out = Lexed {
        tokens: Vec::with_capacity(bytes.len() / 6),
        errors: Vec::new(),
        end: 0,
    };
    let mut i = 0;
    loop {
        i = lx.layout(i);
        if i == bytes.len() {
            break;
        }
        let (kind, end) = match lx.next(i) {
            Next::Token(kind, end) => (kind, end),
            Next::Bad(code, mut end, message) => {
                while code == Code::BadCharacter && lx.stray(end) {
                    let Some(ch) = src[end..].chars().next() else {
                        break;
                    };
                    end += ch.len_utf8();
                }
                let span = Span::new(i, end);
                out.errors.push(Diagnostic::new(code, span, message));
                (Kind::Error, end)
            }
        };
        let span = Span::new(i, end);
        out.tokens.push(Token {
            kind,
            text: src[i..end].to_owned(),
            span,
        });
        if out.tokens.len() == 2 {
            lx.spatial = crate::edition::is_spatial(&out.tokens);
            lx.modern = crate::edition::is_modern(&out.tokens);
        }
        out.end = span.end;
        i = end;
    }
    out
}
