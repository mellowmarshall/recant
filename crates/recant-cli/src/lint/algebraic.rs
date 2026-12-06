use super::rules::{Surface, children};
use super::{Finding, Rule, statement_edit};
use recant_ast::ast::{Program, StmtKind};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule as Syntax;
use recant_syntax::lexer::Kind;

pub(super) fn scan(source: &Surface<'_>, body: &Cst, findings: &mut Vec<Finding>) {
    let statements: Vec<_> = children(body, Syntax::Statement).collect();
    for (index, statement) in statements.iter().enumerate() {
        let Some(node) = statement.kids.first() else {
            continue;
        };
        let rule = match node.rule {
            Syntax::Update if zero_update(source, node) => Some(Rule::ZeroUpdate),
            _ => None,
        };
        if let Some(rule) = rule {
            findings.push(finding(source, &statements, index, index, rule));
        }
        if let Some(next) = statements.get(index + 1).and_then(|s| s.kids.first())
            && inverse(source, node, next)
        {
            findings.push(finding(
                source,
                &statements,
                index,
                index + 1,
                Rule::InversePair,
            ));
        }
    }
}

pub(super) fn effects(program: &Program) -> Vec<Span> {
    let mut effects = Vec::new();
    let mut bodies: Vec<_> = program
        .procs
        .iter()
        .map(|proc| proc.body.as_slice())
        .collect();
    while let Some(body) = bodies.pop() {
        for statement in body {
            match &statement.kind {
                StmtKind::Update { .. } | StmtKind::Swap(..) | StmtKind::Skip => {}
                StmtKind::If { t, f, .. } => {
                    effects.push(statement.span);
                    bodies.extend([t.as_slice(), f.as_slice()]);
                }
                StmtKind::Loop { b, r, .. } => {
                    effects.push(statement.span);
                    bodies.extend([b.as_slice(), r.as_slice()]);
                }
                _ => effects.push(statement.span),
            }
        }
    }
    effects
}

fn finding(
    source: &Surface<'_>,
    statements: &[&Cst],
    first: usize,
    last: usize,
    rule: Rule,
) -> Finding {
    let message = match rule {
        Rule::ZeroUpdate => "Updating this place by zero preserves its value",
        _ => "These adjacent reversible statements cancel each other",
    };
    Finding {
        rule,
        span: Span::new(
            source.span(statements[first]).start,
            source.span(statements[last]).end,
        ),
        message: message.into(),
        suggestion: "Remove the redundant statements".into(),
        edit: Some(statement_edit::remove(source, statements, first, last)),
    }
}

fn place(source: &Surface<'_>, node: &Cst) -> bool {
    node.rule == Syntax::Place && !source.words(node).any(|word| word == "[")
}

fn zero_update(source: &Surface<'_>, node: &Cst) -> bool {
    let Some(target) = children(node, Syntax::Place).next() else {
        return false;
    };
    let Some(expr) = children(node, Syntax::Expression).next() else {
        return false;
    };
    let tokens: Vec<_> = source.tokens[expr.start..expr.end]
        .iter()
        .filter(|token| !matches!(token.text.as_str(), "(" | ")"))
        .collect();
    place(source, target)
        && tokens
            .first()
            .is_some_and(|token| token.kind == Kind::Number(0))
        && tokens[1..].chunks(2).all(|cast| {
            matches!(cast,
            [keyword, ty] if keyword.text == "as" && matches!(ty.text.as_str(),
                "u8" | "i8" | "u16" | "i16" | "u32" | "i32" | "u64" | "i64"))
        })
}

fn total(source: &Surface<'_>, expr: &Cst) -> bool {
    if source
        .words(expr)
        .any(|w| matches!(w, "/" | "%" | "/$" | "%$" | "["))
    {
        return false;
    }
    let mut nodes = vec![expr];
    while let Some(node) = nodes.pop() {
        if node.rule == Syntax::Primary
            && node.kids.first().is_none_or(|child| {
                !matches!(
                    child.rule,
                    Syntax::Number
                        | Syntax::Place
                        | Syntax::RecordFieldRead
                        | Syntax::LeftParenthesis
                        | Syntax::ScalarLimit
                        | Syntax::CharacterLiteral
                )
            })
        {
            return false;
        }
        nodes.extend(&node.kids);
    }
    true
}

fn inverse(source: &Surface<'_>, a: &Cst, b: &Cst) -> bool {
    let targets = |node| children(node, Syntax::Place).collect::<Vec<_>>();
    let (ap, bp) = (targets(a), targets(b));
    if ap.iter().chain(&bp).any(|p| !place(source, p)) {
        return false;
    }
    let same = |a, b| source.words(a).eq(source.words(b));
    match (a.rule, b.rule, ap.as_slice(), bp.as_slice()) {
        (Syntax::Update, Syntax::Update, [x], [y]) if same(x, y) => {
            let (Some(ae), Some(be)) = (
                children(a, Syntax::Expression).next(),
                children(b, Syntax::Expression).next(),
            ) else {
                return false;
            };
            let (ao, bo) = (
                source.tokens[x.end].text.as_str(),
                source.tokens[y.end].text.as_str(),
            );
            matches!(
                (ao, bo),
                ("+=", "-=")
                    | ("-=", "+=")
                    | ("^=", "^=")
                    | ("rotl=", "rotr=")
                    | ("rotr=", "rotl=")
            ) && same(ae, be)
                && total(source, ae)
        }
        (Syntax::Swap, Syntax::Swap, [x, y], [z, w]) => {
            (same(x, z) && same(y, w)) || (same(x, w) && same(y, z))
        }
        _ => false,
    }
}
