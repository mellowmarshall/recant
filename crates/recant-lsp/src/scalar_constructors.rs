//! Associated items of the integer scalar types (issue #1438): the limits
//! `T::MIN` and `T::MAX`, the widths `T::BITS` and `T::BYTES`, and the byte-order constructors
//! `T::from_le_bytes(bytes)` and `T::from_be_bytes(bytes)`.

use crate::features::completion_item;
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
        "u32" | "i32" | "q16" => 4,
        "u64" | "i64" | "q32" => 8,
        _ => return None,
    })
}

fn fixed_member(ty: &str, name: &str) -> Option<(&'static str, String)> {
    let raw = match ty {
        "q16" => "i32",
        "q32" => "i64",
        _ => return None,
    };
    let frac = if ty == "q16" { 16 } else { 32 };
    let one = if ty == "q16" { "65536" } else { "4294967296" };
    Some(match name {
        "ONE" => (
            "const",
            format!("const ONE: {ty} = {one} — unit 1.0 in fixed-point `{ty}`."),
        ),
        "FRAC_BITS" => (
            "const",
            format!("const FRAC_BITS: u32 = {frac} — fractional bit count of `{ty}`."),
        ),
        "from_raw" => (
            "fn",
            format!("fn from_raw(raw: {raw}) -> {ty} — reinterpret raw `{raw}` bits as `{ty}`."),
        ),
        "to_raw" => (
            "fn",
            format!("fn to_raw(val: {ty}) -> {raw} — extract raw `{raw}` bits from `{ty}`."),
        ),
        "from_int" => (
            "fn",
            format!("fn from_int(n: i32) -> {ty} — scale signed integer by 2^{frac} into `{ty}`."),
        ),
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
    if matches!(ty, "q16" | "q32") && !recant_syntax::edition::is_modern(tokens) {
        return;
    }
    if bytes(ty).is_none() {
        return;
    }
    let constants = LIMITS
        .into_iter()
        .map(|name| (name, ty))
        .chain(WIDTHS.map(|(name, _)| (name, "u32")));
    for (name, shown) in constants.filter(|(name, _)| name.starts_with(prefix)) {
        let detail = format!("const {name}: {shown}");
        let doc = prose(ty, name);
        items.push(completion_item(name, 21, &detail, doc.as_deref()));
    }
    if matches!(ty, "q16" | "q32") {
        for name in ["ONE", "FRAC_BITS", "from_raw", "to_raw", "from_int"] {
            if name.starts_with(prefix)
                && let Some((kind, doc)) = fixed_member(ty, name)
            {
                let item_kind = if kind == "const" { 21 } else { 3 };
                items.push(completion_item(name, item_kind, &doc, None));
            }
        }
        return;
    }
    for (name, _) in CONSTRUCTORS {
        if let Some(label) = label(ty, name).filter(|_| name.starts_with(prefix)) {
            let doc = prose(ty, name);
            items.push(completion_item(name, 3, &label, doc.as_deref()));
        }
    }
}

#[doc = "The prose that hover and completion share for the associated item `name` of `ty`."]
fn prose(ty: &str, name: &str) -> Option<String> {
    let bytes = bytes(ty)?;
    let bits = bytes * 8;
    if let Some((_, unit)) = WIDTHS.into_iter().find(|(n, _)| *n == name) {
        let noun = if ty.starts_with('q') {
            "fixed-point"
        } else {
            "integer"
        };
        return Some(format!("{unit} width of the {noun} type `{ty}`."));
    }
    if let Some((_, doc)) = CONSTRUCTORS.into_iter().find(|(n, _)| *n == name) {
        return Some(format!(
            "The `{ty}` {doc}. `bytes` is a `[u8; {bytes}]` array or a byte string of {bytes} byte(s)."
        ));
    }
    let edge = match LIMITS.into_iter().find(|n| *n == name)? {
        "MIN" => "Smallest",
        _ => "Largest",
    };
    let noun = if ty.starts_with('q') {
        "signed fixed-point"
    } else if ty.starts_with('i') {
        "signed integer"
    } else {
        "unsigned integer"
    };
    Some(format!(
        "{edge} value of the {bits}-bit {noun} type `{ty}`."
    ))
}

fn limit(tokens: &[Token], index: usize) -> Option<String> {
    let owner = index.checked_sub(2)?;
    if tokens[index - 1].text != "::" {
        return None;
    }
    let ty = tokens[owner].text.as_str();
    if matches!(ty, "q16" | "q32") && !recant_syntax::edition::is_modern(tokens) {
        return None;
    }
    let bits = bytes(ty)? * 8;
    let name = tokens[index].text.as_str();
    if let Some((name, unit)) = (WIDTHS.into_iter()).find(|(n, _)| *n == name) {
        let value = if unit == "Bit" { bits } else { bits / 8 };
        let prose = prose(ty, name)?;
        return Some(format!(
            "**built-in const**\n\n```recant\nconst {name}: u32 = {value}\n```\n\n{prose}"
        ));
    }
    let name = LIMITS.into_iter().find(|n| *n == name)?;
    let signed = ty.starts_with('i') || ty.starts_with('q');
    let value = match (name, signed) {
        ("MIN", false) => "0".to_owned(),
        ("MIN", true) => (-(1i128 << (bits - 1))).to_string(),
        (_, true) => ((1i128 << (bits - 1)) - 1).to_string(),
        (_, false) => ((1i128 << bits) - 1).to_string(),
    };
    let prose = prose(ty, name)?;
    Some(format!(
        "**built-in const limit**\n\n```recant\nconst {name}: {ty} = {value}\n```\n\n{prose}"
    ))
}

pub(crate) fn hover(tokens: &[Token], index: usize) -> Option<String> {
    if let Some(owner) = index.checked_sub(2)
        && tokens.get(index - 1).is_some_and(|t| t.text == "::")
        && recant_syntax::edition::is_modern(tokens)
        && let Some((kind, doc)) = fixed_member(&tokens[owner].text, &tokens[index].text)
    {
        return Some(format!("**built-in fixed-point {kind}**\n\n{doc}"));
    }
    if let Some(note) = limit(tokens, index) {
        return Some(note);
    }
    let (ty, name, _) = constructor(tokens, index)?;
    let (label, prose) = (label(ty, name)?, prose(ty, name)?);
    Some(format!(
        "**built-in const constructor**\n\n```recant\n{label}\n```\n\n{prose}"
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
