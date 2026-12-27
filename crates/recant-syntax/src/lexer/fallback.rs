use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

use crate::engine::{self, Special, Stream};
use crate::grammar::{Rule, TERMINALS};

use super::{Kind, Lexed, Next, Token, is_contextual, run_on, value};

struct Chars<'a> {
    chars: &'a [char],
    modern: bool,
    spatial: bool,
    source: &'a str,
    offsets: &'a [usize],
}

impl Chars<'_> {
    fn is_method(&self, i: usize, text: &str) -> bool {
        let dot = |at: usize| at.checked_sub(1).map(|at| self.chars[at]) == Some('.');
        self.modern && text == "skip" && dot(i) && !dot(i.saturating_sub(1))
    }

    fn text(&self, start: usize, end: usize) -> &str {
        &self.source[self.offsets[start]..self.offsets[end]]
    }
}

impl Stream for Chars<'_> {
    fn size(&self) -> usize {
        self.chars.len()
    }

    fn terminal(&self, i: usize, t: &str) -> Option<usize> {
        let mut j = i;
        for c in t.chars() {
            (self.chars.get(j) == Some(&c)).then_some(())?;
            j += 1;
        }
        Some(j)
    }

    fn class(&self, _: usize, _: Rule) -> Option<bool> {
        None
    }

    fn special(&self, i: usize, s: Special) -> Option<usize> {
        let c = *self.chars.get(i)?;
        let hit = match s {
            Special::Tab => c == '\t',
            Special::LineFeed => c == '\n',
            Special::CarriageReturn => c == '\r',
            Special::AnyExceptLineEnd => c != '\n' && c != '\r',
            Special::Keyword
            | Special::LineBoundary
            | Special::ModernEdition
            | Special::SpatialEdition => false,
        };
        hit.then_some(i + 1)
    }

    fn is_keyword(&self, i: usize, j: usize) -> bool {
        let text = self.text(i, j);
        !is_contextual(text)
            && !self.is_method(i, text)
            && (self.modern || !crate::edition::modern_only(text))
            && (self.spatial || !crate::edition::spatial_only(text))
            && TERMINALS.contains(&text)
    }
}

fn radix(n: &engine::Cst) -> u32 {
    match n.kids.first().map(|lit| lit.rule) {
        Some(Rule::HexLiteral) => 16,
        Some(Rule::BinaryLiteral) => 2,
        _ => 10,
    }
}

fn quoted_extent_chars(chars: &[char], start: usize) -> Option<(usize, bool)> {
    let (quote, content) = match chars.get(start..)? {
        ['\'', ..] => ('\'', start + 1),
        ['b', '"', ..] => ('"', start + 2),
        _ => return None,
    };
    let mut escaped = false;
    for (offset, &ch) in chars[content..].iter().enumerate() {
        if matches!(ch, '\n' | '\r') {
            return Some((content + offset, quote == '"'));
        }
        if ch == quote && !escaped {
            return Some((content + offset + 1, quote == '"'));
        }
        escaped = ch == '\\' && !escaped;
    }
    Some((chars.len(), quote == '"'))
}

pub(super) fn match_quoted_rule(src: &str, start: usize, end: usize, byte_string: bool) -> bool {
    let slice = &src[start..end];
    let chars: Vec<char> = slice.chars().collect();
    let mut offsets: Vec<usize> = slice.char_indices().map(|(b, _)| b).collect();
    offsets.push(slice.len());
    let input = Chars {
        chars: &chars,
        modern: false,
        spatial: false,
        source: slice,
        offsets: &offsets,
    };
    let rule = if byte_string {
        Rule::ByteStringLiteral
    } else {
        Rule::CharacterLiteral
    };
    engine::run_end(&input, rule, 0).is_ok_and(|at| at == chars.len())
}

struct RefLexer<'a> {
    chars: &'a [char],
    input: Chars<'a>,
}

impl RefLexer<'_> {
    fn next(&self, i: usize) -> Next {
        let chars = self.chars;
        if let Some((end, byte_string)) = quoted_extent_chars(chars, i) {
            let rule = if byte_string {
                Rule::ByteStringLiteral
            } else {
                Rule::CharacterLiteral
            };
            let text = self.input.text(i, end);
            if engine::run_end(&self.input, rule, i).is_ok_and(|at| at == end)
                && let Some(bytes) = crate::literals::decode(text, byte_string)
            {
                let kind = if byte_string {
                    Kind::ByteString
                } else {
                    Kind::Character(bytes[0])
                };
                return Next::Token(kind, end);
            }
            return Next::Bad(
                Code::Syntax,
                end,
                "invalid character or byte-string literal".into(),
            );
        }
        let input = &self.input;
        let term = TERMINALS
            .iter()
            .filter(|t| t.starts_with(chars[i]))
            .filter(|t| input.modern || !crate::edition::modern_only(t))
            .filter(|t| input.spatial || (!crate::edition::spatial_only(t) && **t != "2lal"))
            .filter_map(|t| input.terminal(i, t))
            .max()
            .unwrap_or(i);
        let ident = if chars[i].is_ascii_alphabetic() || chars[i] == '_' {
            engine::run_end(input, Rule::Identifier, i).unwrap_or(i)
        } else {
            i
        };
        let number = chars[i]
            .is_ascii_digit()
            .then(|| engine::run(input, Rule::Number, i).ok())
            .flatten();
        let num_end = number.as_ref().map_or(i, |c| c.end);
        let str_end = if chars[i] == '"' {
            engine::run_end(input, Rule::StringLiteral, i).unwrap_or(i)
        } else {
            i
        };
        let end = term.max(ident).max(num_end).max(str_end);
        let text = self.input.text(i, end);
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
            let tail = (end..chars.len())
                .find(|&j| !(chars[j].is_ascii_alphanumeric() || chars[j] == '_'))
                .unwrap_or(chars.len());
            if tail > end {
                let whole = self.input.text(i, tail);
                let msg = run_on(whole, text.chars().count(), radix);
                return Next::Bad(Code::BadLiteral, tail, msg);
            }
            return match value(text, radix) {
                Some(v) => Next::Token(
                    u32::try_from(v).map_or(Kind::WideNumber(v), Kind::Number),
                    end,
                ),
                None => Next::Bad(
                    Code::BadLiteral,
                    end,
                    format!("bad literal `{text}`: a number must be below 2^64"),
                ),
            };
        }
        let named = is_contextual(text) || self.input.is_method(i, text);
        let kind = if end == ident && (end > term || named) {
            Kind::Identifier
        } else {
            Kind::Terminal
        };
        Next::Token(kind, end)
    }

    fn stray(&self, i: usize) -> bool {
        i < self.chars.len()
            && self.layout(i) == i
            && matches!(self.next(i), Next::Bad(Code::BadCharacter, ..))
    }

    fn layout(&self, i: usize) -> usize {
        if matches!(self.chars.get(i), Some(' ' | '\t' | '\n' | '\r' | '/')) {
            engine::run_end(&self.input, Rule::Layout, i).unwrap_or(i)
        } else {
            i
        }
    }
}

pub(super) fn lex_reference(src: &str) -> Lexed {
    let chars: Vec<char> = src.chars().collect();
    let mut offset: Vec<usize> = src.char_indices().map(|(b, _)| b).collect();
    offset.push(src.len());
    let mut lx = RefLexer {
        chars: &chars,
        input: Chars {
            chars: &chars,
            modern: false,
            spatial: false,
            source: src,
            offsets: &offset,
        },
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
            text: src[offset[i]..offset[end]].to_owned(),
            span,
        });
        if out.tokens.len() == 2 {
            lx.input.spatial = crate::edition::is_spatial(&out.tokens);
            lx.input.modern = crate::edition::is_modern(&out.tokens);
        }
        out.end = span.end;
        i = end;
    }
    out
}
