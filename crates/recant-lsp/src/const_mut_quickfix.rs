use crate::analysis::{Analysis, Report};
use crate::symbols::{self, Class};
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;

const CHECKED: &str = "assignment requires a mutable const fn local";
const EVALUATED: &str = "cannot assign to an immutable local or parameter";

pub(crate) fn fix(doc: &Analysis, report: &Report) -> Option<(String, Span, String)> {
    if !matches!(report.message.as_str(), CHECKED | EVALUATED) {
        return None;
    }
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let exact = |span: Span| {
        symbols::token_at(tokens, span.start).filter(|index| tokens[*index].span == span)
    };
    let name = &tokens[exact(report.span)?].text;
    let hit = doc.named(0, report.span.start, name, Some(Class::Variable))?;
    if hit.file != 0 {
        return None;
    }
    let binding = exact(hit.symbol.selection)?;
    let tree = syntax_nodes::tree(source)?;
    let mut immutable = false;
    syntax_nodes::walk(&tree, &mut |node| {
        immutable |= matches!(
            node.rule,
            Rule::ConstNamePattern | Rule::ConstReceiverParameter
        ) && node.start == binding
            && node.end == binding + 1;
    });
    let start = hit.symbol.selection.start;
    immutable.then(|| {
        (
            format!("Make `{name}` mutable"),
            Span::new(start, start),
            "mut ".into(),
        )
    })
}
