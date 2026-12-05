use crate::imports::Source;
use recant_syntax::engine::Cst;

pub(crate) fn tree(source: &Source) -> Option<Cst> {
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

pub(crate) fn walk(node: &Cst, visit: &mut impl FnMut(&Cst)) {
    visit(node);
    for child in &node.kids {
        walk(child, visit);
    }
}
