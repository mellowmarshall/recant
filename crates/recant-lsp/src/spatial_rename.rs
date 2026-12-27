use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use crate::symbols::{Class, Symbol};
use recant_ast::span::Span;

fn shared_qualifier(doc: &Analysis, name: &str) -> bool {
    doc.graph.files[0]
        .imports
        .iter()
        .any(|import| import.alias.as_deref() == Some(name))
        || doc
            .index
            .by_name(0, name)
            .iter()
            .any(|&index| doc.indexes[0][index].class == Class::TypeParam)
        || doc
            .named_matching(0, 0, name, |symbol| {
                matches!(
                    symbol.class,
                    Class::Struct | Class::Enum | Class::Trait | Class::TypeAlias
                )
            })
            .is_some()
}

pub(crate) fn unambiguous(doc: &Analysis, symbol: &Symbol) -> bool {
    if symbol.class == Class::Region && shared_qualifier(doc, &symbol.name) {
        return false;
    }
    doc.index
        .by_name(0, &symbol.name)
        .iter()
        .map(|&index| &doc.indexes[0][index])
        .all(|other| other.class != symbol.class || other.selection == symbol.selection)
}

fn conflicts(doc: &Analysis, symbol: &Symbol, name: &str) -> bool {
    doc.named_matching(0, symbol.selection.start, name, Symbol::top_level)
        .is_some()
        || (symbol.class == Class::Region && shared_qualifier(doc, name))
}

pub(crate) fn edits(doc: &Analysis, symbol: &Symbol, name: &str, sites: Vec<Span>) -> Option<Json> {
    let source = &doc.graph.files[0];
    if matches!(name, "unsend" | "unrecv" | "_")
        || conflicts(doc, symbol, name)
        || sites.windows(2).any(|pair| pair[0].end > pair[1].start)
        || sites
            .iter()
            .any(|s| source.text.get(s.start..s.end) != Some(symbol.name.as_str()))
    {
        return None;
    }
    let edits = sites
        .into_iter()
        .map(|span| {
            object([
                ("range", doc.lines[0].range(&source.text, span)),
                ("newText", string(name)),
            ])
        })
        .collect();
    Some(object([(
        "changes",
        object([(&source.uri, Json::Array(edits))]),
    )]))
}
