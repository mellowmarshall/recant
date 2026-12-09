use crate::analysis::Analysis;
use crate::const_let_methods::BYTES;
use crate::symbols::Class;
use recant_syntax::lexer::{Kind, Token};

fn length(token: &Token) -> Option<usize> {
    if token.kind != Kind::ByteString {
        return None;
    }
    let body = token.text.strip_prefix("b\"")?.strip_suffix('"')?;
    let mut bytes = body.bytes();
    let mut count = 0;
    while let Some(byte) = bytes.next() {
        if byte == b'\\' && bytes.next()? == b'x' {
            bytes.nth(1)?;
        }
        count += 1;
    }
    Some(count)
}

fn literal(doc: &Analysis, start: usize, end: usize) -> Option<usize> {
    let [token] = &doc.graph.files[0].tokens[start..end] else {
        return None;
    };
    if token.kind != Kind::Identifier {
        return length(token);
    }
    let hit = doc.resolve(0, start)?;
    let value = hit
        .symbol
        .initializer
        .as_ref()
        .filter(|_| hit.symbol.class == Class::Const)?;
    match &doc.graph.files[hit.file].tokens[value.start..value.end] {
        [token] => length(token),
        _ => None,
    }
}

pub(crate) fn sized(
    doc: &Analysis,
    start: usize,
    end: usize,
    method: &str,
    shape: String,
) -> String {
    if shape != BYTES || !matches!(method, "split_at" | "split_first" | "split_last") {
        return shape;
    }
    match literal(doc, start, end) {
        Some(count) => format!("[u8; {count}]"),
        None => shape,
    }
}
