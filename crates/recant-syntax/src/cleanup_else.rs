use crate::cleanup::{Cleanup, Rewrite, Source};
use crate::engine::Cst;
use crate::grammar::Rule;
use recant_ast::span::Span;

pub(crate) fn scan(source: &Source<'_>, tree: &Cst, out: &mut Vec<Rewrite>) {
    let mut nodes = vec![tree];
    while let Some(node) = nodes.pop() {
        let body = match node.rule {
            Rule::IfStatement | Rule::ModernIfLet => Some(Rule::Statements),
            Rule::ConstIf => Some(Rule::ConstBlock),
            _ => None,
        };
        if let Some(body) = body {
            check(source, node, body, out);
        }
        nodes.extend(&node.kids);
    }
}

fn check(source: &Source<'_>, node: &Cst, body: Rule, out: &mut Vec<Rewrite>) {
    let Some(block) = node.kids.iter().find(|kid| {
        kid.rule == body
            && kid.end == kid.start + 2
            && kid.start >= 2
            && source.tokens[kid.start - 1].text == "else"
    }) else {
        return;
    };
    let before = &source.tokens[block.start - 2];
    if before.text != "}" {
        return;
    }
    let edit = Span::new(before.span.end, source.tokens[block.end - 1].span.end);
    if !source.comments(edit).is_empty() {
        return;
    }
    out.push(Rewrite {
        cleanup: Cleanup::EmptyElse,
        span: Span::new(source.tokens[block.start - 1].span.start, edit.end),
        edit: Some((edit, String::new())),
    });
}
