use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::engine::Cst;
use crate::grammar::Rule;
use recant_ast::span::Span;

pub(crate) fn check(
    source: &Source<'_>,
    statements: &[&Cst],
    index: usize,
    out: &mut Vec<Rewrite>,
) {
    let Some(node) = statements[index].kids.first() else {
        return;
    };
    if node.rule != Rule::LocalStatement {
        return;
    }
    let (Some(name), Some(body)) = (
        children(node, Rule::Identifier).next(),
        children(node, Rule::Statements).next(),
    ) else {
        return;
    };
    let name = source.tokens[name.start].text.as_str();
    let expressions: Vec<_> = children(node, Rule::Expression).collect();
    let same = match expressions.as_slice() {
        [] => true,
        [init, close] => source.words(init).eq(source.words(close)) && literal(source, init),
        _ => false,
    };
    let array = source.tokens[node.start..body.start]
        .iter()
        .any(|t| t.text == "[");
    if !same || array || named(source, body, name) {
        return;
    }
    let inner: Vec<_> = children(body, Rule::Statement).collect();
    if inner
        .iter()
        .any(|s| s.kids.first().is_some_and(|k| k.rule == Rule::LetStatement))
    {
        return;
    }
    let span = source.span(node);
    let (edit, replacement) = match (inner.first(), inner.last()) {
        (Some(first), Some(last)) => {
            let (first, last) = (source.span(first), source.span(last));
            let mut text = source.src[first.start..last.end].to_owned();
            text.push_str(&source.comments(Span::new(span.start, first.start)));
            text.push_str(&source.comments(Span::new(last.end, span.end)));
            (span, text)
        }
        _ => source.remove(statements, index),
    };
    out.push(Rewrite {
        cleanup: Cleanup::UnusedLocal,
        span,
        edit,
        replacement,
    });
}

fn named(source: &Source<'_>, body: &Cst, name: &str) -> bool {
    (body.start..body.end).any(|i| {
        source.tokens[i].text == name
            && (i == 0 || !matches!(source.tokens[i - 1].text.as_str(), "." | "::"))
    })
}

fn literal(source: &Source<'_>, expr: &Cst) -> bool {
    if source
        .words(expr)
        .any(|w| matches!(w, "/" | "%" | "/$" | "%$"))
    {
        return false;
    }
    let mut nodes = vec![expr];
    while let Some(node) = nodes.pop() {
        match node.rule {
            Rule::Place | Rule::RecordFieldRead | Rule::ConstRecordUpdate => return false,
            Rule::Primary
                if node.kids.first().is_none_or(|child| {
                    !matches!(
                        child.rule,
                        Rule::Number
                            | Rule::CharacterLiteral
                            | Rule::ScalarLimit
                            | Rule::LeftParenthesis
                            | Rule::ConstRecordLiteral
                            | Rule::ConstExpressionRecord
                            | Rule::ConstTupleLiteral
                            | Rule::ConstExpressionArray
                    )
                }) =>
            {
                return false;
            }
            _ => {}
        }
        nodes.extend(&node.kids);
    }
    true
}
