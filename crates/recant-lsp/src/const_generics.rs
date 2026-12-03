use crate::symbols::{Class, Symbol};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use recant_syntax::span::Span;

pub(crate) fn index(proc: &Cst, tokens: &[Token], scope: Span, symbols: &mut Vec<Symbol>) {
    for param in proc
        .kids
        .iter()
        .filter(|n| n.rule == Rule::ConstParameters)
        .flat_map(|n| &n.kids)
        .filter(|n| n.rule == Rule::ConstParameter)
    {
        let Some(id) = param.kids.iter().find(|n| n.rule == Rule::Identifier) else {
            continue;
        };
        let token = &tokens[id.start];
        let span = tokens[param.start].span.to(tokens[param.end - 1].span);
        symbols.push(Symbol {
            name: token.text.clone(),
            class: Class::Const,
            span,
            selection: token.span,
            signature: span,
            scope: Some(scope),
            owner: None,
            scalar: Some("u32".into()),
            struct_type: None,
            initializer: None,
            secret: false,
        });
    }
}

pub(crate) fn callee(tokens: &[Token], open: usize) -> Option<usize> {
    let end = open.checked_sub(1)?;
    if tokens[end].text != ">" {
        return Some(end);
    }
    let start = tokens[..end].iter().rposition(|t| t.text == "<")?;
    if start < 2 || tokens[start - 1].text != "::" {
        return None;
    }
    Some(start - 2)
}
