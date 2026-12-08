use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::symbols::{self, Class, Symbol};

const METHODS: [(&str, &str, &str); 13] = [
    (
        "count_ones",
        "fn count_ones(self) -> u32",
        "Number of one bits.",
    ),
    (
        "count_zeros",
        "fn count_zeros(self) -> u32",
        "Number of zero bits at the receiver width.",
    ),
    (
        "leading_zeros",
        "fn leading_zeros(self) -> u32",
        "Zero bits above the highest one bit.",
    ),
    (
        "trailing_zeros",
        "fn trailing_zeros(self) -> u32",
        "Zero bits below the lowest one bit.",
    ),
    (
        "reverse_bits",
        "fn reverse_bits(self) -> Self",
        "Bit order reversed at the receiver width.",
    ),
    (
        "swap_bytes",
        "fn swap_bytes(self) -> Self",
        "Byte order reversed at the receiver width.",
    ),
    (
        "rotate_left",
        "fn rotate_left(self, n: u32) -> Self",
        "Rotate left by `n % width` bits.",
    ),
    (
        "rotate_right",
        "fn rotate_right(self, n: u32) -> Self",
        "Rotate right by `n % width` bits.",
    ),
    (
        "abs",
        "fn abs(self) -> Self",
        "Absolute value of a signed scalar; `MIN.abs()` is an error.",
    ),
    (
        "min",
        "fn min(self, other: Self) -> Self",
        "Smaller of two values of the same type.",
    ),
    (
        "max",
        "fn max(self, other: Self) -> Self",
        "Larger of two values of the same type.",
    ),
    (
        "clamp",
        "fn clamp(self, lo: Self, hi: Self) -> Self",
        "Receiver limited to `lo..=hi`; requires `lo <= hi`.",
    ),
    (
        "len",
        "fn len(self) -> u32",
        "Outer length of a constant array or byte string.",
    ),
];

#[derive(Clone, Copy, PartialEq)]
enum Receiver {
    Signed,
    Unsigned,
    Array,
}

fn applies(method: &str, receiver: Receiver) -> bool {
    match receiver {
        Receiver::Array => method == "len",
        Receiver::Unsigned => method != "len" && method != "abs",
        Receiver::Signed => method != "len",
    }
}

fn is_array(doc: &Analysis, file: usize, symbol: &Symbol) -> bool {
    if symbol.scalar.as_deref().is_some_and(|s| s.starts_with('[')) {
        return true;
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
    value.starts_with('[') || value.starts_with("b\"")
}

fn receiver(doc: &Analysis, base: usize, offset: usize) -> Option<Receiver> {
    let hit = doc.resolve(0, base)?;
    let symbol = hit.symbol;
    let constant = symbol.class == Class::Const
        || doc.indexes[0]
            .iter()
            .any(|s| s.class == Class::ConstFunction && symbols::contains(s.span, offset));
    if !constant {
        return None;
    }
    if is_array(doc, hit.file, symbol) {
        return Some(Receiver::Array);
    }
    if symbol.struct_type.is_some() {
        return None;
    }
    match doc.scalar_type(hit.file, symbol)? {
        "i8" | "i16" | "i32" | "i64" => Some(Receiver::Signed),
        "u8" | "u16" | "u32" | "u64" | "word" => Some(Receiver::Unsigned),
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
    for (name, label, _) in METHODS {
        if applies(name, receiver) && name.starts_with(prefix) {
            items.push(object([
                ("label", string(name)),
                ("kind", number(2)),
                ("detail", string(label)),
            ]));
        }
    }
}

fn method(doc: &Analysis, index: usize) -> Option<(&'static str, &'static str, &'static str)> {
    let tokens = &doc.graph.files[0].tokens;
    let name = &tokens.get(index)?.text;
    if index == 0 || tokens[index - 1].text != "." {
        return None;
    }
    if index >= 2
        && let Some(hit) = doc.resolve(0, index - 2)
        && !is_array(doc, hit.file, hit.symbol)
        && hit.symbol.struct_type.is_some()
    {
        return None;
    }
    METHODS.into_iter().find(|(m, ..)| m == name)
}

pub(crate) fn hover(doc: &Analysis, index: usize) -> Option<String> {
    if doc.graph.files[0].tokens.get(index + 1)?.text != "(" {
        return None;
    }
    let (_, label, doc) = method(doc, index)?;
    Some(format!(
        "**built-in const method**\n\n```recant\n{label}\n```\n\n{doc}"
    ))
}

pub(crate) fn signature(doc: &Analysis, callee: usize, active: usize) -> Option<Json> {
    let (_, label, _) = method(doc, callee)?;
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
