use super::render::Item;
use crate::sarif::{normalize_uri, render_document};
use recant_syntax::render::string;
use std::collections::BTreeSet;

pub(super) fn render(items: &[Item]) -> String {
    let rules: Vec<_> = items.iter().map(|item| item.finding.rule).collect::<BTreeSet<_>>()
        .into_iter().map(|rule| {
            let (id, name, law) = rule.fields();
            format!(
                "{{\"id\":{},\"name\":{},\"shortDescription\":{{\"text\":{}}},\"defaultConfiguration\":{{\"level\":\"warning\"}},\"properties\":{{\"law\":{}}}}}",
                string(id), string(name), string(name), string(law)
            )
        }).collect();
    let results: Vec<_> = items.iter().map(result).collect();
    render_document(&rules, &results)
}

fn result(item: &Item) -> String {
    let (id, _, law) = item.finding.rule.fields();
    format!(
        "{{\"ruleId\":{},\"level\":\"warning\",\"message\":{{\"text\":{}}},\"locations\":[{{\"physicalLocation\":{{\"artifactLocation\":{{\"uri\":{}}},\"region\":{{\"startLine\":{},\"startColumn\":{},\"endLine\":{},\"endColumn\":{}}}}}}}],\"properties\":{{\"law\":{},\"fixable\":{},\"fixed\":{},\"suggestion\":{}}}}}",
        string(id),
        string(&item.finding.message),
        string(&normalize_uri(&item.file)),
        item.start.line,
        item.start.col,
        item.end.line,
        item.end.col,
        string(law),
        item.finding.edit.is_some(),
        item.fixed,
        string(&item.finding.suggestion)
    )
}
