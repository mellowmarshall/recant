use crate::analysis::Analysis;
use crate::json::{Json, number, object};
use crate::{references, symbols, syntax_nodes};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use std::collections::BTreeSet;

pub(crate) fn find(doc: &Analysis, offset: usize) -> Json {
    let source = &doc.graph.files[0];
    let Some(target) = symbols::token_at(&source.tokens, offset).and_then(|i| doc.resolve(0, i))
    else {
        return Json::Array(Vec::new());
    };
    let target_key = references::key(&doc.graph.files[target.file].uri);
    let mut writes = BTreeSet::new();
    if let Some(tree) = syntax_nodes::tree(source) {
        syntax_nodes::walk(&tree, &mut |node| write_targets(node, &mut writes));
    }
    let mut seen = BTreeSet::new();
    Json::Array(
        source
            .tokens
            .iter()
            .enumerate()
            .filter_map(|(index, token)| {
                if matches!(token.text.as_str(), "self" | "Self") && target.symbol.name != "self" {
                    return None;
                }
                let hit = doc.resolve(0, index)?;
                if hit.symbol.selection != target.symbol.selection
                    || references::key(&doc.graph.files[hit.file].uri) != target_key
                    || !seen.insert((token.span.start, token.span.end))
                {
                    return None;
                }
                let declaration = hit.file == 0 && hit.symbol.selection == token.span;
                Some(object([
                    ("range", doc.lines[0].range(&source.text, token.span)),
                    (
                        "kind",
                        number(if declaration || writes.contains(&index) {
                            3
                        } else {
                            2
                        }),
                    ),
                ]))
            })
            .collect(),
    )
}

fn write_targets(node: &Cst, writes: &mut BTreeSet<usize>) {
    use Rule::*;
    let count = match node.rule {
        Swap | IndexedSwap | ArrayExchange => 2,
        Update | ArrayUpdate | ArrayXor | MemoryExchange | RetagStatement | InExchStatement
        | BurnStatement | ParkStatement | WakeStatement => 1,
        Argument if node.kids.iter().any(|k| k.rule == MutableQualifier) => 1,
        _ => 0,
    };
    for place in node
        .kids
        .iter()
        .filter(|n| matches!(n.rule, Place | ArrayElement))
        .take(count)
    {
        mark_place(place, writes);
    }
}

fn mark_place(node: &Cst, writes: &mut BTreeSet<usize>) {
    if node.rule == Rule::Identifier {
        writes.insert(node.end - 1);
    }
    if node.rule == Rule::QualifiedName {
        if let Some(last) = node.kids.last() {
            mark_place(last, writes);
        }
        return;
    }
    for child in &node.kids {
        if matches!(
            child.rule,
            Rule::Place | Rule::ArrayElement | Rule::Identifier | Rule::QualifiedName
        ) {
            mark_place(child, writes);
        }
    }
}
