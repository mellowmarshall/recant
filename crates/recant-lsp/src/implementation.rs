use crate::analysis::{Analysis, Resolved};
use crate::json::{Json, object, string};
use crate::symbols::{self, Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::lexer::Kind;
use std::collections::BTreeMap;

pub(crate) fn find(doc: &Analysis, offset: usize, analyses: &BTreeMap<String, Analysis>) -> Json {
    let Some(target) =
        crate::type_definition::target(doc, offset).and_then(|hit| canonical_type(doc, hit))
    else {
        return Json::Array(Vec::new());
    };
    let target_key = doc.graph.files[target.file].canonical_uri.as_str();
    let target_selection = target.symbol.selection;
    let mut found = BTreeMap::new();
    let others = analyses.values().filter(|a| !std::ptr::eq(*a, doc));
    for analysis in std::iter::once(doc).chain(others) {
        for (file, source) in analysis.graph.files.iter().enumerate() {
            let source_key = source.canonical_uri.as_str();
            for symbol in &analysis.indexes[file] {
                if symbol.class != Class::Impl {
                    continue;
                }
                let Some((owner, header)) = impl_target(analysis, file, symbol) else {
                    continue;
                };
                if owner.symbol.selection != target_selection
                    || analysis.graph.files[owner.file].canonical_uri != target_key
                {
                    continue;
                }
                found
                    .entry((source_key.to_owned(), header.start))
                    .or_insert_with(|| {
                        (
                            source.uri.clone(),
                            header.start,
                            object([
                                ("uri", string(&source.uri)),
                                ("range", analysis.lines[file].range(&source.text, header)),
                            ]),
                        )
                    });
            }
        }
    }
    let mut locations: Vec<_> = found.into_values().collect();
    locations.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    Json::Array(
        locations
            .into_iter()
            .map(|(_, _, location)| location)
            .collect(),
    )
}

#[doc = "The struct or enum a type symbol names, following type aliases to their target."]
fn canonical_type<'a>(analysis: &'a Analysis, hit: Resolved<'a>) -> Option<Resolved<'a>> {
    let resolved = if hit.symbol.class == Class::TypeAlias {
        analysis
            .resolve_record(
                hit.file,
                hit.symbol.selection.start,
                &hit.symbol.name,
                false,
            )?
            .0
    } else {
        hit
    };
    matches!(resolved.symbol.class, Class::Struct | Class::Enum).then_some(resolved)
}

#[doc = "The type an `impl` block extends and the span of the type name in its header, which is the last segment of a qualified `alias::Type` path."]
fn impl_target<'a>(
    analysis: &'a Analysis,
    file: usize,
    symbol: &Symbol,
) -> Option<(Resolved<'a>, Span)> {
    let tokens = &analysis.graph.files[file].tokens;
    let mut index = symbols::token_at(tokens, symbol.selection.start)?;
    while tokens.get(index + 1).is_some_and(|t| t.text == "::")
        && tokens
            .get(index + 2)
            .is_some_and(|t| t.kind == Kind::Identifier)
    {
        index += 2;
    }
    let owner = canonical_type(analysis, analysis.resolve(file, index)?)?;
    Some((owner, tokens[index].span))
}
