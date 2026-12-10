use crate::cleanup_actions::Edit;
use crate::statement_selection::{IRREVERSIBLE, Surface, holds, statements};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

type Patch = (Span, String);

pub(crate) fn edits(
    surface: &Surface<'_>,
    tree: &Cst,
    start: usize,
    end: usize,
    out: &mut Vec<Edit>,
) {
    let (from, to) = if start == end {
        (start, end)
    } else {
        surface.trimmed(start, end)
    };
    let selected: Vec<&Cst> = if start == end {
        surface.innermost(tree, start).into_iter().collect()
    } else {
        surface.aligned(tree, from, to)
    };
    if let (Some(first), Some(last)) = (selected.first(), selected.last()) {
        let span = Span::new(surface.span(first).start, surface.span(last).end);
        if let Some(replacement) = sequence(surface, &selected)
            && replacement != surface.text[span.start..span.end]
        {
            out.push(Edit {
                span,
                replacement,
                title: if selected.len() == 1 {
                    "Invert reversible statement"
                } else {
                    "Invert selected reversible statements"
                },
            });
        }
        if start != end
            && recant_syntax::edition::is_modern(surface.tokens)
            && !selected.iter().any(|s| holds(s, &IRREVERSIBLE))
        {
            let indent = surface.indent(span.start);
            let inner = format!("{indent}  ");
            out.push(Edit {
                span,
                replacement: format!(
                    "with {{\n{}\n{indent}}} {{\n{inner}\n{indent}}}",
                    surface.shifted(span, &inner)
                ),
                title: "Wrap in with auto-uncompute block",
            });
        }
    }
    crate::syntax_nodes::walk(tree, &mut |node| {
        if matches!(
            node.rule,
            Rule::Swap | Rule::IndexedSwap | Rule::ArrayExchange | Rule::MemoryExchange
        ) && let [left, _, right] = node.kids.as_slice()
            && surface.slice(left) != surface.slice(right)
            && surface.span(node).start <= from
            && to <= surface.span(node).end
        {
            let mut patches = Vec::new();
            exchange(surface, left, right, &mut patches);
            out.push(Edit {
                span: surface.span(node),
                replacement: render(surface, node, patches),
                title: "Flip swap operands",
            });
        }
    });
}

fn sequence(surface: &Surface<'_>, items: &[&Cst]) -> Option<String> {
    let mut output = String::new();
    for (index, item) in items.iter().rev().enumerate() {
        if index > 0 {
            let before = surface.span(items[index - 1]).end;
            let after = surface.span(items[index]).start;
            output.push_str(&surface.text[before..after]);
        }
        output.push_str(&statement(surface, item.kids.first()?)?);
    }
    Some(output)
}

fn kids(node: &Cst, rule: Rule) -> Vec<&Cst> {
    node.kids.iter().filter(|kid| kid.rule == rule).collect()
}

fn exchange(surface: &Surface<'_>, a: &Cst, b: &Cst, patches: &mut Vec<Patch>) {
    patches.push((surface.span(a), surface.slice(b).into()));
    patches.push((surface.span(b), surface.slice(a).into()));
}

fn blocks(surface: &Surface<'_>, bodies: &[&Cst], patches: &mut Vec<Patch>) -> Option<()> {
    for body in bodies {
        let items = statements(body);
        if let (Some(first), Some(last)) = (items.first(), items.last()) {
            patches.push((
                Span::new(surface.span(first).start, surface.span(last).end),
                sequence(surface, &items)?,
            ));
        }
    }
    Some(())
}

fn render(surface: &Surface<'_>, node: &Cst, mut patches: Vec<Patch>) -> String {
    patches.sort_by_key(|(span, _)| *span);
    let whole = surface.span(node);
    let mut at = whole.start;
    let mut output = String::new();
    for (span, replacement) in patches {
        output.push_str(&surface.text[at..span.start]);
        output.push_str(&replacement);
        at = span.end;
    }
    output.push_str(&surface.text[at..whole.end]);
    output
}

fn statement(surface: &Surface<'_>, node: &Cst) -> Option<String> {
    let mut patches = Vec::new();
    let bodies = kids(node, Rule::Statements);
    match node.rule {
        Rule::Update | Rule::ArrayUpdate => {
            let operator = kids(node, Rule::UpdateOperator).first().copied()?;
            let inverse = match surface.slice(operator) {
                "+=" => "-=",
                "-=" => "+=",
                "rotl=" => "rotr=",
                "rotr=" => "rotl=",
                "^=" => "^=",
                _ => return None,
            };
            patches.push((surface.span(operator), inverse.into()));
        }
        Rule::CallStatement | Rule::UncallStatement => {
            let word = &surface.tokens[node.start];
            let inverse = match word.text.as_str() {
                "cant" => "recant",
                "recant" => "cant",
                "call" => "uncall",
                "uncall" => "call",
                _ => return None,
            };
            patches.push((word.span, inverse.into()));
        }
        Rule::RetagStatement => {
            let [from, to] = kids(node, Rule::VariantTag)[..] else {
                return None;
            };
            exchange(surface, from, to, &mut patches);
        }
        Rule::Swap
        | Rule::IndexedSwap
        | Rule::MemoryExchange
        | Rule::MemoryXor
        | Rule::ArrayExchange
        | Rule::ArrayXor
        | Rule::SkipStatement
        | Rule::AssertStatement => {}
        Rule::IfStatement => {
            if let [entry, exit] = kids(node, Rule::Expression)[..] {
                exchange(surface, entry, exit, &mut patches);
            }
            blocks(surface, &bodies, &mut patches)?;
        }
        Rule::ModernIfLet => blocks(surface, &bodies, &mut patches)?,
        Rule::LoopStatement => {
            if !kids(node, Rule::LoopClause).is_empty() {
                return None;
            }
            let [entry, exit] = kids(node, Rule::Expression)[..] else {
                return None;
            };
            exchange(surface, entry, exit, &mut patches);
            blocks(surface, &bodies, &mut patches)?;
        }
        Rule::LocalStatement => {
            let values: Vec<_> = node
                .kids
                .iter()
                .filter(|kid| matches!(kid.rule, Rule::Expression | Rule::ConstArrayValue))
                .collect();
            match values[..] {
                [] => {}
                [init, exit] => exchange(surface, init, exit, &mut patches),
                _ => return None,
            }
            blocks(surface, &bodies, &mut patches)?;
        }
        Rule::WithStatement => {
            let [_, body] = bodies[..] else {
                return None;
            };
            blocks(surface, &[body], &mut patches)?;
        }
        Rule::ForStatement => {
            range(surface, node, &mut patches)?;
            blocks(surface, &bodies, &mut patches)?;
        }
        Rule::MatchStatement => {
            for arm in kids(node, Rule::MatchArm) {
                blocks(surface, &kids(arm, Rule::Statements), &mut patches)?;
            }
        }
        _ => return None,
    }
    Some(render(surface, node, patches))
}

fn range(surface: &Surface<'_>, node: &Cst, patches: &mut Vec<Patch>) -> Option<()> {
    let [low, high] = kids(node, Rule::Expression)[..] else {
        return None;
    };
    let bounds = Span::new(surface.span(low).start, surface.span(high).end);
    let text = &surface.text[bounds.start..bounds.end];
    let Some(modifiers) = kids(node, Rule::RangeModifiers).first().copied() else {
        patches.push((bounds, format!("({text}).rev()")));
        return Some(());
    };
    let reverse = kids(modifiers, Rule::ReverseRange).first().copied();
    let step = kids(modifiers, Rule::StepBy).first().copied();
    match (reverse, step) {
        (Some(_), None) => {
            let open = kids(node, Rule::LeftParenthesis).first().copied()?;
            patches.push((
                Span::new(surface.span(open).start, surface.span(modifiers).end),
                text.into(),
            ));
        }
        (Some(reverse), Some(step)) if step.start < reverse.start => {
            patches.push((surface.span(reverse), String::new()));
        }
        (None, Some(_)) => {
            patches.push((Span::point(surface.span(modifiers).end), ".rev()".into()));
        }
        _ => return None,
    }
    Some(())
}
