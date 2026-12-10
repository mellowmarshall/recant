use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::cleanup_v4::{core, spaced, tidy};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Kind;
use recant_ast::span::Span;

pub(crate) fn scan(source: &Source<'_>, tree: &Cst, out: &mut Vec<Rewrite>) {
    let mut nodes = vec![(tree, false)];
    while let Some((node, constant)) = nodes.pop() {
        let constant = constant
            || (source.modern
                && matches!(
                    node.rule,
                    Rule::ConstFunction
                        | Rule::ConstDeclaration
                        | Rule::ModernConstDeclaration
                        | Rule::ConstAssert
                ));
        match node.rule {
            Rule::ContractClause | Rule::LoopClause => continue,
            Rule::Statements => withs(source, node, out),
            Rule::Sum | Rule::BitOr | Rule::BitXor | Rule::Product => identity(source, node, out),
            Rule::Comparison => compare(source, node, constant, out),
            _ => {}
        }
        nodes.extend(node.kids.iter().map(|kid| (kid, constant)));
    }
}

fn withs(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    if !source.modern {
        return;
    }
    let statements: Vec<_> = children(node, Rule::Statement).collect();
    for (index, statement) in statements.iter().enumerate() {
        let Some(with) = statement
            .kids
            .first()
            .filter(|kid| kid.rule == Rule::WithStatement)
        else {
            continue;
        };
        let mut blocks = children(with, Rule::Statements);
        let (Some(setup), Some(body)) = (blocks.next(), blocks.next()) else {
            continue;
        };
        if children(setup, Rule::Statement).next().is_some() {
            continue;
        }
        let span = source.span(with);
        let inner: Vec<_> = children(body, Rule::Statement).collect();
        let edit = match (inner.first(), inner.last()) {
            (Some(first), Some(last)) => {
                let (first, last) = (source.span(first).start, source.span(last).end);
                let kept = source.comments(Span::new(span.start, first)).is_empty()
                    && source.comments(Span::new(last, span.end)).is_empty()
                    && !inner
                        .iter()
                        .any(|s| s.kids.first().is_some_and(|k| k.rule == Rule::LetStatement));
                kept.then(|| (span, dedent(source, span.start, first, last)))
            }
            _ => source
                .comments(span)
                .is_empty()
                .then(|| tidy(source, source.remove(&statements, index, index))),
        };
        out.push(Rewrite {
            cleanup: Cleanup::EmptyWith,
            span: Span::new(span.start, source.span(setup).end),
            edit,
        });
    }
}

fn indent<'a>(source: &Source<'a>, at: usize) -> Option<&'a str> {
    let line = source.src[..at].rfind('\n').map_or(0, |i| i + 1);
    let lead = &source.src[line..at];
    lead.chars().all(|c| c == ' ' || c == '\t').then_some(lead)
}

fn dedent(source: &Source<'_>, outer: usize, first: usize, last: usize) -> String {
    let text = &source.src[first..last];
    let (Some(outer), Some(inner)) = (indent(source, outer), indent(source, first)) else {
        return text.to_owned();
    };
    let from = source.tokens.partition_point(|t| t.span.start < first);
    let broken = source.tokens[from..]
        .iter()
        .take_while(|t| t.span.end <= last)
        .any(|t| source.src[t.span.start..t.span.end].contains('\n'));
    if broken || !inner.starts_with(outer) || inner.len() == outer.len() {
        return text.to_owned();
    }
    let mut lines = text.split('\n');
    let mut result = lines.next().unwrap_or_default().to_owned();
    for line in lines {
        result.push('\n');
        match line.strip_prefix(inner) {
            Some(rest) => {
                result.push_str(outer);
                result.push_str(rest);
            }
            None => result.push_str(line),
        }
    }
    result
}

fn identity(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    let kids = &node.kids;
    if kids.len() < 3 {
        return;
    }
    let unit = Kind::Number(u32::from(node.rule == Rule::Product));
    let is_unit = |kid: &Cst| {
        let kid = core(kid);
        kid.end == kid.start + 1 && source.tokens[kid.start].kind == unit
    };
    let word = |kid: &Cst| source.tokens[kid.start].text.as_str();
    let mut push = |span: Span, edit: Span| {
        out.push(Rewrite {
            cleanup: Cleanup::IdentityOp,
            span,
            edit: source
                .comments(edit)
                .is_empty()
                .then(|| (edit, String::new())),
        });
    };
    let mut leading = is_unit(&kids[0]) && matches!(word(&kids[1]), "+" | "|" | "^" | "*");
    for index in (1..kids.len() - 1).step_by(2) {
        let (operator, rhs) = (&kids[index], &kids[index + 1]);
        if !matches!(word(operator), "+" | "-" | "|" | "^" | "*" | "/") || !is_unit(rhs) {
            continue;
        }
        leading &= index != 1;
        let start = source.tokens[kids[index - 1].end - 1].span.end;
        let end = source.span(rhs).end;
        push(
            Span::new(source.span(operator).start, end),
            Span::new(start, end),
        );
    }
    if leading {
        let start = source.span(&kids[0]).start;
        push(
            Span::new(start, source.span(&kids[1]).end),
            Span::new(start, source.span(&kids[2]).start),
        );
    }
}

fn flag(source: &Source<'_>, node: &Cst) -> Option<bool> {
    let node = core(node);
    if node.end != node.start + 1 {
        return None;
    }
    match source.tokens[node.start].text.as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

pub(crate) fn place<'a>(source: &Source<'_>, node: &'a Cst) -> Option<&'a Cst> {
    let node = core(node);
    let plain = matches!(
        (node.rule, node.kids.as_slice()),
        (Rule::Primary, [only]) if matches!(only.rule, Rule::Place | Rule::RecordFieldRead)
    );
    (plain
        && source
            .words(node)
            .all(|word| !matches!(word, "[" | "]" | "(" | ")")))
    .then_some(node)
}

fn compare(source: &Source<'_>, node: &Cst, constant: bool, out: &mut Vec<Rewrite>) {
    let [lhs, operator, rhs] = node.kids.as_slice() else {
        return;
    };
    let Some(op) = operator.kids.first().map(|kid| kid.rule) else {
        return;
    };
    let span = source.span(node);
    let flags = (flag(source, lhs), flag(source, rhs));
    if constant && flags != (None, None) {
        let (kept, value) = match flags {
            (None, Some(value)) => (lhs, value),
            (Some(value), None) => (rhs, value),
            _ => return,
        };
        if !matches!(op, Rule::Equal | Rule::NotEqual) {
            return;
        }
        let kept = if (op == Rule::Equal) == value {
            kept
        } else {
            core(kept)
        };
        let inner = source.span(kept);
        let text = &source.src[inner.start..inner.end];
        let replacement = if (op == Rule::Equal) == value {
            text.to_owned()
        } else if matches!(kept.rule, Rule::Primary | Rule::Unary) {
            format!("!{text}")
        } else {
            format!("!({text})")
        };
        let safe = source.comments(inner) == source.comments(span);
        out.push(Rewrite {
            cleanup: Cleanup::RedundantBoolCmp,
            span,
            edit: safe.then(|| (span, spaced(source, span.start, replacement))),
        });
        return;
    }
    let always = match op {
        Rule::Equal
        | Rule::LessEqual
        | Rule::GreaterEqual
        | Rule::SignedLessEqual
        | Rule::SignedGreaterEqual => true,
        Rule::NotEqual | Rule::Less | Rule::Greater | Rule::SignedLess | Rule::SignedGreater => {
            false
        }
        _ => return,
    };
    if let (Some(a), Some(b)) = (place(source, lhs), place(source, rhs))
        && source.words(a).eq(source.words(b))
    {
        out.push(Rewrite {
            cleanup: Cleanup::SelfComparison(always),
            span,
            edit: None,
        });
    }
}
