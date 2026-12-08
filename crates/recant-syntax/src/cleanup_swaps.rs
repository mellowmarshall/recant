use crate::cleanup::{Cleanup, Rewrite, Source};
use crate::engine::Cst;
use crate::grammar::Rule;
use recant_ast::span::Span;

pub(crate) fn check(
    source: &Source<'_>,
    statements: &[&Cst],
    index: usize,
    out: &mut Vec<Rewrite>,
) {
    let Some([x, y]) = operands(statements[index]) else {
        return;
    };
    let same = |a: &Cst, b: &Cst| source.words(a).eq(source.words(b));
    let fixable = |ops: [&Cst; 2]| {
        ops.iter()
            .all(|op| op.rule == Rule::Place && !source.words(op).any(|w| w == "["))
    };
    if same(x, y) {
        out.push(Rewrite {
            cleanup: Cleanup::SelfSwap,
            span: source.span(statements[index]),
            edit: fixable([x, y]).then(|| source.remove(statements, index, index)),
        });
        return;
    }
    let Some([z, w]) = statements.get(index + 1).and_then(|s| operands(s)) else {
        return;
    };
    let cancels = (same(x, z) && same(y, w)) || (same(x, w) && same(y, z));
    if !cancels || dependent(source, [x, y]) {
        return;
    }
    out.push(Rewrite {
        cleanup: Cleanup::DoubleSwap,
        span: Span::new(
            source.span(statements[index]).start,
            source.span(statements[index + 1]).end,
        ),
        edit: fixable([x, y]).then(|| source.remove(statements, index, index + 1)),
    });
}

fn operands(statement: &Cst) -> Option<[&Cst; 2]> {
    let node = statement.kids.first()?;
    if !matches!(
        node.rule,
        Rule::Swap | Rule::ArrayExchange | Rule::IndexedSwap | Rule::MemoryExchange
    ) {
        return None;
    }
    node.kids
        .iter()
        .filter(|kid| kid.rule != Rule::SwapOperator)
        .collect::<Vec<_>>()
        .try_into()
        .ok()
}

fn dependent(source: &Source<'_>, ops: [&Cst; 2]) -> bool {
    let roots: Vec<&str> = ops
        .iter()
        .filter_map(|op| source.words(op).next())
        .filter(|root| *root != "m")
        .collect();
    ops.iter().any(|op| {
        op.kids
            .iter()
            .filter(|kid| kid.rule == Rule::Expression)
            .any(|index| source.words(index).any(|word| roots.contains(&word)))
    })
}
