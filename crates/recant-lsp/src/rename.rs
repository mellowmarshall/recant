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
            "edition" | "impl" | "len" | "retag" | "self" | "Self" | "m" | "as" | "pub" | "use"
        )
}

fn target(doc: &Analysis, offset: usize) -> Option<(&Token, Resolved<'_>)> {
    let source = &doc.graph.files[0];
    let index = symbols::token_at(&source.tokens, offset)?;
    let token = &source.tokens[index];
    if token.kind != Kind::Identifier || !identifier(&token.text) {
        return None;
    }
    let hit = doc.resolve(0, index)?;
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
    if symbol.class == Class::Procedure {
        return None;
    }
    symbols
        .iter()
        .filter(|other| {
            other.class == Class::Procedure && symbols::contains(other.span, symbol.selection.start)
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
        _ => false,
    }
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
    let symbols = &doc.indexes[hit.file];
    if symbols.iter().any(|other| {
        other.selection != hit.symbol.selection
            && other.name == name
            && collides(hit.symbol, other, symbols)
    }) {
        return None;
    }
    let mut changes: BTreeMap<String, Vec<Json>> = BTreeMap::new();
    for occurrence in references::collect(doc, &hit, analyses, true) {
        changes.entry(occurrence.uri).or_default().push(object([
            ("range", occurrence.range),
            ("newText", string(name)),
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
