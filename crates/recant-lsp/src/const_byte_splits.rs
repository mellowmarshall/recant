use crate::analysis::Analysis;
use crate::const_let_methods::BYTES;
use crate::symbols::Class;
use recant_syntax::lexer::{Kind, Token};

fn length(token: &Token) -> Option<usize> {
    if token.kind != Kind::ByteString {
        return None;
    }
    recant_syntax::decode_byte_string(&token.text).map(|bytes| bytes.len())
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
