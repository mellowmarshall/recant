use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn record_type(tokens: &[Token], node: &Cst) -> Option<String> {
    if node.rule == Rule::ModernTupleType {
        return Some(crate::tuple_symbols::key(node));
    }
    if node.rule == Rule::ModernNamedType {
        let id = node.kids.iter().find(|k| k.rule == Rule::Identifier)?;
        let text: String = tokens[id.start..id.end]
            .iter()
            .map(|t| t.text.as_str())
            .collect();
        return Some(match tokens[node.start].text.as_str() {
            "enum" => format!("enum {text}"),
            "struct" => text,
            _ => format!("type {text}"),
        });
    }
    node.kids
        .iter()
        .filter(|k| {
            matches!(
                k.rule,
                Rule::ModernNamedType
                    | Rule::ModernTupleType
                    | Rule::ModernArrayType
                    | Rule::ModernScalarType
                    | Rule::ModernType
            )
        })
        .find_map(|k| record_type(tokens, k))
}

pub(crate) fn field_path(tokens: &[Token], mut end: usize) -> Option<Vec<&str>> {
    let mut names = Vec::new();
    loop {
        while matches!(tokens.get(end)?.text.as_str(), "]" | ")") {
            let close = tokens[end].text.as_str();
            let open = if close == "]" { "[" } else { "(" };
            let mut depth = 1;
            while depth > 0 {
                end = end.checked_sub(1)?;
                match tokens[end].text.as_str() {
                    t if t == close => depth += 1,
                    t if t == open => depth -= 1,
                    _ => {}
                }
            }
            end = end.checked_sub(1)?;
        }
        let token = tokens.get(end)?;
        if token.kind != Kind::Identifier && !crate::tuple_symbols::positional(tokens, end) {
            return None;
        }
        names.push(token.text.as_str());
        if end < 2 || tokens[end - 1].text != "." {
            break;
        }
        end -= 2;
    }
    names.reverse();
    Some(names)
}

pub(crate) fn call_start(tokens: &[Token], mut at: usize) -> Option<usize> {
    loop {
        if tokens.get(at)?.text == ">" {
            at = crate::const_generics::callee(tokens, at + 1)?;
        }
        if tokens.get(at)?.text == "]" {
            let mut depth = 1;
            while depth > 0 {
                at = at.checked_sub(1)?;
                match tokens[at].text.as_str() {
                    "]" => depth += 1,
                    "[" => depth -= 1,
                    _ => {}
                }
            }
            at = at.checked_sub(1)?;
        }
        if at >= 2 && matches!(tokens[at - 1].text.as_str(), "." | "::") {
            at -= 2;
        } else {
            return Some(at);
        }
    }
}

pub(crate) fn field_base(tokens: &[Token], mut at: usize) -> Option<usize> {
    loop {
        while matches!(tokens.get(at)?.text.as_str(), "]" | ")") {
            let close = tokens[at].text.as_str();
            let open = if close == "]" { "[" } else { "(" };
            let mut depth = 1;
            while depth > 0 {
                at = at.checked_sub(1)?;
                match tokens[at].text.as_str() {
                    t if t == close => depth += 1,
                    t if t == open => depth -= 1,
                    _ => {}
                }
            }
            at = at.checked_sub(1)?;
        }
        if at >= 2 && tokens[at - 1].text == "." {
            at -= 2;
        } else {
            return Some(at);
        }
    }
}

pub(crate) fn grouped(tokens: &[Token], base: usize) -> usize {
    let mut last = base;
    let mut first = None;
    while tokens[last].text == ")"
        && let Some(open) = crate::const_receiver::opener(tokens, last)
        && (open == 0
            || !crate::const_receiver::operand(&tokens[open - 1]) && tokens[open - 1].text != ">")
        && last > open + 1
    {
        first = Some(open + 1);
        last -= 1;
    }
    match first {
        Some(first) if field_base(tokens, last) == Some(first) => last,
        _ => base,
    }
}
