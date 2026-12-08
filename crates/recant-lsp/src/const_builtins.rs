use crate::analysis::Analysis;
use crate::const_builtins_catalog::{Kind, METHODS, Method};
use crate::json::{Json, number, object, string};
use crate::symbols::{self, Class, Symbol};
use recant_syntax::lexer::Kind as TokenKind;

#[derive(Clone, Copy, PartialEq)]
enum Receiver {
    Signed,
    Unsigned,
    Word,
    Array,
    Bytes,
}

fn applies(kind: Kind, receiver: Receiver) -> bool {
    match (kind, receiver) {
        (Kind::Array, r) => matches!(r, Receiver::Array | Receiver::Bytes),
        (Kind::IntArray, r) => r == Receiver::Array,
        (_, Receiver::Array | Receiver::Bytes) => false,
        (Kind::Int, _) => true,
        (Kind::Signed, r) => r == Receiver::Signed,
        (Kind::Unsigned, r) => r == Receiver::Unsigned,
    }
}

fn sequence(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<Receiver> {
    if symbol.scalar.as_deref().is_some_and(|s| s.starts_with('[')) {
        return Some(Receiver::Array);
    }
    let text = &doc.graph.files[file].text;
    let declared = text
        .get(symbol.selection.end..symbol.signature.end)
        .unwrap_or("")
        .trim_start();
    let value = declared
        .strip_prefix(':')
        .or_else(|| declared.strip_prefix('='))
        .unwrap_or("")
        .trim_start();
    if value.starts_with('[') {
        Some(Receiver::Array)
    } else {
        value.starts_with("b\"").then_some(Receiver::Bytes)
    }
}

fn literal(doc: &Analysis, base: usize) -> Option<Receiver> {
    let tokens = &doc.graph.files[0].tokens;
    let operand = |index: usize| {
        let token = &tokens[index];
        matches!(
            token.kind,
            TokenKind::Identifier
                | TokenKind::Number(_)
                | TokenKind::WideNumber(_)
                | TokenKind::ByteString
        ) || matches!(token.text.as_str(), ")" | "]")
    };
    let token = tokens.get(base)?;
    match token.kind {
        TokenKind::Number(_) | TokenKind::WideNumber(_)
            if base == 0 || tokens[base - 1].text != "." =>
        {
            Some(Receiver::Unsigned)
        }
        TokenKind::ByteString => Some(Receiver::Bytes),
        _ if token.text == "]" => {
            let mut depth = 0usize;
            let open = (0..base).rev().find(|i| match tokens[*i].text.as_str() {
                "]" => {
                    depth += 1;
                    false
                }
                "[" if depth == 0 => true,
                "[" => {
                    depth -= 1;
                    false
                }
                _ => false,
            })?;
            (open == 0 || !operand(open - 1)).then_some(Receiver::Array)
        }
        _ => None,
    }
}

fn receiver(doc: &Analysis, base: usize, offset: usize) -> Option<Receiver> {
    if let Some(receiver) = literal(doc, base) {
        return Some(receiver);
    }
    let hit = doc.resolve(0, base)?;
    let symbol = hit.symbol;
    let constant = symbol.class == Class::Const
        || doc.indexes[0]
            .iter()
            .any(|s| s.class == Class::ConstFunction && symbols::contains(s.span, offset));
    if !constant {
        return None;
    }
    if let Some(sequence) = sequence(doc, hit.file, symbol) {
        return Some(sequence);
    }
    if symbol.struct_type.is_some() {
        return None;
    }
    match doc.scalar_type(hit.file, symbol)? {
        "i8" | "i16" | "i32" | "i64" => Some(Receiver::Signed),
        "u8" | "u16" | "u32" | "u64" => Some(Receiver::Unsigned),
        "word" => Some(Receiver::Word),
        _ => None,
    }
}

pub(crate) fn complete(
    doc: &Analysis,
    base: usize,
    offset: usize,
    prefix: &str,
    items: &mut Vec<Json>,
) {
    let Some(receiver) = receiver(doc, base, offset) else {
        return;
    };
    for (name, label, _, kind) in METHODS {
        if applies(kind, receiver) && name.starts_with(prefix) {
            items.push(object([
                ("label", string(name)),
                ("kind", number(2)),
                ("detail", string(label)),
            ]));
        }
    }
}

fn method(doc: &Analysis, index: usize) -> Option<Method> {
    let tokens = &doc.graph.files[0].tokens;
    let name = &tokens.get(index)?.text;
    if index == 0 || tokens[index - 1].text != "." {
        return None;
    }
    if index >= 2
        && let Some(hit) = doc.resolve(0, index - 2)
        && sequence(doc, hit.file, hit.symbol).is_none()
        && hit.symbol.struct_type.is_some()
    {
        return None;
    }
    let shape = index
        .checked_sub(2)
        .and_then(|base| receiver(doc, base, tokens[index].span.start));
    let mut found = METHODS.into_iter().filter(|(m, ..)| m == name);
    let first = found.next()?;
    let fits = |kind: Kind| shape.is_some_and(|r| applies(kind, r));
    Some(if fits(first.3) {
        first
    } else {
        found.find(|m| fits(m.3)).unwrap_or(first)
    })
}

pub(crate) fn hover(doc: &Analysis, index: usize) -> Option<String> {
    if !matches!(
        doc.graph.files[0].tokens.get(index + 1)?.text.as_str(),
        "(" | "::"
    ) {
        return None;
    }
    let (_, label, doc, _) = method(doc, index)?;
    Some(format!(
        "**built-in const method**\n\n```recant\n{label}\n```\n\n{doc}"
    ))
}

pub(crate) fn signature(doc: &Analysis, callee: usize, active: usize) -> Option<Json> {
    let (_, label, ..) = method(doc, callee)?;
    let params = label
        .split_once('(')?
        .1
        .split_once(')')?
        .0
        .split(", ")
        .skip(1)
        .map(|p| object([("label", string(p))]))
        .collect();
    let label = label.replacen("self, ", "", 1).replacen("self", "", 1);
    Some(object([
        (
            "signatures",
            Json::Array(vec![object([
                ("label", string(label)),
                ("parameters", Json::Array(params)),
            ])]),
        ),
        ("activeSignature", number(0)),
        ("activeParameter", number(active)),
    ]))
}
