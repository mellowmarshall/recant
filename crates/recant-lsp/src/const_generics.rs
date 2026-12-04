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
    let mut parens = 0usize;
    let mut angles = 1usize;
    for start in (0..end).rev() {
        match tokens[start].text.as_str() {
            ")" => parens += 1,
            "(" => parens = parens.checked_sub(1)?,
            ">" if parens == 0 => angles += 1,
            "<" if parens == 0 => {
                angles -= 1;
                if angles == 0 {
                    return (start >= 2 && tokens[start - 1].text == "::").then(|| start - 2);
                }
            }
            _ => {}
        }
    }
    None
}
