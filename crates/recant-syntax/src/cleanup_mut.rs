use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::engine::Cst;
use crate::grammar::Rule;
use recant_ast::span::Span;

struct Binding<'a> {
    pattern: &'a Cst,
    name: &'a str,
    scope: (usize, usize),
}

pub(crate) fn scan(source: &Source<'_>, tree: &Cst, out: &mut Vec<Rewrite>) {
    let mut nodes = vec![tree];
    while let Some(node) = nodes.pop() {
        if node.rule == Rule::ConstFunction {
            function(source, node, out);
        }
        nodes.extend(&node.kids);
    }
}

fn function(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    let Some(body) = children(node, Rule::ConstBlock).next() else {
        return;
    };
    let mut bindings = Vec::new();
    for parameter in children(node, Rule::ConstFunctionParameters)
        .flat_map(|ps| children(ps, Rule::ConstFunctionParameter))
        .flat_map(|p| children(p, Rule::ConstReceiverParameter))
    {
        if children(parameter, Rule::MutableQualifier).next().is_some() {
            bindings.push(Binding {
                pattern: parameter,
                name: "self",
                scope: (body.start, body.end),
            });
        }
    }
    for pattern in children(node, Rule::ConstFunctionParameters)
        .flat_map(|ps| children(ps, Rule::ConstFunctionParameter))
        .flat_map(|p| children(p, Rule::ConstBindingPattern))
    {
        names(source, pattern, (body.start, body.end), &mut bindings);
    }
    lets(source, body, &mut bindings);
    let mut targets = Vec::new();
    assignments(source, body, &mut targets);
    for binding in bindings {
        let (from, to) = binding.scope;
        if targets
            .iter()
            .any(|&(at, name)| from <= at && at < to && name == binding.name)
        {
            continue;
        }
        let Some(qualifier) = children(binding.pattern, Rule::MutableQualifier).next() else {
            continue;
        };
        let token = &source.tokens[qualifier.start];
        let rest = &source.src[token.span.end..];
        let gap = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        out.push(Rewrite {
            cleanup: Cleanup::UnusedConstMut,
            span: source.span(binding.pattern),
            edit: Some((
                Span::new(token.span.start, token.span.end + gap),
                String::new(),
            )),
        });
    }
}

fn lets<'a>(source: &'a Source<'_>, node: &'a Cst, bindings: &mut Vec<Binding<'a>>) {
    if node.rule == Rule::ConstBlock {
        for statement in children(node, Rule::ConstStatement) {
            for binding in children(statement, Rule::ConstLet) {
                names(source, binding, (binding.end, node.end), bindings);
            }
        }
    }
    if node.rule == Rule::ConstFor
        && let Some(body) = children(node, Rule::ConstBlock).next()
    {
        for pattern in children(node, Rule::ConstBindingPattern) {
            names(source, pattern, (body.start, body.end), bindings);
        }
    }
    for child in &node.kids {
        lets(source, child, bindings);
    }
}

fn names<'a>(
    source: &'a Source<'_>,
    root: &'a Cst,
    scope: (usize, usize),
    bindings: &mut Vec<Binding<'a>>,
) {
    let mut patterns = vec![root];
    while let Some(pattern) = patterns.pop() {
        if pattern.rule == Rule::ConstNamePattern
            && children(pattern, Rule::MutableQualifier).next().is_some()
            && let Some(name) = children(pattern, Rule::Identifier).next()
        {
            bindings.push(Binding {
                pattern,
                name: source.tokens[name.start].text.as_str(),
                scope,
            });
        }
        if pattern.rule != Rule::Expression {
            patterns.extend(&pattern.kids);
        }
    }
}

fn assignments<'a>(source: &'a Source<'_>, node: &Cst, targets: &mut Vec<(usize, &'a str)>) {
    if node.rule == Rule::ConstAssignment
        && let Some(target) = node.kids.first()
    {
        targets.push((node.start, source.tokens[target.start].text.as_str()));
    }
    for child in &node.kids {
        assignments(source, child, targets);
    }
}
