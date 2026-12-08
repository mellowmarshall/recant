use crate::analysis::Analysis;
use crate::symbols::{self, Class, Symbol};
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind as TokenKind, Token};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Receiver {
    Signed,
    Unsigned,
    Word,
    Byte,
    Array,
    ByteArray,
    Bytes,
}

impl Receiver {
    pub(crate) fn sequence(self) -> bool {
        matches!(self, Self::Array | Self::ByteArray | Self::Bytes)
    }

    pub(crate) fn ascii(self) -> bool {
        matches!(self, Self::Byte | Self::ByteArray | Self::Bytes)
    }

    pub(crate) fn general(self) -> Self {
        match self {
            Self::Byte => Self::Unsigned,
            Self::ByteArray => Self::Array,
            other => other,
        }
    }
}

fn array(ty: &str) -> Receiver {
    let mut depth = 0usize;
    let mut element = None;
    for (at, c) in ty.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' if depth == 1 => break,
            ']' | ')' => depth -= 1,
            ';' if depth == 1 => element = Some(ty[1..at].trim()),
            _ => {}
        }
    }
    if element == Some("u8") {
        Receiver::ByteArray
    } else {
        Receiver::Array
    }
}

fn typed(ty: &str) -> Option<Receiver> {
    let ty = ty.trim();
    if ty.starts_with('[') {
        return Some(array(ty));
    }
    match ty {
        "i8" | "i16" | "i32" | "i64" => Some(Receiver::Signed),
        "u8" => Some(Receiver::Byte),
        "u16" | "u32" | "u64" => Some(Receiver::Unsigned),
        "word" => Some(Receiver::Word),
        _ => None,
    }
}

pub(crate) fn operand(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::Identifier
            | TokenKind::Number(_)
            | TokenKind::WideNumber(_)
            | TokenKind::ByteString
    ) || matches!(token.text.as_str(), ")" | "]")
}

pub(crate) fn opener(tokens: &[Token], close: usize) -> Option<usize> {
    let (open, shut) = match tokens[close].text.as_str() {
        ")" => ("(", ")"),
        "]" => ("[", "]"),
        "}" => ("{", "}"),
        _ => return None,
    };
    let mut depth = 0usize;
    for index in (0..close).rev() {
        let text = tokens[index].text.as_str();
        if text == shut {
            depth += 1;
        } else if text == open {
            if depth == 0 {
                return Some(index);
            }
            depth -= 1;
        }
    }
    None
}

pub(crate) fn sequence(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<Receiver> {
    if let Some(ty) = symbol.scalar.as_deref().filter(|s| s.starts_with('[')) {
        return Some(array(ty));
    }
    let text = &doc.graph.files[file].text;
    let declared = text
        .get(symbol.selection.end..symbol.signature.end)
        .unwrap_or("")
        .trim_start();
    let annotation = declared.strip_prefix(':').map(str::trim_start);
    if let Some(ty) = annotation.filter(|ty| ty.starts_with('[')) {
        return Some(array(ty));
    }
    let value = annotation
        .or_else(|| declared.strip_prefix('='))
        .unwrap_or("")
        .trim_start();
    if value.starts_with('[') {
        Some(Receiver::Array)
    } else {
        value.starts_with("b\"").then_some(Receiver::Bytes)
    }
}

pub(crate) fn receiver(doc: &Analysis, base: usize, offset: usize) -> Option<Receiver> {
    at(doc, base, offset, 64)
}

fn at(doc: &Analysis, base: usize, offset: usize, depth: usize) -> Option<Receiver> {
    let depth = depth.checked_sub(1)?;
    let tokens = &doc.graph.files[0].tokens;
    let token = tokens.get(base)?;
    match token.text.as_str() {
        ")" => call(doc, base, offset, depth),
        "]" => {
            let open = opener(tokens, base)?;
            (open == 0 || !operand(&tokens[open - 1])).then_some(Receiver::Array)
        }
        _ => match token.kind {
            TokenKind::Number(_) | TokenKind::WideNumber(_)
                if base == 0 || tokens[base - 1].text != "." =>
            {
                Some(Receiver::Unsigned)
            }
            TokenKind::ByteString => Some(Receiver::Bytes),
            TokenKind::Identifier => named(doc, base, offset, depth),
            _ => None,
        },
    }
}

fn call(doc: &Analysis, close: usize, offset: usize, depth: usize) -> Option<Receiver> {
    let tokens = &doc.graph.files[0].tokens;
    let open = opener(tokens, close)?;
    if open == 0 || !operand(&tokens[open - 1]) && tokens[open - 1].text != ">" {
        return expression(doc, open + 1, close, offset, depth);
    }
    let callee = crate::const_generics::callee(tokens, open)?;
    if let Some(hit) = doc.resolve(0, callee) {
        return (hit.symbol.class == Class::ConstFunction)
            .then_some(hit.symbol.scalar.as_deref())
            .flatten()
            .and_then(typed);
    }
    if callee < 2 || tokens[callee - 1].text != "." {
        return None;
    }
    let inner = at(doc, callee - 2, offset, depth)?;
    returns(&tokens[callee].text, inner)
}

fn returns(name: &str, inner: Receiver) -> Option<Receiver> {
    let sequence = inner.sequence();
    match name {
        "len" | "count" | "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros"
        | "ilog2" | "leading_ones" | "trailing_ones" | "ilog10" | "ilog" => {
            Some(Receiver::Unsigned)
        }
        "to_le_bytes" | "to_be_bytes" | "abs_diff" if sequence => None,
        "to_le_bytes" | "to_be_bytes" => Some(Receiver::ByteArray),
        "to_ascii_uppercase" | "to_ascii_lowercase" if inner.ascii() => Some(inner),
        "set" | "swap" | "fill" if sequence => Some(inner),
        "abs_diff" => Some(Receiver::Unsigned),
        "rotate_left" | "rotate_right" | "min" | "max" if !sequence => Some(inner),
        "rotate_left" | "rotate_right" | "reverse" | "sort" | "concat" | "slice" | "take"
        | "repeat"
            if sequence =>
        {
            Some(inner)
        }
        "chunks" | "windows" | "flatten" | "enumerate" | "zip" if sequence => Some(Receiver::Array),
        "min" | "max" | "sum" | "product" | "first" | "last" if sequence => {
            Some(if inner.ascii() {
                Receiver::Byte
            } else {
                Receiver::Word
            })
        }
        "clamp" | "pow" | "abs" | "signum" | "reverse_bits" | "swap_bytes"
        | "next_power_of_two" | "wrapping_add" | "wrapping_sub" | "wrapping_mul"
        | "wrapping_neg" | "saturating_add" | "saturating_sub" | "saturating_mul" | "div_ceil"
        | "next_multiple_of" | "midpoint" | "isqrt"
            if !sequence =>
        {
            Some(inner)
        }
        _ => None,
    }
}

fn expression(
    doc: &Analysis,
    start: usize,
    end: usize,
    offset: usize,
    depth: usize,
) -> Option<Receiver> {
    let tokens = &doc.graph.files[0].tokens;
    let mut nesting = 0usize;
    let mut angles = 0usize;
    let mut cast = None;
    for index in start..end {
        let text = tokens[index].text.as_str();
        match text {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "<" if index > 0 && tokens[index - 1].text == "::" => angles += 1,
            ">" if angles > 0 => angles -= 1,
            _ if nesting > 0 || angles > 0 => {}
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" | "!" | "," | ";" => return None,
            _ if tokens[index].matches_terminal("as") => cast = Some(index),
            _ => {}
        }
    }
    if let Some(cast) = cast {
        let ty: String = tokens[cast + 1..end]
            .iter()
            .map(|t| t.text.as_str())
            .collect();
        return typed(&ty);
    }
    at(
        doc,
        end.checked_sub(1).filter(|e| *e >= start)?,
        offset,
        depth,
    )
}

fn named(doc: &Analysis, base: usize, offset: usize, depth: usize) -> Option<Receiver> {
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
    if let Some(ty) = symbol.scalar.as_deref() {
        return typed(ty);
    }
    if symbol.struct_type.is_some() {
        return None;
    }
    if hit.file == 0
        && let Some(value) = symbol
            .initializer
            .as_ref()
            .filter(|n| matches!(n.rule, Rule::Expression | Rule::ConstArrayValue))
        && value.end <= base
        && let Some(kind) = expression(doc, value.start, value.end, offset, depth)
    {
        return Some(kind);
    }
    typed(doc.scalar_type(hit.file, symbol)?)
}
