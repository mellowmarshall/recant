use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::cleanup_v4::{boolean, core, tidy};
use crate::cleanup_v5::place;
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
            Rule::BitAnd | Rule::BitOr => idempotent(source, node, out),
            Rule::Conjunction | Rule::Expression => logic(source, node, constant, out),
            Rule::ConstBlock if source.modern => assignments(source, node, out),
            _ => {}
        }
        if matches!(node.rule, Rule::Sum | Rule::BitXor) {
            cancel(source, node, out);
        }
        nodes.extend(node.kids.iter().map(|kid| (kid, constant)));
    }
}

fn word<'a>(source: &Source<'a>, node: &Cst) -> &'a str {
    source.tokens[node.start].text.as_str()
}

fn same(source: &Source<'_>, a: &Cst, b: &Cst) -> bool {
    match (place(source, a), place(source, b)) {
        (Some(a), Some(b)) => source.words(a).eq(source.words(b)),
        _ => false,
    }
}

fn removal(source: &Source<'_>, cleanup: Cleanup, span: Span, edit: Span) -> Rewrite {
    Rewrite {
        cleanup,
        span,
        edit: source
            .comments(edit)
            .is_empty()
            .then(|| (edit, String::new())),
    }
}

fn idempotent(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    let kids = &node.kids;
    for index in (1..kids.len().saturating_sub(1)).step_by(2) {
        let (lhs, operator, rhs) = (&kids[index - 1], &kids[index], &kids[index + 1]);
        if !matches!(word(source, operator), "&" | "|") || !same(source, lhs, rhs) {
            continue;
        }
        let end = source.span(rhs).end;
        out.push(removal(
            source,
            Cleanup::IdempotentOp,
            Span::new(source.span(operator).start, end),
            Span::new(source.tokens[lhs.end - 1].span.end, end),
        ));
    }
}

fn cancel(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    let [lhs, operator, rhs, ..] = node.kids.as_slice() else {
        return;
    };
    let xor = match word(source, operator) {
        "-" if node.rule == Rule::Sum => false,
        "^" if node.rule == Rule::BitXor => true,
        _ => return,
    };
    if same(source, lhs, rhs) {
        out.push(Rewrite {
            cleanup: Cleanup::SelfCancel(xor),
            span: Span::new(source.span(lhs).start, source.span(rhs).end),
            edit: None,
        });
    }
}

fn literal(source: &Source<'_>, node: &Cst, value: u32) -> bool {
    let node = core(node);
    node.end == node.start + 1 && source.tokens[node.start].kind == Kind::Number(value)
}

fn logic(source: &Source<'_>, node: &Cst, constant: bool, out: &mut Vec<Rewrite>) {
    let kids = &node.kids;
    if kids.len() < 3 {
        return;
    }
    let and = node.rule == Rule::Conjunction;
    let (value, flag) = if and { (1, "true") } else { (0, "false") };
    let is_unit = |kid: &Cst| {
        literal(source, kid, value) || {
            let kid = core(kid);
            constant && kid.end == kid.start + 1 && word(source, kid) == flag
        }
    };
    let rest: Vec<_> = kids.iter().step_by(2).filter(|kid| !is_unit(kid)).collect();
    let sound = match rest.as_slice() {
        [] => boolean(source, &kids[0], constant),
        [only] => boolean(source, only, constant),
        _ => true,
    };
    if !sound {
        return;
    }
    let mut leading = is_unit(&kids[0]);
    for index in (1..kids.len() - 1).step_by(2) {
        let rhs = &kids[index + 1];
        if !is_unit(rhs) {
            continue;
        }
        leading &= index != 1;
        let end = source.span(rhs).end;
        out.push(removal(
            source,
            Cleanup::RedundantBoolLogic,
            Span::new(source.span(&kids[index]).start, end),
            Span::new(source.tokens[kids[index - 1].end - 1].span.end, end),
        ));
    }
    if leading {
        let start = source.span(&kids[0]).start;
        out.push(removal(
            source,
            Cleanup::RedundantBoolLogic,
            Span::new(start, source.span(&kids[1]).end),
            Span::new(start, source.span(&kids[2]).start),
        ));
    }
}

fn noop(source: &Source<'_>, assign: &Cst) -> bool {
    let [target, operator, expr] = assign.kids.as_slice() else {
        return false;
    };
    let plain = matches!(target.rule, Rule::Place | Rule::ConstReceiver)
        && !source
            .words(target)
            .any(|w| matches!(w, "[" | "]" | "(" | ")"));
    if !plain {
        return false;
    }
    let op: String = source.words(operator).collect();
    let copy = || place(source, expr).is_some_and(|rhs| source.words(target).eq(source.words(rhs)));
    match op.as_str() {
        "+=" | "-=" | "^=" | "<<=" | ">>=" | "rotl=" | "rotr=" => literal(source, expr, 0),
        "|=" => literal(source, expr, 0) || copy(),
        "*=" | "/=" => literal(source, expr, 1),
        "=" | "&=" => copy(),
        _ => false,
    }
}

fn assignments(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    let statements: Vec<_> = children(node, Rule::ConstStatement).collect();
    for (index, statement) in statements.iter().enumerate() {
        let Some(assign) = statement
            .kids
            .first()
            .filter(|kid| kid.rule == Rule::ConstAssignment && noop(source, kid))
        else {
            continue;
        };
        let edit = tidy(source, source.remove(&statements, index, index));
        out.push(Rewrite {
            cleanup: Cleanup::NoopConstAssign,
            span: source.span(assign),
            edit: source.comments(edit.0).is_empty().then_some(edit),
        });
    }
}
