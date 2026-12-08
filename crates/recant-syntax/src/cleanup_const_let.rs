use crate::cleanup::{Cleanup, Rewrite, Source, children};
use crate::engine::Cst;
use crate::grammar::Rule;

pub(crate) fn scan(source: &Source<'_>, tree: &Cst, out: &mut Vec<Rewrite>) {
    let mut nodes = vec![tree];
    while let Some(node) = nodes.pop() {
        if node.rule == Rule::ConstBlock {
            block(source, node, out);
        }
        nodes.extend(&node.kids);
    }
}

fn block(source: &Source<'_>, node: &Cst, out: &mut Vec<Rewrite>) {
    for binding in children(node, Rule::ConstStatement).flat_map(|s| children(s, Rule::ConstLet)) {
        let mut patterns: Vec<_> = children(binding, Rule::ConstBindingPattern).collect();
        while let Some(pattern) = patterns.pop() {
            patterns.extend(&pattern.kids);
            let Some(name) = children(pattern, Rule::Identifier).next() else {
                continue;
            };
            let text = source.tokens[name.start].text.as_str();
            if pattern.rule == Rule::ConstNamePattern
                && !text.starts_with('_')
                && !named(source, text, binding.end, node.end)
            {
                out.push(Rewrite {
                    cleanup: Cleanup::UnusedConstLet,
                    span: source.span(pattern),
                    edit: None,
                });
            }
        }
    }
}

fn named(source: &Source<'_>, name: &str, from: usize, to: usize) -> bool {
    (from..to).any(|at| {
        source.tokens[at].text == name
            && !matches!(source.tokens[at - 1].text.as_str(), "." | "::")
            && source
                .tokens
                .get(at + 1)
                .is_none_or(|next| next.text != ":")
    })
}
