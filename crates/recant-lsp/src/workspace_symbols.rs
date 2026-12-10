use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::symbols::Class;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn find(analyses: &BTreeMap<String, Analysis>, query: &str) -> Json {
    let query = query.to_lowercase();
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for doc in analyses.values() {
        for (file, symbols) in doc.indexes.iter().enumerate() {
            let source = &doc.graph.files[file];
            for symbol in symbols {
                let member = symbol.owner.is_some()
                    && matches!(
                        symbol.class,
                        Class::Procedure | Class::ConstFunction | Class::Const | Class::Variant
                    );
                if !(symbol.top_level() || member)
                    || symbol.class == Class::Impl
                    || symbol.name.starts_with('$')
                    || !(symbol.name.to_lowercase().contains(&query)
                        || symbol.owner.as_ref().is_some_and(|owner| {
                            format!("{owner}::{}", symbol.name)
                                .to_lowercase()
                                .contains(&query)
                        }))
                    || !seen.insert((
                        source.uri.clone(),
                        symbol.selection.start,
                        symbol.selection.end,
                        symbol.name.clone(),
                    ))
                {
                    continue;
                }
                let mut item = object([
                    ("name", string(&symbol.name)),
                    ("kind", number(symbol.class.outline())),
                    (
                        "location",
                        object([
                            ("uri", string(&source.uri)),
                            (
                                "range",
                                doc.lines[file].range(&source.text, symbol.selection),
                            ),
                        ]),
                    ),
                ]);
                if let Some(owner) = &symbol.owner
                    && let Json::Object(fields) = &mut item
                {
                    fields.insert("containerName".into(), string(owner));
                }
                result.push(item);
            }
        }
    }
    Json::Array(result)
}
