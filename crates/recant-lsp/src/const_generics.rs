use crate::symbols::{Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn index(proc: &Cst, tokens: &[Token], scope: Span, symbols: &mut Vec<Symbol>) {
    crate::trait_symbols::index_type_params(proc, tokens, scope, symbols);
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
    let mut angles = match tokens[end].text.as_str() {
        ">" => 1usize,
        ">>" => 2usize,
        _ => return Some(end),
    };
    let mut nest = 0usize;
    for start in (0..end).rev() {
        match tokens[start].text.as_str() {
            ")" | "]" | "}" => nest += 1,
            "(" | "[" | "{" => nest = nest.checked_sub(1)?,
            ">" if nest == 0 => angles += 1,
            ">>" if nest == 0 => angles += 2,
            "<" if nest == 0 && start >= 1 && tokens[start - 1].text == "::" => {
                angles -= 1;
                if angles == 0 {
                    return (start >= 2).then(|| start - 2);
                }
            }
            "<" if nest == 0
                && angles > 1
                && start >= 1
                && tokens[start - 1].kind == recant_syntax::lexer::Kind::Identifier =>
            {
                angles -= 1;
            }
            _ => {}
        }
    }
    None
}
