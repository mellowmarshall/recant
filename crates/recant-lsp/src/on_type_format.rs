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
    let uri = params
        .get("textDocument")
        .and_then(|d| d.get("uri"))
        .and_then(Json::str)
        .ok_or(INVALID_PARAMS)?;
    if !valid_uri(uri) {
        return Err(INVALID_PARAMS);
    }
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

fn valid_uri(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once(':') else {
        return false;
    };
    if scheme.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return false;
    }
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b.is_ascii_control() {
            return false;
        }
        if b == b'%' {
            if !bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                || !bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
            {
                return false;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    true
}

fn target_lines(
    doc: &Analysis,
    position: Position,
    offset: usize,
    ch: &str,
) -> Option<(usize, usize)> {
    match ch {
        ";" => semicolon_at(doc, position.line, offset).then_some((position.line, position.line)),
        "\n" => Some((position.line.saturating_sub(1), position.line)),
        "}" => enclosing_brace_start(doc, position.line, offset).map(|open| (open, position.line)),
        _ => None,
    }
}

fn semicolon_at(doc: &Analysis, line: usize, offset: usize) -> bool {
    if terminal_at(doc, offset, ";").is_some() {
        return true;
    }
    let text = &doc.graph.files[0].text;
    let tokens = &doc.graph.files[0].tokens;
    let Some(semi) = tokens.iter().rposition(|t| {
        t.kind == Kind::Terminal
            && t.text == ";"
            && t.span.end <= offset
            && doc.lines[0].position(text, t.span.start).line == line
    }) else {
        return false;
    };
    let tail = &text[tokens[semi].span.end..offset];
    tail.bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'}' | b')' | b']'))
}

fn terminal_at(doc: &Analysis, offset: usize, symbol: &str) -> Option<usize> {
    let text = &doc.graph.files[0].text;
    let mut trimmed = offset;
    while trimmed > 0 && matches!(text.as_bytes()[trimmed - 1], b' ' | b'\t') {
        trimmed -= 1;
    }
    let tokens = &doc.graph.files[0].tokens;
    tokens
        .iter()
        .rposition(|t| t.kind == Kind::Terminal && t.text == symbol && t.span.end == trimmed)
        .or_else(|| {
            tokens.iter().rposition(|t| {
                t.kind == Kind::Terminal && t.text == symbol && t.span.start == offset
            })
        })
}

fn enclosing_brace_start(doc: &Analysis, close_line: usize, offset: usize) -> Option<usize> {
    let text = &doc.graph.files[0].text;
    let tokens = &doc.graph.files[0].tokens;
    let close = terminal_at(doc, offset, "}")?;
    let mut depth = 0usize;
    let mut open_idx = None;
    for (idx, token) in tokens[..=close].iter().enumerate().rev() {
        if token.kind != Kind::Terminal {
            continue;
        }
        if token.text == "}" {
            depth += 1;
        } else if token.text == "{" {
            depth -= 1;
            if depth == 0 {
                open_idx = Some(idx);
                break;
            }
        }
    }
    let open = open_idx?;
    let open_line = doc.lines[0].position(text, tokens[open].span.start).line;
    if shares_line_with_sibling(doc, open, close, open_line, close_line) {
        return None;
    }
    Some(open_line)
}

fn shares_line_with_sibling(
    doc: &Analysis,
    open: usize,
    close: usize,
    open_line: usize,
    close_line: usize,
) -> bool {
    let text = &doc.graph.files[0].text;
    let tokens = &doc.graph.files[0].tokens;
    let after = tokens[close + 1..]
        .iter()
        .take_while(|t| doc.lines[0].position(text, t.span.start).line == close_line);
    if after.clone().any(|t| {
        matches!(
            t.text.as_str(),
            "fn" | "procedure" | "struct" | "enum" | "impl" | "const" | "import"
        )
    }) {
        return true;
    }
    let before: Vec<_> = tokens[..open]
        .iter()
        .enumerate()
        .rev()
        .take_while(|(_, t)| doc.lines[0].position(text, t.span.start).line == open_line)
        .collect();
    for (idx, token) in before {
        if token.kind != Kind::Terminal {
            continue;
        }
        if token.text == ";" {
            return true;
        }
        if token.text == "}" && tokens.get(idx + 1).map(|t| t.text.as_str()) != Some("else") {
            return true;
        }
    }
    false
}
