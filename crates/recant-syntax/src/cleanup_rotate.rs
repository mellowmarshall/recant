use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::cleanup_widths::Widths;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Kind;

pub(crate) fn check(
    source: &Source<'_>,
    widths: &Widths,
    statements: &[&Cst],
    index: usize,
    out: &mut Vec<Rewrite>,
) {
    let Some(node) = statements[index].kids.first() else {
        return;
    };
    if node.rule != Rule::Update {
        return;
    }
    let (Some(place), Some(op), Some(expr)) = (
        children(node, Rule::Place).next(),
        children(node, Rule::UpdateOperator).next(),
        children(node, Rule::Expression).next(),
    ) else {
        return;
    };
    if !matches!(
        op.kids.first().map(|k| k.rule),
        Some(Rule::RotateLeftAssign | Rule::RotateRightAssign)
    ) || source.words(place).any(|w| matches!(w, "[" | "::"))
    {
        return;
    }
    let Some(amount) = constant(source, expr) else {
        return;
    };
    let redundant = amount > 0
        && (amount % 64 == 0 || (amount % 32 == 0 && widths.place(source, place) == Some(32)));
    if redundant {
        let (edit, replacement) = source.remove(statements, index);
        out.push(Rewrite {
            cleanup: Cleanup::RedundantRotate,
            span: source.span(node),
            edit,
            replacement,
        });
    }
}

fn constant(source: &Source<'_>, expr: &Cst) -> Option<u64> {
    let tokens: Vec<_> = source.tokens[expr.start..expr.end]
        .iter()
        .filter(|token| !matches!(token.text.as_str(), "(" | ")"))
        .collect();
    let (first, casts) = tokens.split_first()?;
    let value = match first.kind {
        Kind::Number(v) => u64::from(v),
        _ => return None,
    };
    let fits = casts.chunks(2).all(|cast| {
        matches!(cast, [keyword, ty] if keyword.text == "as"
            && matches!(ty.text.as_str(), "u32" | "u64"))
    });
    (fits && value < 1 << 31).then_some(value)
}
