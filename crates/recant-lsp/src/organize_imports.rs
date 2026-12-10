use crate::analysis::Analysis;
use crate::cleanup_actions::{Edit, valid};
use crate::json::{Json, object, string};
use recant_ast::span::Span;

pub(crate) fn action(doc: &Analysis, params: &Json) -> Option<Json> {
    let allowed = params
        .get("context")
        .and_then(|c| c.get("only"))
        .and_then(Json::array)
        .is_none_or(|only| {
            only.is_empty()
                || only
                    .iter()
                    .any(|k| matches!(k.str(), Some("" | "source" | "source.organizeImports")))
        });
    if !allowed {
        return None;
    }
    let source = &doc.graph.files[0];
    let imports = &source.imports;
    if imports.len() < 2 {
        return None;
    }
    let mut spans = Vec::new();
    for import in imports {
        let literal = source.tokens.iter().position(|t| t.span == import.span)?;
        let start = literal.checked_sub(1)?;
        if !source.tokens.get(start).is_some_and(|t| t.text == "import") {
            return None;
        }
        let mut end = literal + 1;
        if import.alias.is_some()
            && source.tokens.get(end).is_some_and(|t| t.text == "as")
            && end + 2 <= source.tokens.len()
        {
            end += 2;
        }
        if source.tokens.get(end).is_some_and(|t| t.text == ";") {
            end += 1;
        }
        spans.push((start, end));
    }
    let span = Span::new(
        source.tokens.get(spans.first()?.0)?.span.start,
        source.tokens.get(spans.last()?.1.checked_sub(1)?)?.span.end,
    );
    let line_end = source.text[span.end..]
        .find('\n')
        .map_or(source.text.len(), |n| span.end + n);
    if !source.text[span.end..line_end]
        .chars()
        .all(char::is_whitespace)
    {
        return None;
    }
    let mut previous = span.start;
    let mut entries = Vec::new();
    for (import, (start, end)) in imports.iter().zip(spans) {
        let tokens = source.tokens.get(start..end)?;
        let start = tokens.first()?.span.start;
        let end = tokens.last()?.span.end;
        if !source.text[previous..start]
            .chars()
            .all(char::is_whitespace)
        {
            return None;
        }
        for pair in tokens.windows(2) {
            if !source.text[pair[0].span.end..pair[1].span.start]
                .chars()
                .all(char::is_whitespace)
            {
                return None;
            }
        }
        entries.push((import, &source.text[start..end]));
        previous = end;
    }
    entries.sort_by_key(|(import, _)| {
        (
            !import.path.starts_with("std/"),
            import.path.as_str(),
            import.alias.as_deref(),
        )
    });
    entries.dedup_by_key(|(import, _)| (import.path.as_str(), import.alias.as_deref()));
    let replacement = entries
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    if source.text[span.start..span.end] == replacement {
        return None;
    }
    let edit = Edit {
        span,
        replacement,
        title: "Organize imports",
    };
    if !valid(doc, &edit) {
        return None;
    }
    Some(object([
        ("title", string(edit.title)),
        ("kind", string("source.organizeImports")),
        (
            "edit",
            object([(
                "changes",
                object([(
                    &source.uri,
                    Json::Array(vec![object([
                        ("range", doc.lines[0].range(&source.text, span)),
                        ("newText", string(edit.replacement)),
                    ])]),
                )]),
            )]),
        ),
    ]))
}
