use crate::imports::Source;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::lexer::Token;

pub(crate) fn node_span(tokens: &[Token], node: &Cst) -> Option<Span> {
    if node.start >= node.end {
        return None;
    }
    Some(
        tokens
            .get(node.start)?
            .span
            .to(tokens.get(node.end - 1)?.span),
    )
}

pub(crate) fn delimiters(source: &Source) -> Vec<Span> {
    let mut stack = Vec::new();
    let mut spans = Vec::new();
    for token in &source.tokens {
        match token.text.as_str() {
            "(" | "[" | "{" => stack.push(token),
            ")" | "]" | "}" => {
                let open = match token.text.as_str() {
                    ")" => "(",
                    "]" => "[",
                    _ => "{",
                };
                if let Some(index) = stack.iter().rposition(|t| t.text == open) {
                    spans.push(stack[index].span.to(token.span));
                    stack.truncate(index);
                }
            }
            _ => {}
        }
    }
    spans.extend(
        stack
            .into_iter()
            .map(|t| Span::new(t.span.start, source.text.len())),
    );
    spans
}

pub(crate) fn legacy_blocks(source: &Source) -> Vec<Span> {
    if recant_syntax::edition::is_modern(&source.tokens) {
        return Vec::new();
    }
    let mut stack: Vec<(&str, usize)> = Vec::new();
    let mut spans = Vec::new();
    let mut procedure = None;
    for token in &source.tokens {
        let closing = match token.text.as_str() {
            "if" => Some("fi"),
            "from" => Some("until"),
            "local" => Some("delocal"),
            "for" => Some("rof"),
            "with" => Some("end"),
            _ => None,
        };
        if token.text == "procedure" {
            if let Some(start) = procedure.replace(token.span.start) {
                spans.push(Span::new(start, token.span.start.saturating_sub(1)));
            }
            spans.extend(
                stack
                    .drain(..)
                    .map(|(_, start)| Span::new(start, token.span.start)),
            );
        } else if let Some(close) = closing {
            stack.push((close, token.span.start));
        } else if let Some(index) = stack.iter().rposition(|(close, _)| *close == token.text) {
            let end = source.text[token.span.end..]
                .find(['\n', '\r'])
                .map_or(source.text.len(), |n| token.span.end + n);
            spans.push(Span::new(stack[index].1, end));
            stack.truncate(index);
        }
    }
    spans.extend(
        stack
            .into_iter()
            .map(|(_, start)| Span::new(start, source.text.len())),
    );
    if let Some(start) = procedure {
        spans.push(Span::new(start, source.text.len()));
    }
    spans
}
