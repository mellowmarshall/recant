#![doc = "LSP 3.17 `textDocument/onTypeFormatting` support for `}`, `;`, and newline."]

use crate::analysis::Analysis;
use crate::formatting;
use crate::handlers::{Fault, INVALID_PARAMS};
use crate::json::{Json, object, string};
use crate::range_format;
use crate::utf16::Position;
use recant_syntax::lexer::Kind;

#[doc = "The `documentOnTypeFormattingProvider` server capability object."]
pub(crate) fn capability() -> Json {
    object([
        ("firstTriggerCharacter", string("}")),
        (
            "moreTriggerCharacter",
            Json::Array(vec![string(";"), string("\n")]),
        ),
    ])
}

#[doc = "Serve a `textDocument/onTypeFormatting` request for an open or unopened document."]
pub(crate) fn handle(doc: Option<&Analysis>, params: &Json) -> Result<Json, Fault> {
    if !formatting::valid_options(params) {
        return Err(INVALID_PARAMS);
    }
    let position = params
        .get("position")
        .and_then(Position::read)
        .ok_or(INVALID_PARAMS)?;
    let ch = params.get("ch").and_then(Json::str).ok_or(INVALID_PARAMS)?;
    let Some(doc) = doc else {
        return Ok(Json::Array(Vec::new()));
    };
    let text = &doc.graph.files[0].text;
    let offset = doc.lines[0].offset(text, position).ok_or(INVALID_PARAMS)?;
    if doc.lines[0].position(text, offset) != position {
        return Err(INVALID_PARAMS);
    }
    let Some((start_line, end_line)) = target_lines(doc, position, offset, ch) else {
        return Ok(Json::Array(Vec::new()));
    };
    let start = Position {
        line: start_line,
        character: 0,
    };
    let end = Position {
        line: end_line,
        character: 1,
    };
    Ok(range_format::format(doc, start, end))
}

fn target_lines(
    doc: &Analysis,
    position: Position,
    offset: usize,
    ch: &str,
) -> Option<(usize, usize)> {
    match ch {
        ";" => terminal_at(doc, offset, ";").map(|_| (position.line, position.line)),
        "\n" => Some((position.line.saturating_sub(1), position.line)),
        "}" => enclosing_brace_start(doc, offset).map(|open| (open, position.line)),
        _ => None,
    }
}

fn terminal_at(doc: &Analysis, offset: usize, symbol: &str) -> Option<usize> {
    let text = &doc.graph.files[0].text;
    let mut trimmed = offset;
    while trimmed > 0 && matches!(text.as_bytes()[trimmed - 1], b' ' | b'\t') {
        trimmed -= 1;
    }
    doc.graph.files[0].tokens.iter().rposition(|t| {
        t.kind == Kind::Terminal
            && t.text == symbol
            && (t.span.end == trimmed || t.span.start == offset)
    })
}

fn enclosing_brace_start(doc: &Analysis, offset: usize) -> Option<usize> {
    let text = &doc.graph.files[0].text;
    let tokens = &doc.graph.files[0].tokens;
    let close = terminal_at(doc, offset, "}")?;
    let mut depth = 0usize;
    for token in tokens[..=close].iter().rev() {
        if token.kind != Kind::Terminal {
            continue;
        }
        if token.text == "}" {
            depth += 1;
        } else if token.text == "{" {
            depth -= 1;
            if depth == 0 {
                return Some(doc.lines[0].position(text, token.span.start).line);
            }
        }
    }
    None
}
