use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::symbols::{self, Class, Symbol};
use recant_syntax::lexer::Kind as TokenKind;

const METHODS: [(&str, &str, &str, Kind); 35] = [
    (
        "count_ones",
        "fn count_ones(self) -> u32",
        "Number of one bits.",
        Kind::Int,
    ),
    (
        "count_zeros",
        "fn count_zeros(self) -> u32",
        "Number of zero bits at the receiver width.",
        Kind::Int,
    ),
    (
        "leading_zeros",
        "fn leading_zeros(self) -> u32",
        "Zero bits above the highest one bit.",
        Kind::Int,
    ),
    (
        "trailing_zeros",
        "fn trailing_zeros(self) -> u32",
        "Zero bits below the lowest one bit.",
        Kind::Int,
    ),
    (
        "reverse_bits",
        "fn reverse_bits(self) -> Self",
        "Bit order reversed at the receiver width.",
        Kind::Int,
    ),
    (
        "swap_bytes",
        "fn swap_bytes(self) -> Self",
        "Byte order reversed at the receiver width.",
        Kind::Int,
    ),
    (
        "rotate_left",
        "fn rotate_left(self, n: u32) -> Self",
        "Rotate left by `n % width` bits.",
        Kind::Int,
    ),
    (
        "rotate_right",
        "fn rotate_right(self, n: u32) -> Self",
        "Rotate right by `n % width` bits.",
        Kind::Int,
    ),
    (
        "abs",
        "fn abs(self) -> Self",
        "Absolute value of a signed scalar; `MIN.abs()` is an error.",
        Kind::Signed,
    ),
    (
        "min",
        "fn min(self, other: Self) -> Self",
        "Smaller of two values of the same type.",
        Kind::Int,
    ),
    (
        "max",
        "fn max(self, other: Self) -> Self",
        "Larger of two values of the same type.",
        Kind::Int,
    ),
    (
        "clamp",
        "fn clamp(self, lo: Self, hi: Self) -> Self",
        "Receiver limited to `lo..=hi`; requires `lo <= hi`.",
        Kind::Int,
    ),
    (
        "pow",
        "fn pow(self, exp: u32) -> Self",
        "Wrapping power at the receiver width.",
        Kind::Int,
    ),
    (
        "abs_diff",
        "fn abs_diff(self, other: Self) -> Unsigned",
        "Exact distance as the unsigned type of the same width.",
        Kind::Int,
    ),
    (
        "signum",
        "fn signum(self) -> Self",
        "`-1`, `0`, or `1` by the sign of a signed scalar.",
        Kind::Signed,
    ),
    (
        "is_power_of_two",
        "fn is_power_of_two(self) -> bool",
        "True when exactly one bit is set.",
        Kind::Unsigned,
    ),
    (
        "next_power_of_two",
        "fn next_power_of_two(self) -> Self",
        "Smallest power of two `>= self`; overflow is an error.",
        Kind::Unsigned,
    ),
    (
        "ilog2",
        "fn ilog2(self) -> u32",
        "Index of the highest one bit; `0.ilog2()` is an error.",
        Kind::Unsigned,
    ),
    (
        "len",
        "fn len(self) -> u32",
        "Outer length of a constant array or byte string.",
        Kind::Array,
    ),
    (
        "first",
        "fn first(self) -> T",
        "First element (a `u8` for a byte string); empty is an error.",
        Kind::Array,
    ),
    (
        "last",
        "fn last(self) -> T",
        "Last element (a `u8` for a byte string); empty is an error.",
        Kind::Array,
    ),
    (
        "reverse",
        "fn reverse(self) -> Self",
        "Same array or byte string with the outer order reversed.",
        Kind::Array,
    ),
    (
        "contains",
        "fn contains(self, elem: T) -> bool",
        "True when an element equals `elem`.",
        Kind::Array,
    ),
    (
        "count",
        "fn count(self, elem: T) -> u32",
        "Number of elements equal to `elem`.",
        Kind::Array,
    ),
    (
        "sum",
        "fn sum(self) -> T",
        "Wrapping sum of an integer array at the element width.",
        Kind::Array,
    ),
    (
        "starts_with",
        "fn starts_with(self, prefix: [T; M]) -> bool",
        "True when the leading elements equal `prefix`.",
        Kind::Array,
    ),
    (
        "ends_with",
        "fn ends_with(self, suffix: [T; M]) -> bool",
        "True when the trailing elements equal `suffix`.",
        Kind::Array,
    ),
    (
        "concat",
        "fn concat(self, other: Self) -> [T; N + M]",
        "Receiver followed by `other`; arrays share one element type, byte strings join byte strings.",
        Kind::Array,
    ),
    (
        "slice",
        "fn slice::<START, LEN>(self) -> [T; LEN]",
        "`LEN` elements from `START`, bounds checked at compile time; a byte string stays a byte string.",
        Kind::Array,
    ),
    (
        "take",
        "fn take::<K>(self) -> [T; K]",
        "First `K` elements; `K` must not exceed the length.",
        Kind::Array,
    ),
    (
        "chunks",
        "fn chunks::<K>(self) -> [[T; K]; N / K]",
        "Consecutive rows of `K` elements; the length must be divisible by `K`.",
        Kind::Array,
    ),
    (
        "windows",
        "fn windows::<K>(self) -> [[T; K]; N - K + 1]",
        "Every sliding window of `K` elements; requires `1 <= K <= N`.",
        Kind::Array,
    ),
    (
        "flatten",
        "fn flatten(self) -> [T; N * M]",
        "Rows of a two-dimensional array joined in order; the inverse of `chunks`.",
        Kind::Array,
    ),
    (
        "enumerate",
        "fn enumerate(self) -> [(u32, T); N]",
        "Each element paired with its index, ready for `for (i, x) in`.",
        Kind::Array,
    ),
    (
        "zip",
        "fn zip(self, other: [U; N]) -> [(T, U); N]",
        "Pairs of elements from two arrays or byte strings of equal length.",
        Kind::Array,
    ),
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Signed,
    Unsigned,
    Array,
}

#[derive(Clone, Copy, PartialEq)]
enum Receiver {
    Signed,
    Unsigned,
    Word,
    Array,
}

fn applies(kind: Kind, receiver: Receiver) -> bool {
    match (kind, receiver) {
        (Kind::Array, r) => r == Receiver::Array,
        (_, Receiver::Array) => false,
        (Kind::Int, _) => true,
        (Kind::Signed, r) => r == Receiver::Signed,
        (Kind::Unsigned, r) => r == Receiver::Unsigned,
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
        TokenKind::ByteString => Some(Receiver::Array),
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
    if is_array(doc, hit.file, symbol) {
        return Some(Receiver::Array);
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

type Method = (&'static str, &'static str, &'static str, Kind);

fn method(doc: &Analysis, index: usize) -> Option<Method> {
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
