#![doc = "Split nested `>>` closing tokens inside Edition 2027 generic angle lists."]

use crate::lexer::{Kind, Token};
use recant_ast::span::Span;
use std::collections::HashSet;

#[doc = "Split `>>` into two `>` tokens only where it closes balanced generic `<...>` lists."]
pub(crate) fn split_angles(src: &str, tokens: Vec<Token>) -> Vec<Token> {
    if !tokens.iter().any(|t| t.text == ">>") {
        return tokens;
    }
    let mut split_at = HashSet::new();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].text == "<"
            && can_open_generic(&tokens, i)
            && let Some((close, splits)) = scan_generic(src, &tokens, i)
        {
            split_at.extend(splits);
            i = close + 1;
            continue;
        }
        i += 1;
    }
    if split_at.is_empty() {
        return tokens;
    }
    let mut out = Vec::with_capacity(tokens.len() + split_at.len());
    for (idx, tok) in tokens.into_iter().enumerate() {
        if split_at.contains(&idx) && tok.text == ">>" && tok.span.end == tok.span.start + 2 {
            let mid = tok.span.start + 1;
            out.push(Token {
                kind: Kind::Terminal,
                text: ">".into(),
                span: Span::new(tok.span.start, mid),
            });
            out.push(Token {
                kind: Kind::Terminal,
                text: ">".into(),
                span: Span::new(mid, tok.span.end),
            });
        } else {
            out.push(tok);
        }
    }
    out
}

fn can_open_generic(tokens: &[Token], at: usize) -> bool {
    let Some(prev) = at.checked_sub(1).and_then(|p| tokens.get(p)) else {
        return false;
    };
    prev.text == "::"
        || prev.matches_terminal("impl")
        || prev.matches_terminal("simd")
        || prev.kind == Kind::Identifier
}

fn scan_generic(src: &str, tokens: &[Token], open: usize) -> Option<(usize, Vec<usize>)> {
    let mut angles = 1usize;
    let mut nested = 0usize;
    let mut splits = Vec::new();
    let mut j = open + 1;
    while j < tokens.len() {
        let tok = &tokens[j];
        match tok.text.as_str() {
            "(" | "[" => nested += 1,
            ")" | "]" => {
                nested = nested.checked_sub(1)?;
            }
            "{" | "}" => return None,
            "<" if nested == 0 => angles += 1,
            ">" if nested == 0 => {
                angles -= 1;
                if angles == 0 {
                    return valid_follow(src, tokens, open, j)
                        .then_some((j, splits))
                        .filter(|(_, s)| !s.is_empty());
                }
            }
            ">>" if nested == 0 => {
                if angles < 2 {
                    return None;
                }
                splits.push(j);
                angles -= 2;
                if angles == 0 {
                    return valid_follow(src, tokens, open, j).then_some((j, splits));
                }
            }
            _ if nested == 0 && !allowed_in_generic(tok) => return None,
            _ => {}
        }
        j += 1;
    }
    None
}

fn allowed_in_generic(tok: &Token) -> bool {
    matches!(
        tok.kind,
        Kind::Identifier | Kind::Number(_) | Kind::WideNumber(_) | Kind::Character(_)
    ) || matches!(
        tok.text.as_str(),
        "," | ":"
            | "::"
            | "+"
            | "-"
            | "*"
            | "/"
            | "%"
            | "|"
            | "^"
            | "&"
            | "~"
            | "const"
            | "secret"
            | "struct"
            | "enum"
            | "as"
            | "len"
            | "bool"
            | "i8"
            | "u8"
            | "i16"
            | "u16"
            | "i32"
            | "u32"
            | "i64"
            | "u64"
            | "q16"
            | "q32"
            | "simd"
    )
}

fn opener_is_type_or_item(tokens: &[Token], open: usize) -> bool {
    let prev = open.checked_sub(1).and_then(|p| tokens.get(p));
    if prev.is_some_and(|t| matches!(t.text.as_str(), "impl" | "::")) {
        return true;
    }
    let Some(before) = open.checked_sub(2).and_then(|p| tokens.get(p)) else {
        return false;
    };
    matches!(
        before.text.as_str(),
        ":" | "->"
            | "="
            | "for"
            | "impl"
            | "struct"
            | "enum"
            | "trait"
            | "fn"
            | "secret"
            | "mut"
            | "&"
            | "::"
            | "+"
    )
}

fn valid_follow(src: &str, tokens: &[Token], open: usize, close: usize) -> bool {
    let Some(next) = tokens.get(close + 1) else {
        return opener_is_type_or_item(tokens, open);
    };
    let newline = src
        .get(tokens[close].span.end..next.span.start)
        .is_some_and(|gap| gap.contains(['\r', '\n']));
    if newline {
        return opener_is_type_or_item(tokens, open)
            && !matches!(
                next.kind,
                Kind::Number(_) | Kind::WideNumber(_) | Kind::Character(_) | Kind::String
            )
            && !matches!(
                next.text.as_str(),
                "+" | "-"
                    | "*"
                    | "/"
                    | "%"
                    | "&"
                    | "|"
                    | "^"
                    | "<<"
                    | ">>"
                    | "=="
                    | "!="
                    | "<="
                    | ">="
                    | "&&"
                    | "||"
                    | "."
                    | "("
            );
    }
    if next.text == "(" {
        return open
            .checked_sub(1)
            .and_then(|p| tokens.get(p))
            .is_some_and(|t| t.text == "::")
            || open
                .checked_sub(2)
                .and_then(|p| tokens.get(p))
                .is_some_and(|t| t.matches_terminal("fn"));
    }
    if matches!(
        next.text.as_str(),
        "," | ")"
            | "]"
            | "{"
            | "}"
            | ";"
            | "::"
            | ">"
            | ">>"
            | "="
            | "for"
            | "needs"
            | "fails"
            | "requires"
            | "ensures"
            | "->"
    ) {
        return true;
    }
    if next.kind == Kind::Identifier {
        let opener_prefix = open
            .checked_sub(1)
            .and_then(|p| tokens.get(p))
            .is_some_and(|t| matches!(t.text.as_str(), "impl" | "::"))
            || open
                .checked_sub(2)
                .and_then(|p| tokens.get(p))
                .is_some_and(|t| matches!(t.text.as_str(), "struct" | "enum" | "trait"));
        return opener_prefix;
    }
    false
}

pub(crate) fn missing_const_param(tokens: &[Token], at: usize) -> Option<usize> {
    let tok = tokens.get(at)?;
    if !matches!(
        tok.text.as_str(),
        "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64" | "bool" | "q16" | "q32"
    ) {
        return None;
    }
    if at < 3
        || tokens[at - 1].text != ":"
        || tokens[at - 2].kind != Kind::Identifier
        || !matches!(tokens[at - 3].text.as_str(), "<" | ",")
    {
        return None;
    }
    let mut i = at - 3;
    loop {
        match tokens[i].text.as_str() {
            "<" => return Some(at - 2),
            "{" | "}" | "(" | ")" | ";" | ">" => return None,
            _ if i == 0 => return None,
            _ => i -= 1,
        }
    }
}

pub(crate) fn check_slice_scalar(
    node: &crate::engine::Cst,
    tokens: &[Token],
    aliases: &std::collections::HashMap<String, crate::type_alias::Alias>,
) -> Result<(), recant_ast::diag::Diagnostic> {
    if node.rule != crate::grammar::Rule::SliceDeclaration {
        return Ok(());
    }
    let Some(ms) = node
        .kids
        .iter()
        .find(|k| k.rule == crate::grammar::Rule::ModernScalarType)
    else {
        return Ok(());
    };
    let reader = crate::read::Reader::new(tokens);
    let Ok(alias) = crate::type_alias::read_type(ms, &reader, &mut |name, span| {
        aliases.get(name).cloned().ok_or_else(|| {
            recant_ast::diag::Diagnostic::new(
                recant_ast::diag::Code::UnknownStruct,
                span,
                format!("unknown type `{name}`"),
            )
        })
    }) else {
        return Ok(());
    };
    if matches!(alias.kind, crate::type_alias::AliasKind::Scalar(_)) {
        return Ok(());
    }
    let span = node
        .end
        .checked_sub(1)
        .and_then(|i| tokens.get(i))
        .filter(|t| t.text == "]")
        .map_or_else(|| reader.span(ms), |t| t.span);
    Err(recant_ast::diag::Diagnostic::new(
        recant_ast::diag::Code::TypeMismatch,
        span,
        "slices require a scalar element type",
    ))
}
