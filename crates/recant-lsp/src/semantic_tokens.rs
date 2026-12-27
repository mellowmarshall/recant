use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::symbols::{self, Class};
use crate::utf16::Position;
use recant_ast::span::Span;
use recant_syntax::lexer::Kind;

const TYPES: &[&str] = &[
    "keyword",
    "type",
    "struct",
    "enum",
    "enumMember",
    "function",
    "method",
    "variable",
    "property",
    "number",
    "string",
    "operator",
    "comment",
];
const MODIFIERS: &[&str] = &["declaration", "readonly", "secret"];

pub(crate) fn capability() -> Json {
    object([
        (
            "legend",
            object([
                (
                    "tokenTypes",
                    Json::Array(TYPES.iter().map(|s| string(*s)).collect()),
                ),
                (
                    "tokenModifiers",
                    Json::Array(MODIFIERS.iter().map(|s| string(*s)).collect()),
                ),
            ]),
        ),
        ("full", object([("delta", Json::Bool(true))])),
        ("range", Json::Bool(true)),
    ])
}

fn classify(doc: &Analysis, index: usize) -> Option<(usize, usize)> {
    let source = &doc.graph.files[0];
    let token = &source.tokens[index];
    let modern = recant_syntax::edition::is_modern(&source.tokens);
    if symbols::scalar(&token.text)
        && (modern || !matches!(token.text.as_str(), "q16" | "q32"))
        && doc.resolve(0, index).is_none()
    {
        return Some((1, 0));
    }
    if token.text == "simd" && modern {
        return Some((1, 0));
    }
    if let Some(spatial) = crate::spatial_symbols::semantic_token(doc, index) {
        return Some(spatial);
    }
    if crate::tuple_symbols::positional(&source.tokens, index) {
        return Some((
            8,
            doc.resolve(0, index)
                .map_or(0, |hit| usize::from(hit.secret) << 2),
        ));
    }
    match token.kind {
        Kind::Number(_) | Kind::WideNumber(_) => Some((9, 0)),
        Kind::Character(_) | Kind::String | Kind::ByteString => Some((10, 0)),
        Kind::Terminal if token.text.bytes().all(|b| b.is_ascii_alphabetic()) => Some((0, 0)),
        Kind::Terminal
            if !matches!(
                token.text.as_str(),
                "(" | ")" | "[" | "]" | "{" | "}" | "," | ";"
            ) =>
        {
            Some((11, 0))
        }
        Kind::Identifier => {
            if matches!(token.text.as_str(), "self" | "Self") {
                return Some((0, 0));
            }
            if let Some(hit) = doc.resolve(0, index) {
                let (kind, readonly) = match hit.symbol.class {
                    Class::Struct => (2, false),
                    Class::Enum => (3, false),
                    Class::Variant => (4, false),
                    Class::Trait | Class::TypeParam | Class::TypeAlias | Class::Region => {
                        (1, false)
                    }
                    Class::Channel => (7, true),
                    Class::Procedure | Class::Law | Class::Proof => {
                        (if hit.symbol.owner.is_some() { 6 } else { 5 }, false)
                    }
                    Class::ConstFunction => (if hit.symbol.owner.is_some() { 6 } else { 5 }, true),
                    Class::Const => (7, true),
                    Class::Field => (8, false),
                    Class::Variable | Class::Array => (7, false),
                    Class::Impl => return None,
                };
                let declaration = hit.file == 0 && token.span == hit.symbol.selection;
                return Some((
                    kind,
                    usize::from(declaration)
                        | (usize::from(readonly) << 1)
                        | (usize::from(hit.secret) << 2),
                ));
            }
            if recant_syntax::edition::is_modern(&source.tokens)
                && matches!(token.text.as_str(), "true" | "false")
                && (index == 0 || !matches!(source.tokens[index - 1].text.as_str(), "." | "::"))
            {
                return Some((0, 0));
            }
            if modern
                && matches!(
                    token.text.as_str(),
                    "qmul" | "splat" | "swap" | "rotl_lanes" | "rotr_lanes" | "swap_lanes"
                )
            {
                return Some((0, 0));
            }
            matches!(
                token.text.as_str(),
                "edition"
                    | "impl"
                    | "len"
                    | "retag"
                    | "mut"
                    | "as"
                    | "while"
                    | "break"
                    | "continue"
            )
            .then_some((0, 0))
        }
        _ => None,
    }
}

fn quoted_and_comments(text: &str) -> Vec<(Span, usize, usize)> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let rest = &bytes[at..];
        let kind = if rest.starts_with(b"//") {
            at += 2;
            while at < bytes.len() && !matches!(bytes[at], b'\r' | b'\n') {
                at += 1;
            }
            12
        } else if rest.starts_with(b"/*") {
            at += 2;
            while at < bytes.len() && !bytes[at..].starts_with(b"*/") {
                at += 1;
            }
            at = (at + 2).min(bytes.len());
            12
        } else if matches!(bytes[at], b'"' | b'\'')
            || (rest.starts_with(b"b\"")
                && (at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')))
        {
            let byte_string = rest.starts_with(b"b\"");
            at += usize::from(byte_string);
            let quote = bytes[at];
            at += 1;
            while at < bytes.len() {
                let byte = bytes[at];
                at += 1;
                if byte == quote {
                    break;
                }
                if byte == b'\\' && (byte_string || quote == b'\'') && at < bytes.len() {
                    at += 1;
                }
            }
            10
        } else {
            at += 1;
            continue;
        };
        spans.push((Span::new(start, at), kind, 0));
    }
    spans
}

pub(crate) fn range(doc: &Analysis, start: Position, end: Position) -> Json {
    let values = data(doc, Some((start, end)));
    object([(
        "data",
        Json::Array(values.into_iter().map(number).collect()),
    )])
}

#[doc = "Encode semantic tokens for `doc` (or the slice within `bounds`) as flat LSP quintuples."]
pub(crate) fn data(doc: &Analysis, bounds: Option<(Position, Position)>) -> Vec<usize> {
    let source = &doc.graph.files[0];
    let text = &source.text;
    if bounds.is_some_and(|(start, end)| start >= end) {
        return Vec::new();
    }
    let window = bounds.map(|(start, end)| {
        let after = Position {
            line: end.line,
            character: end.character.saturating_add(1),
        };
        Span::new(
            doc.lines[0].clamp(text, start),
            doc.lines[0].clamp(text, after),
        )
    });
    let outside = |span: Span| window.is_some_and(|w| span.end <= w.start || span.start >= w.end);
    let mut spans = quoted_and_comments(text);
    let mut covered = 0;
    let mut tokens = Vec::new();
    for (index, token) in source.tokens.iter().enumerate() {
        while covered < spans.len() && spans[covered].0.end <= token.span.start {
            covered += 1;
        }
        if covered < spans.len() && spans[covered].0.start < token.span.end {
            continue;
        }
        if outside(token.span) {
            continue;
        }
        if let Some((kind, modifiers)) = classify(doc, index) {
            tokens.push((token.span, kind, modifiers));
        }
    }
    spans.retain(|(span, _, _)| !outside(*span));
    spans.extend(tokens);
    spans.sort_by_key(|(span, _, _)| span.start);
    let mut out = Vec::with_capacity(spans.len() * 5);
    let (mut last_line, mut last_character) = (0, 0);
    for (span, kind, modifiers) in spans {
        let mut start = span.start;
        for segment in text[span.start..span.end].split_inclusive(['\r', '\n']) {
            let content = segment.trim_end_matches(['\r', '\n']);
            let position = doc.lines[0].position(text, start);
            let length = if content.is_ascii() {
                content.len()
            } else {
                content.encode_utf16().count()
            };
            let visible = bounds.is_none_or(|(from, to)| {
                let finish = Position {
                    line: position.line,
                    character: position.character + length,
                };
                finish > from && position < to
            });
            if !content.is_empty() && visible {
                let delta_line = position.line - last_line;
                let delta_character = if delta_line == 0 {
                    position.character - last_character
                } else {
                    position.character
                };
                out.extend([delta_line, delta_character, length, kind, modifiers]);
                last_line = position.line;
                last_character = position.character;
            }
            start += segment.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imports::{Buffer, Buffers};

    #[test]
    fn byte_string_requires_token_boundary() {
        let cases = [
            (r#"sub"foo""#, Span::new(3, 8)),
            (r#"_b"foo""#, Span::new(2, 7)),
            (r#"x1b"foo""#, Span::new(3, 8)),
            (r#"b"foo""#, Span::new(0, 6)),
            (r#"const X = b"hi\"!""#, Span::new(10, 18)),
        ];
        for (text, expected) in cases {
            assert_eq!(quoted_and_comments(text), vec![(expected, 10, 0)]);
        }
    }

    #[test]
    fn identifier_ending_in_b_before_quote_keeps_semantic_token() {
        let uri = "file:///bug4/main.rc";
        let text = "edition \"2027\"\nconst sub: u32 = 1\nfn main() { sub\"foo\" }\n";
        let mut buffers = Buffers::new();
        buffers.insert(
            uri.into(),
            Buffer {
                text: text.into(),
                version: 1,
            },
        );
        let doc = Analysis::new(uri, &buffers);
        let raw = data(&doc, None);
        let mut decoded = Vec::new();
        let (mut line, mut col) = (0, 0);
        for chunk in raw.as_chunks::<5>().0 {
            line += chunk[0];
            col = if chunk[0] == 0 {
                col + chunk[1]
            } else {
                chunk[1]
            };
            decoded.push((line, col, chunk[2], chunk[3]));
        }
        assert!(decoded.contains(&(2, 12, 3, 7)), "{decoded:?}");
        assert!(decoded.contains(&(2, 15, 5, 10)), "{decoded:?}");
    }
}
