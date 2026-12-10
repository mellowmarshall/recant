use std::fmt;

use crate::debug_cond::CmpOp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Token {
    Atom(String),
    Cmp(CmpOp),
    Not,
    And,
    Or,
    Open,
    Close,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Atom(text) => f.write_str(text),
            Self::Cmp(op) => write!(f, "{op}"),
            Self::Not => f.write_str("!"),
            Self::And => f.write_str("&&"),
            Self::Or => f.write_str("||"),
            Self::Open => f.write_str("("),
            Self::Close => f.write_str(")"),
        }
    }
}

fn atom_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.'
}

pub(crate) fn lex(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let next = chars.peek().map(|&(_, n)| n);
        let pair = |second: char, token: Token| (next == Some(second)).then_some(token);
        let token = match c {
            c if c.is_whitespace() => continue,
            '(' => Token::Open,
            ')' => Token::Close,
            '=' => pair('=', Token::Cmp(CmpOp::Eq))
                .ok_or("single '=' is not an operator: use '==' for equality")?,
            '!' => pair('=', Token::Cmp(CmpOp::Ne)).unwrap_or(Token::Not),
            '<' => pair('=', Token::Cmp(CmpOp::Le)).unwrap_or(Token::Cmp(CmpOp::Lt)),
            '>' => pair('=', Token::Cmp(CmpOp::Ge)).unwrap_or(Token::Cmp(CmpOp::Gt)),
            '&' => pair('&', Token::And).ok_or("single '&' is not an operator: use '&&'")?,
            '|' => pair('|', Token::Or).ok_or("single '|' is not an operator: use '||'")?,
            '-' if next.is_some_and(|n| n.is_ascii_digit()) => atom(text, start, &mut chars)?,
            c if atom_char(c) => atom(text, start, &mut chars)?,
            c => return Err(format!("unexpected character '{c}' in condition")),
        };
        if matches!(
            token,
            Token::Cmp(CmpOp::Ne | CmpOp::Le | CmpOp::Ge | CmpOp::Eq) | Token::And | Token::Or
        ) {
            chars.next();
        }
        tokens.push(token);
    }
    Ok(tokens)
}

fn atom(
    text: &str,
    start: usize,
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
) -> Result<Token, String> {
    let mut end = text.len();
    while let Some(&(at, c)) = chars.peek() {
        if c == '[' {
            let close = text[at..]
                .find(']')
                .ok_or_else(|| format!("missing ']' in '{}'", &text[start..]))?;
            while chars.peek().is_some_and(|&(i, _)| i <= at + close) {
                chars.next();
            }
            end = at + close + 1;
            break;
        }
        if !atom_char(c) {
            end = at;
            break;
        }
        chars.next();
    }
    Ok(Token::Atom(text[start..end].split_whitespace().collect()))
}
