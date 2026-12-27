use crate::analysis::{Analysis, Resolved};
use crate::imports::path_key;
use crate::json::{Json, object, string};
use crate::spatial_nav;
use crate::utf16::{file_path, file_uri};
use recant_ast::span::Span;
use std::collections::BTreeMap;

pub(crate) struct Occurrence {
    pub(crate) uri: String,
    pub(crate) span: Span,
    pub(crate) range: Json,
    pub(crate) shorthand: Option<(String, bool)>,
    pub(crate) edit_range: Json,
}

pub(crate) fn key(uri: &str) -> String {
    file_path(uri).map_or_else(|| uri.into(), |path| file_uri(&path_key(&path)))
}

pub(crate) fn collect(
    doc: &Analysis,
    target: &Resolved<'_>,
    analyses: &BTreeMap<String, Analysis>,
    declaration: bool,
) -> Vec<Occurrence> {
    let target_key = doc.graph.files[target.file].canonical_uri.as_str();
    let mut occurrences = BTreeMap::new();
    let others = analyses.values().filter(|a| !std::ptr::eq(*a, doc));
    for analysis in std::iter::once(doc).chain(others) {
        for (file, source) in analysis.graph.files.iter().enumerate() {
            let source_key = source.canonical_uri.as_str();
            for (index, token) in source.tokens.iter().enumerate() {
                if token.text != target.symbol.name
                    || matches!(token.text.as_str(), "self" | "Self")
                {
                    continue;
                }
                let is_declaration =
                    source_key == target_key && token.span == target.symbol.selection;
                if is_declaration && !declaration {
                    continue;
                }
                let shorthand = analysis.const_pattern_field(file, index, true).or_else(|| {
                    analysis
                        .const_record_field(file, index)
                        .filter(|(_, shorthand)| *shorthand)
                        .map(|(hit, _)| (hit, token.span, false))
                });
                let hit = if target.symbol.record_field() {
                    shorthand
                        .as_ref()
                        .map(|(hit, _, _)| Resolved {
                            file: hit.file,
                            symbol: hit.symbol,
                            secret: hit.secret,
                        })
                        .or_else(|| analysis.resolve(file, index))
                } else {
                    analysis.resolve(file, index)
                };
                let Some(hit) = hit else {
                    continue;
                };
                if hit.symbol.selection != target.symbol.selection
                    || analysis.graph.files[hit.file].canonical_uri != target_key
                {
                    continue;
                }
                occurrences
                    .entry((source_key.to_owned(), token.span.start))
                    .or_insert_with(|| Occurrence {
                        uri: source.uri.clone(),
                        span: token.span,
                        range: analysis.lines[file].range(&source.text, token.span),
                        shorthand: shorthand
                            .as_ref()
                            .map(|(_, _, mutable)| (token.text.clone(), *mutable)),
                        edit_range: analysis.lines[file].range(
                            &source.text,
                            shorthand.as_ref().map_or(token.span, |(_, span, _)| *span),
                        ),
                    });
            }
        }
    }
    let mut occurrences: Vec<_> = occurrences.into_values().collect();
    occurrences.sort_by(|a, b| (&a.uri, a.span.start).cmp(&(&b.uri, b.span.start)));
    occurrences
}

pub(crate) fn find(
    doc: &Analysis,
    offset: usize,
    analyses: &BTreeMap<String, Analysis>,
    declaration: bool,
) -> Json {
    let Some((_, target)) = spatial_nav::target(doc, offset) else {
        return Json::Array(Vec::new());
    };
    if let Some(sites) = spatial_nav::spans(doc, &target, declaration) {
        let source = &doc.graph.files[0];
        return Json::Array(
            sites
                .into_iter()
                .map(|span| {
                    object([
                        ("uri", string(&source.uri)),
                        ("range", doc.lines[0].range(&source.text, span)),
                    ])
                })
                .collect(),
        );
    }
    Json::Array(
        collect(doc, &target, analyses, declaration)
            .into_iter()
            .map(|hit| object([("uri", string(hit.uri)), ("range", hit.range)]))
            .collect(),
    )
}
