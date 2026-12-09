use crate::analysis::Analysis;
use crate::symbols::{Class, Symbol};
use crate::syntax_nodes;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

pub(crate) fn binding(doc: &Analysis, file: usize, symbol: &Symbol) -> bool {
    symbol.class == Class::Variable
        && symbol.scalar.is_none()
        && symbol.struct_type.is_none()
        && symbol
            .initializer
            .as_ref()
            .is_some_and(|expr| expr.rule == Rule::Expression && expression(doc, file, expr, 64))
}

pub(crate) fn expression(doc: &Analysis, file: usize, expr: &Cst, depth: usize) -> bool {
    let Some(depth) = depth.checked_sub(1) else {
        return false;
    };
    let tokens = &doc.graph.files[file].tokens;
    let text = |index: usize| tokens.get(index).map(|token| token.text.as_str());
    match expr.rule {
        Rule::Comparison | Rule::Expression | Rule::Conjunction if expr.kids.len() > 1 => true,
        Rule::Unary if text(expr.start) == Some("!") => true,
        Rule::Cast if expr.kids.len() > 1 => expr
            .kids
            .iter()
            .rfind(|n| n.rule == Rule::CastType)
            .is_some_and(|target| text(target.start) == Some("bool")),
        Rule::Place => expr
            .end
            .checked_sub(1)
            .and_then(|last| doc.resolve(file, last))
            .is_some_and(|hit| hit.symbol.scalar.as_deref() == Some("bool")),
        _ => {
            let mut operands = expr
                .kids
                .iter()
                .filter(|child| !child.kids.is_empty() || child.rule == Rule::Number)
                .peekable();
            operands.peek().is_some() && operands.all(|child| expression(doc, file, child, depth))
        }
    }
}

pub(crate) fn combines(doc: &Analysis, file: usize, expr: &Cst) -> bool {
    let mut found = false;
    syntax_nodes::walk(expr, &mut |node| {
        found |= expression(doc, file, node, 64);
    });
    found
}

pub(crate) fn reads_word(doc: &Analysis, file: usize, expr: &Cst) -> bool {
    let mut found = false;
    syntax_nodes::walk(expr, &mut |node| {
        found |= node.rule == Rule::Place
            && node
                .end
                .checked_sub(1)
                .and_then(|last| doc.resolve(file, last))
                .is_some_and(|hit| binding(doc, hit.file, hit.symbol));
    });
    found
}
