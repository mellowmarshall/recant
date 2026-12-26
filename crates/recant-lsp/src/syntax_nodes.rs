use crate::imports::Source;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

pub(crate) fn parse(source: &Source) -> Option<Cst> {
    if recant_syntax::edition::is_modern(&source.tokens) {
        Some(recant_syntax::parse::modern_index(
            &source.text,
            &source.tokens,
        ))
    } else {
        recant_syntax::parse::concrete(&source.text)
            .ok()
            .map(|(_, tree)| tree)
    }
}

pub(crate) fn tree(source: &Source) -> Option<&Cst> {
    source.exact_tree.as_ref()
}

pub(crate) fn walk(node: &Cst, visit: &mut impl FnMut(&Cst)) {
    visit(node);
    for child in &node.kids {
        walk(child, visit);
    }
}

/// Follow the branch containing the full diagnostic or declaration span.
pub(crate) fn enclosing<'a>(source: &'a Source, span: Span, rules: &[Rule]) -> Option<&'a Cst> {
    let mut node = tree(source)?;
    loop {
        node = node.kids.iter().find(|child| {
            crate::syntax_ranges::node_span(&source.tokens, child)
                .is_some_and(|s| s.start <= span.start && span.end <= s.end)
        })?;
        if rules.contains(&node.rule) {
            return Some(node);
        }
    }
}
