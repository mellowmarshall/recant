use super::rules::{Surface, children};
use super::{Checked, Edit, Finding, Rule, cast_types, fix, uncompute};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;
use std::path::Path;

pub(super) fn scan(
    path: &Path,
    source: &Surface<'_>,
    tree: &Cst,
    uncompute: &uncompute::Analyzer<'_>,
    checked: &Checked,
    findings: &mut Vec<Finding>,
) {
    let valid = |finding: &Finding| {
        finding.edit.as_ref().is_some_and(|edit| {
            checked
                .recheck(path, &edit.apply(source.src), false)
                .is_ok_and(|next| fix::same_control_and_data(checked, &next))
        })
    };
    let mut candidates = Vec::new();
    let mut nodes = vec![tree];
    while let Some(node) = nodes.pop() {
        match node.rule {
            Syntax::LocalStatement => candidates.extend(
                manual(source, node, uncompute)
                    .filter(&valid)
                    .or_else(|| source.manual_uncompute(node, uncompute, &valid)),
            ),
            Syntax::Statements => skips(source, node, &mut candidates),
            _ => {}
        }
        nodes.extend(node.kids.iter().rev());
    }
    for target in cast_types::identities(source, tree) {
        let start = source.src[..source.tokens[target.start - 1].span.start]
            .trim_end_matches([' ', '\t'])
            .len();
        let span = Span::new(start, source.span(target).end);
        candidates.push(Finding {
            rule: Rule::IdentityCast,
            span,
            message: "The expression already has the cast's integer type".into(),
            suggestion: "Remove the identity cast".into(),
            edit: Some(Edit {
                span,
                replacement: source.comments(span),
            }),
        });
    }
    findings.extend(candidates.into_iter().filter(valid));
}

pub(super) fn with_setup(
    source: &Surface<'_>,
    node: &Cst,
    statements: &[&Cst],
    init: &Cst,
    operand: &Cst,
) -> Finding {
    let span = source.span(node);
    let first = statements[0];
    let last = statements[statements.len() - 1];
    let mut body_start = source.span(first).end;
    if let Some(token) = source.tokens.get(first.end)
        && token.text == ";"
    {
        body_start = token.span.end;
    }
    let replacement = format!(
        "with {{ let{}{}{}{} }} do {{{}{}}}",
        &source.src[source.tokens[node.start].span.end..source.span(init).start],
        source.text(operand),
        source.comments(Span::new(
            source.span(init).start,
            source.span(operand).start
        )),
        source.comments(Span::new(source.span(operand).end, body_start)),
        &source.src[body_start..source.span(last).start],
        source.comments(Span::new(source.span(last).start, span.end)),
    );
    Finding {
        rule: Rule::ManualUncompute,
        span,
        message: "The local and its setup can uncompute automatically".into(),
        suggestion: "Use a with block and a let temporary".into(),
        edit: Some(Edit { span, replacement }),
    }
}

fn manual(
    source: &Surface<'_>,
    node: &Cst,
    uncompute: &uncompute::Analyzer<'_>,
) -> Option<Finding> {
    let [init, close]: [&Cst; 2] = children(node, Syntax::Expression)
        .collect::<Vec<_>>()
        .try_into()
        .ok()?;
    if !source.words(init).eq(source.words(close)) {
        return None;
    }
    let body = children(node, Syntax::Statements).next()?;
    if !uncompute.manual_safe(node, init, body) {
        return None;
    }
    let span = source.span(node);
    let local = &source.tokens[node.start];
    let init_end = source.span(init).end;
    let body_span = source.span(body);
    let replacement = format!(
        "with {{ let{} }} do{}{}",
        &source.src[local.span.end..init_end],
        &source.src[init_end..body_span.end],
        source.comments(Span::new(body_span.end, span.end)),
    );
    Some(Finding {
        rule: Rule::ManualUncompute,
        span,
        message: "The local can uncompute automatically".into(),
        suggestion: "Use a with block and a let temporary".into(),
        edit: Some(Edit { span, replacement }),
    })
}

fn skips(source: &Surface<'_>, node: &Cst, findings: &mut Vec<Finding>) {
    if source.tokens.get(node.start).is_none_or(|t| t.text != "{") {
        return;
    }
    for statement in children(node, Syntax::Statement) {
        let Some(skip) = children(statement, Syntax::SkipStatement).next() else {
            continue;
        };
        let mut span = source.span(skip);
        if let Some(next) = source.tokens.get(skip.end)
            && next.text == ";"
        {
            span.end = next.span.end;
        }
        findings.push(Finding {
            rule: Rule::RedundantSkip,
            span: source.span(skip),
            message: "Brace blocks do not need skip statements".into(),
            suggestion: "Remove the skip statement".into(),
            edit: Some(Edit {
                span,
                replacement: source.comments(span),
            }),
        });
    }
}
