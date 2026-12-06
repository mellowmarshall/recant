use super::Edit;
use super::rules::Surface;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;

pub(super) fn remove(source: &Surface<'_>, statements: &[&Cst], first: usize, last: usize) -> Edit {
    let mut span = Span::new(
        source.span(statements[first]).start,
        source.span(statements[last]).end,
    );
    let whole = first == 0 && last + 1 == statements.len();
    if let Some(next) = source.tokens.get(statements[last].end)
        && next.text == ";"
    {
        span.end = next.span.end;
    } else if first > 0
        && let Some(previous) = source.tokens.get(statements[first].start - 1)
        && previous.text == ";"
    {
        span.start = previous.span.start;
    }
    let mut replacement = if whole && !source.modern {
        "skip".to_owned()
    } else {
        String::new()
    };
    replacement.push_str(&source.comments(span));
    Edit { span, replacement }
}
