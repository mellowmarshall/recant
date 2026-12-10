use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Kind;
use recant_ast::span::Span;

pub(crate) fn scan(source: &Source<'_>, tree: &Cst, out: &mut Vec<Rewrite>) {
    let mut nodes = vec![(tree, false)];
    while let Some((node, constant)) = nodes.pop() {
        let constant = constant || node.rule == Rule::ConstFunction;
        match node.rule {
            Rule::MatchGuard => guard(source, node, constant, out),
            Rule::Statements => asserts(source, node, out),
            Rule::Shift => shifts(source, node, out),
            Rule::Unary => {
                if let Some(operand) = negation(source, node, constant, out) {
                    nodes.push((operand, constant));
                    continue;
                }
            }
            _ => {}
        }
        nodes.extend(node.kids.iter().map(|kid| (kid, constant)));
    }
}

fn truth(source: &Source<'_>, node: &Cst, constant: bool) -> Option<bool> {
    let mut tokens = source.tokens[node.start..node.end]
        .iter()
        .filter(|token| !matches!(token.text.as_str(), "(" | ")"));
    let only = tokens.next()?;
    if tokens.next().is_some() {
        return None;
    }
    match (&only.kind, only.text.as_str()) {
        (Kind::Number(value), _) => Some(*value != 0),
        (Kind::WideNumber(_), _) => Some(true),
        (_, "true") if constant => Some(true),
        (_, "false") if constant => Some(false),
        _ => None,
    }
}

fn guard(source: &Source<'_>, node: &Cst, constant: bool, out: &mut Vec<Rewrite>) {
    let Some(value) = children(node, Rule::Expression)
        .next()
        .and_then(|expr| truth(source, expr, constant))
    else {
        return;
    };
    let span = source.span(node);
    let edit = value.then(|| {
        let start = source.src[..span.start].trim_end_matches([' ', '\t']).len();
        let start = start.max(source.tokens[node.start - 1].span.end);
        Span::new(start, span.end)
    });
    let edit = edit
        .filter(|edit| source.comments(*edit).is_empty())
        .map(|edit| (edit, String::new()));
    out.push(Rewrite {
        cleanup: Cleanup::RedundantMatchGuard(value),
        span,
        edit,
    });
}

fn asserts(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    let statements: Vec<_> = children(node, Rule::Statement).collect();
    for (index, statement) in statements.iter().enumerate() {
        let Some(assert) = statement
            .kids
            .first()
            .filter(|kid| kid.rule == Rule::AssertStatement)
        else {
            continue;
        };
        let holds = children(assert, Rule::Expression)
            .next()
            .and_then(|expr| truth(source, expr, false))
            == Some(true);
        if holds {
            out.push(Rewrite {
                cleanup: Cleanup::RedundantAssert,
                span: source.span(assert),
                edit: Some(tidy(source, source.remove(&statements, index, index))),
            });
        }
    }
}

pub(crate) fn tidy(source: &Source<'_>, (mut span, replacement): (Span, String)) -> (Span, String) {
    let bytes = source.src.as_bytes();
    if replacement.is_empty()
        && span.start > 0
        && bytes[span.start - 1] == b' '
        && bytes.get(span.end) == Some(&b' ')
    {
        span.end += 1;
    }
    (span, replacement)
}

fn shifts(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    for (index, operator) in node.kids.iter().enumerate() {
        if operator.rule != Rule::ShiftOperator || index == 0 {
            continue;
        }
        let Some(rhs) = node.kids.get(index + 1) else {
            continue;
        };
        if truth(source, rhs, false) != Some(false) {
            continue;
        }
        let start = source.tokens[node.kids[index - 1].end - 1].span.end;
        let edit = Span::new(start, source.span(rhs).end);
        out.push(Rewrite {
            cleanup: Cleanup::ZeroShift,
            span: Span::new(source.span(operator).start, edit.end),
            edit: source
                .comments(edit)
                .is_empty()
                .then(|| (edit, String::new())),
        });
    }
}

pub(crate) fn core(node: &Cst) -> &Cst {
    let mut node = node;
    loop {
        match (node.rule, node.kids.as_slice()) {
            (
                Rule::Expression
                | Rule::Conjunction
                | Rule::Comparison
                | Rule::BitOr
                | Rule::BitXor
                | Rule::BitAnd
                | Rule::Shift
                | Rule::Sum
                | Rule::Product
                | Rule::Cast
                | Rule::Unary,
                [only],
            ) => node = only,
            (Rule::Primary, [open, inner, close])
                if open.rule == Rule::LeftParenthesis
                    && inner.rule == Rule::Expression
                    && close.rule == Rule::RightParenthesis =>
            {
                node = inner
            }
            _ => return node,
        }
    }
}

pub(crate) fn prefix(node: &Cst) -> Option<(Rule, &Cst)> {
    match (node.rule, node.kids.as_slice()) {
        (Rule::Unary, [op, operand]) if op.rule == Rule::PrefixOperator => {
            Some((op.kids.first()?.rule, operand))
        }
        _ => None,
    }
}

fn double(node: &Cst) -> Option<(Rule, &Cst)> {
    let (op, operand) = prefix(node)?;
    let (inner, operand) = prefix(core(operand))?;
    (op == inner && matches!(op, Rule::Not | Rule::Complement)).then_some((op, operand))
}

pub(crate) fn boolean(source: &Source<'_>, node: &Cst, constant: bool) -> bool {
    let node = core(node);
    match node.rule {
        Rule::Expression | Rule::Conjunction | Rule::Comparison => node.kids.len() > 1,
        Rule::Unary => prefix(node).is_some_and(|(op, _)| op == Rule::Not),
        _ => {
            constant
                && node.end == node.start + 1
                && matches!(source.tokens[node.start].text.as_str(), "true" | "false")
        }
    }
}

fn negation<'a>(
    source: &Source<'_>,
    node: &'a Cst,
    constant: bool,
    out: &mut Vec<Rewrite>,
) -> Option<&'a Cst> {
    let (op, mut operand) = double(node)?;
    if op == Rule::Not && !boolean(source, operand, constant) {
        return None;
    }
    while let Some((inner_op, next)) = double(core(operand)) {
        if inner_op == Rule::Not && !boolean(source, next, constant) {
            break;
        }
        operand = next;
    }
    let span = source.span(node);
    let inner = core(operand);
    let text = &source.src[source.span(inner).start..source.span(inner).end];
    let atom = matches!(inner.rule, Rule::Primary | Rule::Unary);
    let replacement = spaced(
        source,
        span.start,
        if atom {
            text.to_owned()
        } else {
            format!("({text})")
        },
    );
    let kept = source.comments(source.span(inner)) == source.comments(span);
    out.push(Rewrite {
        cleanup: Cleanup::DoubleNegation,
        span,
        edit: kept.then_some((span, replacement)),
    });
    Some(operand)
}

pub(crate) fn spaced(source: &Source<'_>, start: usize, mut replacement: String) -> String {
    let before = source.src[..start].chars().next_back();
    let first = replacement.chars().next();
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let punct = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace() && !word(Some(c)));
    if (word(before) && word(first))
        || (punct(before) && punct(first) && !matches!(before, Some('(' | '[' | '{' | ',')))
    {
        replacement.insert(0, ' ');
    }
    replacement
}
