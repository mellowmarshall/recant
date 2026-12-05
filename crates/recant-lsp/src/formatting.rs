use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use recant_ast::span::Span;

pub(crate) fn valid_options(params: &Json) -> bool {
    let Some(Json::Object(options)) = params.get("options") else {
        return false;
    };
    options
        .get("tabSize")
        .and_then(Json::integer::<u32>)
        .is_some_and(|size| size > 0)
        && matches!(options.get("insertSpaces"), Some(Json::Bool(_)))
        && [
            "trimTrailingWhitespace",
            "insertFinalNewline",
            "trimFinalNewlines",
        ]
        .iter()
        .all(|name| {
            options
                .get(*name)
                .is_none_or(|v| matches!(v, Json::Bool(_)))
        })
}

pub(crate) fn format(doc: &Analysis) -> Json {
    let text = &doc.graph.files[0].text;
    let edits = recant_fmt::format_str(text)
        .ok()
        .filter(|formatted| formatted != text)
        .map(|formatted| {
            object([
                ("range", doc.lines[0].range(text, Span::new(0, text.len()))),
                ("newText", string(formatted)),
            ])
        })
        .into_iter()
        .collect();
    Json::Array(edits)
}
