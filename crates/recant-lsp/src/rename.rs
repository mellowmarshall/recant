use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, object, string};
use crate::references;
use crate::symbols::{self, Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::grammar::TERMINALS;
use recant_syntax::lexer::{Kind, Token};
use std::collections::BTreeMap;

pub(crate) fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !TERMINALS.contains(&name)
        && !symbols::scalar(name)
        && !matches!(
            name,
            "edition"
                | "impl"
                | "len"
                | "retag"
                | "self"
                | "Self"
                | "m"
                | "as"
                | "pub"
                | "use"
                | "true"
                | "false"
        )
}

fn target(doc: &Analysis, offset: usize) -> Option<(&Token, Resolved<'_>)> {
    let (token, hit) = crate::spatial_nav::target(doc, offset)?;
    if matches!(hit.symbol.class, Class::Region | Class::Channel) {
        if !crate::spatial_rename::unambiguous(doc, hit.symbol) {
            return None;
        }
    } else if token.kind != Kind::Identifier || !identifier(&token.text) {
        return None;
    }
    let spelling = doc.graph.files[hit.file]
        .text
        .get(hit.symbol.selection.start..hit.symbol.selection.end)?;
    (token.text == hit.symbol.name && spelling == hit.symbol.name).then_some((token, hit))
}

pub(crate) fn prepare(doc: &Analysis, offset: usize) -> Json {
    target(doc, offset).map_or(Json::Null, |(token, _)| {
        object([
            (
                "range",
                doc.lines[0].range(&doc.graph.files[0].text, token.span),
            ),
            ("placeholder", string(&token.text)),
        ])
    })
}

fn procedure(symbol: &Symbol, symbols: &[Symbol]) -> Option<Span> {
    if matches!(symbol.class, Class::Procedure | Class::ConstFunction) {
        return None;
    }
    symbols
        .iter()
        .filter(|other| {
            matches!(other.class, Class::Procedure | Class::ConstFunction)
                && symbols::contains(other.span, symbol.selection.start)
        })
        .min_by_key(|other| other.span.end - other.span.start)
        .map(|other| other.span)
}

fn collides(symbol: &Symbol, other: &Symbol, symbols: &[Symbol]) -> bool {
    if symbol.owner != other.owner {
        return false;
    }
    if symbol.owner.is_some() {
        return true;
    }
    match (procedure(symbol, symbols), procedure(other, symbols)) {
        (Some(a), Some(b)) => a == b,
        (None, None) => symbol.scope == other.scope,
        (Some(_), None) | (None, Some(_)) => true,
    }
}

fn captures(
    doc: &Analysis,
    target: &Resolved<'_>,
    name: &str,
    analyses: &BTreeMap<String, Analysis>,
) -> bool {
    if target.symbol.owner.is_some() {
        return false;
    }
    let target_key = doc.graph.files[target.file].canonical_uri.as_str();
    let others = analyses.values().filter(|a| !std::ptr::eq(*a, doc));
    for analysis in std::iter::once(doc).chain(others) {
        for (file, source) in analysis.graph.files.iter().enumerate() {
            for (index, token) in source.tokens.iter().enumerate() {
                if token.text != target.symbol.name
                    || matches!(token.text.as_str(), "self" | "Self")
                {
                    continue;
                }
                if index > 0 && matches!(source.tokens[index - 1].text.as_str(), "::" | ".") {
                    continue;
                }
                let Some(hit) = analysis.resolve(file, index) else {
                    continue;
                };
                if hit.symbol.selection != target.symbol.selection
                    || analysis.graph.files[hit.file].canonical_uri != target_key
                {
                    continue;
                }
                let source_key = source.canonical_uri.as_str();
                if analysis.visible(file, token.span.start).any(|other| {
                    other.symbol.name == name
                        && !(other.symbol.selection == target.symbol.selection
                            && analysis.graph.files[other.file].canonical_uri == target_key)
                }) || (source_key != target_key
                    && target.symbol.top_level()
                    && analysis.indexes[file]
                        .iter()
                        .any(|other| other.owner.is_none() && other.name == name))
                {
                    return true;
                }
            }
        }
    }
    false
}

pub(crate) fn edits(
    doc: &Analysis,
    offset: usize,
    name: &str,
    analyses: &BTreeMap<String, Analysis>,
) -> Option<Json> {
    let (_, hit) = target(doc, offset)?;
    if name == hit.symbol.name {
        return Some(empty());
    }
    if let Some(sites) = crate::spatial_nav::spans(doc, &hit, true) {
        return crate::spatial_rename::edits(doc, hit.symbol, name, sites);
    }
    let symbols = &doc.indexes[hit.file];
    if symbols.iter().any(|other| {
        other.selection != hit.symbol.selection
            && other.name == name
            && collides(hit.symbol, other, symbols)
    }) || captures(doc, &hit, name, analyses)
    {
        return None;
    }
    let mut changes: BTreeMap<String, Vec<Json>> = BTreeMap::new();
    for occurrence in references::collect(doc, &hit, analyses, true) {
        let replacement = if let Some((old, mutable)) = occurrence.shorthand {
            let qualifier = if mutable { "mut " } else { "" };
            if hit.symbol.record_field() {
                format!("{name}: {qualifier}{old}")
            } else {
                format!("{old}: {qualifier}{name}")
            }
        } else {
            name.into()
        };
        changes.entry(occurrence.uri).or_default().push(object([
            ("range", occurrence.edit_range),
            ("newText", string(replacement)),
        ]));
    }
    Some(object([(
        "changes",
        Json::Object(
            changes
                .into_iter()
                .map(|(uri, edits)| (uri, Json::Array(edits)))
                .collect(),
        ),
    )]))
}

pub(crate) fn empty() -> Json {
    object([("changes", object([]))])
}
