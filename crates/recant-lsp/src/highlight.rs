use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, number, object};
use crate::symbols::Class;
use crate::{references, symbols, syntax_nodes};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use std::collections::BTreeSet;

pub(crate) fn find(doc: &Analysis, offset: usize) -> Json {
    let source = &doc.graph.files[0];
    let (mut writes, mut bases) = (BTreeSet::new(), BTreeSet::new());
    if let Some(tree) = syntax_nodes::tree(source) {
        syntax_nodes::walk(&tree, &mut |node| {
            write_targets(node, &mut writes);
            receiver_targets(doc, node, &mut writes, &mut bases);
        });
    }
    let resolve = |index: usize| {
        doc.resolve(0, index).or_else(|| {
            let token = bases.contains(&index).then(|| &source.tokens[index])?;
            doc.named(0, token.span.start, &token.text, None)
        })
    };
    let Some(target) = symbols::token_at(&source.tokens, offset).and_then(resolve) else {
        return Json::Array(Vec::new());
    };
    let target_key = references::key(&doc.graph.files[target.file].uri);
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
                let hit = resolve(index)?;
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
        Update | ArrayUpdate | ArrayXor | MemoryExchange | MemoryXor | ConstAssignment
        | RetagStatement | InExchStatement | BurnStatement | ParkStatement | WakeStatement => 1,
        Argument if node.kids.iter().any(|k| k.rule == MutableQualifier) => 1,
        _ => 0,
    };
    for place in node
        .kids
        .iter()
        .filter(|n| matches!(n.rule, Place | ArrayElement | ConstReceiver))
        .take(count)
    {
        mark_place(place, writes);
    }
}

#[doc = "Marks the receiver of a `cant`/`recant` method call as written when the method takes `&mut self`, and records the base token of an indexed receiver, which the resolver would otherwise look up as a procedure name."]
fn receiver_targets(
    doc: &Analysis,
    node: &Cst,
    writes: &mut BTreeSet<usize>,
    bases: &mut BTreeSet<usize>,
) {
    if !matches!(node.rule, Rule::CallStatement | Rule::UncallStatement) {
        return;
    }
    let Some(target) = node.kids.iter().find(|n| n.rule == Rule::MethodTarget) else {
        return;
    };
    let Some(method) = target.kids.iter().rposition(|n| n.rule == Rule::Identifier) else {
        return;
    };
    let Some(index) = target.kids[method].end.checked_sub(1) else {
        return;
    };
    bases.extend(
        target
            .kids
            .first()
            .filter(|n| n.rule == Rule::Place)
            .map(|n| n.start),
    );
    if !doc
        .resolve(0, index)
        .is_some_and(|hit| mutable_receiver(doc, &hit))
    {
        return;
    }
    for part in &target.kids[..method] {
        if matches!(
            part.rule,
            Rule::Place | Rule::Identifier | Rule::QualifiedName
        ) {
            mark_place(part, writes);
        }
    }
}

#[doc = "Whether a resolved procedure declares `&mut self` as its first parameter."]
fn mutable_receiver(doc: &Analysis, hit: &Resolved<'_>) -> bool {
    if hit.symbol.class != Class::Procedure {
        return false;
    }
    let (name, end) = (hit.symbol.selection.end, hit.symbol.signature.end);
    let mut head = doc.graph.files[hit.file]
        .tokens
        .iter()
        .filter(|token| token.span.start >= name && token.span.end <= end)
        .skip_while(|token| token.text != "(")
        .skip(1)
        .map(|token| token.text.as_str());
    head.next() == Some("&") && head.next() == Some("mut") && head.next() == Some("self")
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
