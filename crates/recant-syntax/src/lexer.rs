//! The lexer: runs the lexical productions of the grammar over characters.
//! Before each token it skips `layout`; then it takes the longest token
//! that matches: a terminal of the syntactic productions, an `identifier`
//! or a `number` (grammar.ebnf, header).

use crate::diag::{Code, Diagnostic, Pos};
use crate::engine::{self, Special, Stream};
use crate::grammar::{Rule, TERMINALS};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A terminal of the syntactic productions (a keyword or a symbol).
    Terminal,
    /// An `identifier`.
    Identifier,
    /// A `number`, with its value.
    Number(u32),
}

/// One token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    /// What it is.
    pub kind: Kind,
    /// Its text.
    pub text: String,
    /// Where it starts.
    pub pos: Pos,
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
        TERMINALS.contains(&text.as_str())
    }
}

/// The value of a `number` tree, or `None` past 2^32 - 1.
fn value(chars: &[char], n: &engine::Cst) -> Option<u32> {
    let lit = n.kids.first()?;
    let (radix, digit) = match lit.rule {
        Rule::HexLiteral => (16, Rule::HexDigit),
        _ => (10, Rule::Digit),
    };
    lit.kids
        .iter()
        .filter(|d| d.rule == digit)
        .try_fold(0u32, |acc, d| {
            let v = chars[d.start].to_digit(radix)?;
            acc.checked_mul(radix)?.checked_add(v)
        })
}

/// The tokens of a source, up to the first lexical error if there is one.
#[derive(Clone, Debug)]
pub struct Lexed {
    /// The tokens before the error, or all of them.
    pub tokens: Vec<Token>,
    /// The first lexical error.
    pub error: Option<Diagnostic>,
    /// The position just after the last token (where "the end of input"
    /// is reported).
    pub end: Pos,
}

/// Split `src` into tokens. A line ends at a line feed, at a carriage
/// return and line feed, or at a lone carriage return.
pub fn lex(src: &str) -> Lexed {
    let chars: Vec<char> = src.chars().collect();
    let input = Chars(&chars);
    let mut line_of = Vec::with_capacity(chars.len() + 1);
    let (mut line, mut col) = (1u32, 1u32);
    for (k, &c) in chars.iter().enumerate() {
        line_of.push(Pos { line, col });
        let breaks = c == '\n' || (c == '\r' && chars.get(k + 1) != Some(&'\n'));
        (line, col) = if breaks {
            (line + 1, 1)
        } else {
            (line, col + 1)
        };
    }
    line_of.push(Pos { line, col });
    let mut out = Lexed {
        tokens: Vec::new(),
        error: None,
        end: Pos { line: 1, col: 1 },
    };
    let mut i = 0;
    loop {
        i = engine::run(&input, Rule::Layout, i).map_or(i, |c| c.end);
        if i == chars.len() {
            return out;
        }
        let pos = line_of[i];
        let fail = |code, msg: String| Some(Diagnostic::new(pos, code, msg));
        // the longest terminal (whatever the order of TERMINALS)
        let term = TERMINALS
            .iter()
            .filter_map(|t| input.terminal(i, t))
            .max()
            .unwrap_or(i);
        let ident = engine::run(&input, Rule::Identifier, i).map_or(i, |c| c.end);
        let number = engine::run(&input, Rule::Number, i).ok();
        let num_end = number.as_ref().map_or(i, |c| c.end);
        let end = term.max(ident).max(num_end);
        let text: String = chars[i..end].iter().collect();
        let kind = if end == i {
            out.error = fail(
                Code::BadCharacter,
                format!("no token starts with {:?}", chars[i]),
            );
            return out;
        } else if let Some(n) = number.filter(|_| end == num_end && end > term) {
            let tail = engine::run(&input, Rule::Name, end).map_or(end, |c| c.end);
            let whole: String = chars[i..tail].iter().collect();
            if tail > end {
                out.error = fail(
                    Code::BadLiteral,
                    format!(
                        "bad literal `{whole}`: a number runs into `{}`",
                        &whole[text.len()..]
                    ),
                );
                return out;
            }
            match value(&chars, &n) {
                Some(v) => Kind::Number(v),
                None => {
                    out.error = fail(
                        Code::BadLiteral,
                        format!(
                            "bad literal `{text}`: a word is 32 bits, so a number must be below 2^32"
                        ),
                    );
                    return out;
                }
            }
        } else if end == ident && end > term {
            Kind::Identifier
        } else {
            Kind::Terminal
        };
        out.tokens.push(Token { kind, text, pos });
        out.end = line_of[end];
        i = end;
    }
}
