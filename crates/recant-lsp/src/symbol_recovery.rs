use crate::imports::Source;
use crate::symbols::{Class, Index};
use recant_syntax::grammar::Rule;

pub(crate) fn procedures(index: &mut Index<'_>, source: &Source) {
    if recant_syntax::edition::is_modern(index.tokens) {
        return;
    }
    let starts: Vec<_> = index
        .tokens
        .iter()
        .filter(|t| t.text == "procedure")
        .collect();
    if starts.len()
        == index
            .symbols
            .iter()
            .filter(|s| s.class == Class::Procedure)
            .count()
    {
        return;
    }
    for token in starts.into_iter().rev() {
        if let Ok((_, tree)) = recant_syntax::parse::concrete(&source.text[..token.span.start]) {
            for procedure in tree.kids.iter().filter(|node| node.rule == Rule::Procedure) {
                if !index.symbols.iter().any(|symbol| {
                    symbol.class == Class::Procedure
                        && symbol.span.start == index.tokens[procedure.start].span.start
                }) {
                    index.procedure(procedure);
                }
            }
            break;
        }
    }
}
