use crate::analysis::Analysis;
use crate::call_hierarchy::{self, callable};
use crate::json::{Json, object, string};
use crate::symbols::Class;
use std::collections::BTreeMap;

pub(crate) fn find(doc: &Analysis, analyses: &BTreeMap<String, Analysis>) -> Json {
    let edges = call_hierarchy::edges(analyses);
    let source = &doc.graph.files[0];
    let mut lenses = Vec::new();
    for symbol in doc.indexes[0].iter().filter(|s| callable(s)) {
        let count = call_hierarchy::callers(&edges, &call_hierarchy::identity(doc, 0, symbol));
        let callers = format!("{count} callers");
        let (title, data) = if symbol.class == Class::ConstFunction {
            (format!("const fn · compile-time · {callers}"), None)
        } else {
            let name = symbol.owner.as_ref().map_or_else(
                || symbol.name.clone(),
                |owner| format!("{owner}::{}", symbol.name),
            );
            let title = doc
                .energy
                .as_ref()
                .and_then(|energy| {
                    energy
                        .lens(&name)
                        .or_else(|| energy.unbounded_lens_title(&name))
                })
                .map_or_else(|| callers.clone(), |energy| format!("{energy} · {callers}"));
            let data = doc
                .energy
                .as_ref()
                .and_then(|energy| energy.lens_data(&name));
            (title, data)
        };
        lenses.push((symbol.selection, title, data));
    }
    crate::spatial_lens::collect(doc, |selection, title, data| {
        lenses.push((selection, title, Some(data)));
    });
    lenses.sort_by_key(|(selection, _, _)| selection.start);
    Json::Array(
        lenses
            .into_iter()
            .map(|(selection, title, data)| {
                let mut fields = BTreeMap::new();
                fields.insert("range".into(), doc.lines[0].range(&source.text, selection));
                fields.insert(
                    "command".into(),
                    object([("title", string(title)), ("command", string(""))]),
                );
                if let Some(data) = data {
                    fields.insert("data".into(), data);
                }
                Json::Object(fields)
            })
            .collect(),
    )
}
