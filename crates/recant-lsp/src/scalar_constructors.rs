//! Associated items of the integer scalar types (issue #1438): the limits
//! `T::MIN` and `T::MAX`, the widths `T::BITS` and `T::BYTES`, and the byte-order constructors
//! `T::from_le_bytes(bytes)` and `T::from_be_bytes(bytes)`.

use crate::json::{Json, number, object, string};
use recant_syntax::lexer::Token;

const CONSTRUCTORS: [(&str, &str); 2] = [
    (
        "from_le_bytes",
        "from its little-endian bytes: the first byte is the least significant",
    ),
    (
        "from_be_bytes",
        "from its big-endian bytes: the first byte is the most significant",
    ),
];

const LIMITS: [&str; 2] = ["MIN", "MAX"];
const WIDTHS: [(&str, &str); 2] = [("BITS", "Bit"), ("BYTES", "Byte")];

fn bytes(ty: &str) -> Option<u32> {
    Some(match ty {
        "u8" | "i8" => 1,
        "u16" | "i16" => 2,
        "u32" | "i32" => 4,
        "u64" | "i64" => 8,
        _ => return None,
    })
}

fn label(ty: &str, name: &str) -> Option<String> {
    let bytes = bytes(ty)?;
    Some(format!("fn {name}(bytes: [u8; {bytes}]) -> {ty}"))
}

fn constructor(tokens: &[Token], index: usize) -> Option<(&str, &'static str, &'static str)> {
    let owner = index.checked_sub(2)?;
    if tokens[index - 1].text != "::" {
        return None;
    }
    let ty = tokens[owner].text.as_str();
    bytes(ty)?;
    let name = &tokens.get(index)?.text;
    let (name, doc) = CONSTRUCTORS.into_iter().find(|(n, _)| n == name)?;
    Some((ty, name, doc))
}

pub(crate) fn complete(tokens: &[Token], base: usize, prefix: &str, items: &mut Vec<Json>) {
    let Some(ty) = tokens.get(base).map(|token| token.text.as_str()) else {
        return;
    };
    if bytes(ty).is_none() {
        return;
    }
    let constants = LIMITS
        .into_iter()
        .map(|name| (name, ty))
        .chain(WIDTHS.map(|(name, _)| (name, "u32")));
    for (name, ty) in constants.filter(|(name, _)| name.starts_with(prefix)) {
        items.push(object([
            ("label", string(name)),
            ("kind", number(21)),
            ("detail", string(format!("const {name}: {ty}"))),
        ]));
    }
    for (name, _) in CONSTRUCTORS {
        if let Some(label) = label(ty, name).filter(|_| name.starts_with(prefix)) {
            items.push(object([
                ("label", string(name)),
                ("kind", number(3)),
                ("detail", string(label)),
            ]));
        }
    }
}

fn limit(tokens: &[Token], index: usize) -> Option<String> {
    let owner = index.checked_sub(2)?;
    if tokens[index - 1].text != "::" {
        return None;
    }
    let ty = tokens[owner].text.as_str();
    let bits = bytes(ty)? * 8;
    if let Some((name, unit)) = (WIDTHS.into_iter()).find(|(n, _)| *n == tokens[index].text) {
        let value = if unit == "Bit" { bits } else { bits / 8 };
        return Some(format!(
            "**built-in const**\n\n```recant\nconst {name}: u32 = {value}\n```\n\n\
             {unit} width of the integer type `{ty}`."
        ));
    }
    let name = LIMITS.into_iter().find(|n| *n == tokens[index].text)?;
    let signed = ty.starts_with('i');
    let value = match (name, signed) {
        ("MIN", false) => "0".to_owned(),
        ("MIN", true) => (-(1i128 << (bits - 1))).to_string(),
        (_, true) => ((1i128 << (bits - 1)) - 1).to_string(),
        (_, false) => ((1i128 << bits) - 1).to_string(),
    };
    let (edge, kind) = match (name, signed) {
        ("MIN", _) => ("Smallest", if signed { "signed" } else { "unsigned" }),
        (_, true) => ("Largest", "signed"),
        (_, false) => ("Largest", "unsigned"),
    };
    Some(format!(
        "**built-in const limit**\n\n```recant\nconst {name}: {ty} = {value}\n```\n\n\
         {edge} value of the {bits}-bit {kind} integer type `{ty}`."
    ))
}

pub(crate) fn hover(tokens: &[Token], index: usize) -> Option<String> {
    if let Some(note) = limit(tokens, index) {
        return Some(note);
    }
    let (ty, name, doc) = constructor(tokens, index)?;
    let (label, bytes) = (label(ty, name)?, bytes(ty)?);
    Some(format!(
        "**built-in const constructor**\n\n```recant\n{label}\n```\n\nThe `{ty}` {doc}. \
         `bytes` is a `[u8; {bytes}]` array or a byte string of {bytes} byte(s)."
    ))
}

pub(crate) fn signature(tokens: &[Token], callee: usize, active: usize) -> Option<Json> {
    let (ty, name, _) = constructor(tokens, callee)?;
    let bytes = bytes(ty)?;
    Some(object([
        (
            "signatures",
            Json::Array(vec![object([
                ("label", string(label(ty, name)?)),
                (
                    "parameters",
                    Json::Array(vec![object([(
                        "label",
                        string(format!("bytes: [u8; {bytes}]")),
                    )])]),
                ),
            ])]),
        ),
        ("activeSignature", number(0)),
        ("activeParameter", number(active)),
    ]))
}
