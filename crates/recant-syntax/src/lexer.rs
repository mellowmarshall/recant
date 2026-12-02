//! The lexer: runs the lexical productions of the grammar over characters.
//! Before each token it skips `layout`; then it takes the longest token
//! that matches: a terminal of the syntactic productions, an `identifier`
//! or a `number` (grammar.ebnf, header).
//!
//! A lexical error does not stop it: the bad text becomes one
//! [`Kind::Error`] token (a run of characters that start no token, or a
//! bad number with the name characters it runs into), its diagnostic is
//! recorded, and lexing goes on after it.

use crate::diag::{Code, Diagnostic};
use crate::engine::{self, Special, Stream};
use crate::grammar::{KW_EDITION, Rule, TERMINALS};
use crate::span::Span;

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A terminal of the syntactic productions (a keyword or a symbol).
    Terminal,
    /// An `identifier`.
    Identifier,
    /// A `number`, with its value.
    Number(u32),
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
                || (self.kind == Kind::Identifier && text == KW_EDITION))
    }
}

struct Chars<'a>(&'a [char]);

impl Stream for Chars<'_> {
    fn size(&self) -> usize {
        self.0.len()
    }

    fn terminal(&self, i: usize, t: &str) -> Option<usize> {
        let mut j = i;
        for c in t.chars() {
            (self.0.get(j) == Some(&c)).then_some(())?;
            j += 1;
        }
        Some(j)
    }

    fn class(&self, _: usize, _: Rule) -> Option<bool> {
        None
    }

    fn special(&self, i: usize, s: Special) -> Option<usize> {
        let c = *self.0.get(i)?;
        let hit = match s {
            Special::Tab => c == '\t',
            Special::LineFeed => c == '\n',
            Special::CarriageReturn => c == '\r',
            Special::AnyExceptLineEnd => c != '\n' && c != '\r',
            Special::Keyword => false,
        };
        hit.then_some(i + 1)
    }

    fn is_keyword(&self, i: usize, j: usize) -> bool {
        let text: String = self.0[i..j].iter().collect();
        text != KW_EDITION && TERMINALS.contains(&text.as_str())
    }
}

/// The radix of a `number` tree's literal.
fn radix(n: &engine::Cst) -> u32 {
    match n.kids.first().map(|lit| lit.rule) {
        Some(Rule::HexLiteral) => 16,
        Some(Rule::BinaryLiteral) => 2,
        _ => 10,
    }
}

/// The value of the text of a `number` of `radix`, or `None` past
/// 2^32 - 1: its digits after the prefix (`0x`, `0b`), without the digit
/// separators `_`.
fn value(text: &str, radix: u32) -> Option<u32> {
    let digits = match radix {
        10 => text,
        _ => text.get(2..)?,
    };
    digits
        .chars()
        .filter(|&c| c != '_')
        .try_fold(0u32, |acc, c| {
            acc.checked_mul(radix)?.checked_add(c.to_digit(radix)?)
        })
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
    chars: &'a [char],
    input: Chars<'a>,
}

impl Lexer<'_> {
    /// The token that starts at character `i`, which is no layout and not
    /// the end.
    fn next(&self, i: usize) -> Next {
        let chars = self.chars;
        // the longest terminal (whatever the order of TERMINALS)
        let input = &self.input;
        let term = TERMINALS
            .iter()
            .filter_map(|t| input.terminal(i, t))
            .max()
            .unwrap_or(i);
        let ident = engine::run(input, Rule::Identifier, i).map_or(i, |c| c.end);
        let number = engine::run(input, Rule::Number, i).ok();
        let num_end = number.as_ref().map_or(i, |c| c.end);
        let str_end = engine::run(input, Rule::StringLiteral, i).map_or(i, |c| c.end);
        let end = term.max(ident).max(num_end).max(str_end);
        let text: String = chars[i..end].iter().collect();
        if end == i {
            return Next::Bad(
                Code::BadCharacter,
                i + 1,
                format!("no token starts with {:?}", chars[i]),
            );
        }
        if end == str_end && end > term {
            return Next::Token(Kind::String, end);
        }
        if let Some(n) = number.filter(|_| end == num_end && end > term) {
            let radix = radix(&n);
            // the name characters and digits the number runs into (a digit
            // can follow only a binary literal)
            let tail = (end..chars.len())
                .find(|&j| !(chars[j].is_ascii_alphanumeric() || chars[j] == '_'))
                .unwrap_or(chars.len());
            if tail > end {
                let whole: String = chars[i..tail].iter().collect();
                let msg = run_on(&whole, text.chars().count(), radix);
                return Next::Bad(Code::BadLiteral, tail, msg);
            }
            return match value(&text, radix) {
                Some(v) => Next::Token(Kind::Number(v), end),
                None => Next::Bad(
                    Code::BadLiteral,
                    end,
                    format!(
                        "bad literal `{text}`: a word is 32 bits, so a number must be below 2^32"
                    ),
                ),
            };
        }
        let kind = match end == ident && (end > term || text == KW_EDITION) {
            true => Kind::Identifier,
            false => Kind::Terminal,
        };
        Next::Token(kind, end)
    }

    /// Whether character `i` starts no token (and no layout).
    fn stray(&self, i: usize) -> bool {
        i < self.chars.len()
            && self.layout(i) == i
            && matches!(self.next(i), Next::Bad(Code::BadCharacter, ..))
    }

    /// The end of the layout at `i`.
    fn layout(&self, i: usize) -> usize {
        engine::run(&self.input, Rule::Layout, i).map_or(i, |c| c.end)
    }
}

/// Split `src` into tokens.
pub fn lex(src: &str) -> Lexed {
    let chars: Vec<char> = src.chars().collect();
    // the byte offset of each character, and of the end
    let mut offset: Vec<usize> = src.char_indices().map(|(b, _)| b).collect();
    offset.push(src.len());
    let lx = Lexer {
        chars: &chars,
        input: Chars(&chars),
    };
    let mut out = Lexed {
        tokens: Vec::new(),
        errors: Vec::new(),
        end: 0,
    };
    let mut i = 0;
    loop {
        i = lx.layout(i);
        if i == chars.len() {
            break;
        }
        let (kind, end) = match lx.next(i) {
            Next::Token(kind, end) => (kind, end),
            Next::Bad(code, mut end, message) => {
                // a run of characters that start no token is one error
                while code == Code::BadCharacter && lx.stray(end) {
                    end += 1;
                }
                let span = Span::new(offset[i], offset[end]);
                out.errors.push(Diagnostic::new(code, span, message));
                (Kind::Error, end)
            }
        };
        let span = Span::new(offset[i], offset[end]);
        out.tokens.push(Token {
            kind,
            text: chars[i..end].iter().collect(),
            span,
        });
        out.end = span.end;
        i = end;
    }
    out
}
