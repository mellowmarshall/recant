use crate::analysis::Analysis;
use crate::const_array_shape::{
    UNKNOWN, commas, declared, element, marks, member, subscript, transposed,
};
use crate::const_let_methods::{BYTES, UNTYPED};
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
    Grid,
    ByteArray,
    Bytes,
}

impl Receiver {
    pub(crate) fn sequence(self) -> bool {
        matches!(
            self,
            Self::Array | Self::Grid | Self::ByteArray | Self::Bytes
        )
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
    match element {
        Some("u8") => Receiver::ByteArray,
        Some(row) if row.starts_with('[') => Receiver::Grid,
        _ => Receiver::Array,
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
        "u16" | "u32" | "u64" | UNTYPED => Some(Receiver::Unsigned),
        "word" => Some(Receiver::Word),
        BYTES => Some(Receiver::Bytes),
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

fn textual(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<Receiver> {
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

fn series(ty: &str) -> bool {
    ty == BYTES || ty.starts_with('[')
}

pub(crate) fn constant(doc: &Analysis, symbol: &Symbol, offset: usize) -> bool {
    symbol.class == Class::Const
        || doc.indexes[0]
            .iter()
            .any(|s| s.class == Class::ConstFunction && symbols::contains(s.span, offset))
}

fn fixed(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    let alias = |ty: &str| {
        doc.expanded(file, symbol.selection.start, ty)
            .filter(|full| full.starts_with('[') && full != ty)
    };
    let record = symbol.struct_type.as_deref();
    let named = record.map(|ty| ty.strip_prefix("type ").unwrap_or(ty));
    if let Some(ty) = symbol.scalar.as_deref().or(named) {
        if ty.starts_with('[') {
            return Some(ty.to_owned());
        }
        if let Some(full) = alias(ty) {
            return Some(full);
        }
    }
    declared(doc, file, symbol)
}

fn value(
    doc: &Analysis,
    file: usize,
    symbol: &Symbol,
    before: usize,
    offset: usize,
    depth: usize,
) -> Option<String> {
    let value = symbol
        .initializer
        .as_ref()
        .filter(|n| matches!(n.rule, Rule::Expression | Rule::ConstArrayValue))
        .filter(|n| file == 0 && (n.end <= before || symbol.class == Class::Const))?;
    expression(doc, value.start, value.end, offset, depth)
}

fn compound(symbol: &Symbol) -> bool {
    let mut node = symbol.initializer.as_ref();
    while let Some(current) = node {
        if matches!(
            current.rule,
            Rule::ConstTupleLiteral | Rule::ConstArrayLiteral | Rule::ConstRecordLiteral
        ) {
            return true;
        }
        let mut kids = current.kids.iter().filter(|n| n.rule.terminal().is_none());
        let only = kids.next();
        node = only.filter(|_| kids.next().is_none());
    }
    false
}

fn plain(kind: Receiver) -> String {
    match kind {
        Receiver::Bytes => BYTES.into(),
        _ => "[word; _]".into(),
    }
}

pub(crate) fn shape(doc: &Analysis, file: usize, symbol: &Symbol, before: usize) -> Option<String> {
    if let Some(ty) = fixed(doc, file, symbol) {
        return Some(ty);
    }
    let fallback = textual(doc, file, symbol);
    if fallback.is_none() && symbol.scalar.is_some() {
        return None;
    }
    let offset = symbol.selection.start;
    let inferred = constant(doc, symbol, offset)
        .then(|| value(doc, file, symbol, before, offset, 16))
        .flatten()
        .filter(|ty| series(ty));
    inferred.or_else(|| fallback.map(plain))
}

pub(crate) fn sequence(
    doc: &Analysis,
    file: usize,
    symbol: &Symbol,
    before: usize,
) -> Option<Receiver> {
    typed(&shape(doc, file, symbol, before)?)
}

pub(crate) fn receiver(doc: &Analysis, base: usize, offset: usize) -> Option<Receiver> {
    typed(&at(doc, base, offset, 64)?)
}

fn at(doc: &Analysis, base: usize, offset: usize, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    let tokens = &doc.graph.files[0].tokens;
    let token = tokens.get(base)?;
    match token.text.as_str() {
        ")" => call(doc, base, offset, depth),
        "]" => {
            let open = opener(tokens, base)?;
            if open == 0 || !operand(&tokens[open - 1]) {
                return literal(doc, open + 1, base, offset, depth);
            }
            if !subscript(tokens, open, base) {
                return None;
            }
            let outer = at(doc, open - 1, offset, depth)?;
            if outer == BYTES {
                return Some(UNTYPED.into());
            }
            element(&outer).map(str::to_owned)
        }
        "true" | "false" if base == 0 || tokens[base - 1].text != "." => Some("bool".into()),
        _ => match token.kind {
            TokenKind::Number(_) | TokenKind::WideNumber(_)
                if base == 0 || tokens[base - 1].text != "." =>
            {
                Some(UNTYPED.into())
            }
            TokenKind::Number(index) => {
                let outer = at(doc, base.checked_sub(2)?, offset, depth)?;
                member(&outer, index as usize).map(str::to_owned)
            }
            TokenKind::ByteString => Some(BYTES.into()),
            TokenKind::Identifier if bit_width(tokens, base) => Some("u32".into()),
            TokenKind::Identifier if limit(tokens, base) => Some(tokens[base - 2].text.clone()),
            TokenKind::Identifier => named(doc, base, offset, depth),
            _ => None,
        },
    }
}

fn bit_width(tokens: &[Token], base: usize) -> bool {
    base >= 2
        && matches!(tokens[base].text.as_str(), "BITS" | "BYTES")
        && tokens[base - 1].text == "::"
        && crate::const_let_methods::typed(&tokens[base - 2].text)
}

fn limit(tokens: &[Token], base: usize) -> bool {
    base >= 2
        && matches!(tokens[base].text.as_str(), "MIN" | "MAX")
        && tokens[base - 1].text == "::"
        && crate::const_let_methods::typed(&tokens[base - 2].text)
}

fn literal(
    doc: &Analysis,
    start: usize,
    end: usize,
    offset: usize,
    depth: usize,
) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    let mut typed = None;
    let mut untyped = false;
    let mut from = start;
    for stop in marks(tokens, start, end)?.into_iter().chain([end]) {
        let budget = if from == start { depth } else { depth.min(1) };
        match expression(doc, from, stop, offset, budget) {
            Some(ty) if ty == UNTYPED => untyped = true,
            Some(ty) => {
                typed.get_or_insert(ty);
            }
            None => {}
        }
        if tokens[stop].text == ";" {
            break;
        }
        from = stop + 1;
    }
    let item = typed.unwrap_or_else(|| if untyped { "word" } else { UNKNOWN }.into());
    Some(format!("[{item}; _]"))
}

fn call(doc: &Analysis, close: usize, offset: usize, depth: usize) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    let open = opener(tokens, close)?;
    if open == 0 || !operand(&tokens[open - 1]) && tokens[open - 1].text != ">" {
        let commas = commas(tokens, open + 1, close)?;
        if commas.is_empty() {
            return expression(doc, open + 1, close, offset, depth);
        }
        let mut from = open + 1;
        let mut fields = Vec::new();
        for stop in commas.into_iter().chain([close]) {
            if stop > from {
                let field = expression(doc, from, stop, offset, depth.min(8));
                fields.push(field.unwrap_or_else(|| UNKNOWN.into()));
            }
            from = stop + 1;
        }
        return Some(format!("({})", fields.join(", ")));
    }
    let callee = crate::const_generics::callee(tokens, open)?;
    if let Some(hit) = doc.resolve(0, callee) {
        let ty =
            (hit.symbol.scalar.as_deref()).filter(|_| hit.symbol.class == Class::ConstFunction)?;
        return doc.expanded(hit.file, hit.symbol.selection.start, ty);
    }
    if callee < 2 || tokens[callee - 1].text != "." {
        return None;
    }
    let inner = at(doc, callee - 2, offset, depth)?;
    returns(&tokens[callee].text, &inner)
}

fn returns(name: &str, inner: &str) -> Option<String> {
    let kind = typed(inner)?;
    let sequence = kind.sequence();
    let same = || Some(inner.to_owned());
    let scalar = |ty: &&str| typed(ty).is_some_and(|kind| !kind.sequence());
    match name {
        _ if crate::const_pow_div_catalog::listed(name) => {
            crate::const_pow_div_catalog::returns(name, inner)
        }
        "len" | "count" | "count_ones" | "count_zeros" | "leading_zeros" | "trailing_zeros"
        | "ilog2" | "leading_ones" | "trailing_ones" | "ilog10" | "ilog" => Some("u32".into()),
        "to_le_bytes" | "to_be_bytes" | "abs_diff" if sequence => None,
        "to_le_bytes" | "to_be_bytes" => Some("[u8; _]".into()),
        "to_ascii_uppercase" | "to_ascii_lowercase" if kind.ascii() => same(),
        "set" | "swap" | "fill" if sequence => same(),
        "abs_diff" => Some(
            match inner {
                "i8" | "u8" => "u8",
                "i16" | "u16" => "u16",
                "i64" | "u64" => "u64",
                _ => "u32",
            }
            .into(),
        ),
        "rotate_left" | "rotate_right" | "min" | "max" if !sequence => same(),
        "sort" if sequence => element(inner)
            .filter(|item| *item == UNKNOWN || scalar(item))
            .and_then(|_| same()),
        "rotate_left" | "rotate_right" | "reverse" | "concat" | "slice" | "take" | "repeat"
        | "skip"
            if sequence =>
        {
            same()
        }
        "split_at" if sequence => Some(format!("({inner}, {inner})")),
        "split_first" if sequence => Some(format!("({}, {inner})", element(inner)?)),
        "split_last" if sequence => Some(format!("({inner}, {})", element(inner)?)),
        "unsigned_abs" if kind == Receiver::Signed => Some(inner.trim().replacen('i', "u", 1)),
        "saturating_abs" | "saturating_neg" if kind == Receiver::Signed => same(),
        "wrapping_abs" if kind == Receiver::Signed => same(),
        "overflowing_abs" if kind == Receiver::Signed => Some(format!("({inner}, bool)")),
        "wrapping_abs" | "overflowing_abs" => None,
        "transpose" if sequence => transposed(inner),
        "carrying_add" | "borrowing_sub" | "widening_mul" | "carrying_mul"
            if kind == Receiver::Signed =>
        {
            None
        }
        "widening_mul" | "carrying_mul" if !sequence => Some(format!("({inner}, {inner})")),
        "overflowing_add" | "overflowing_sub" | "overflowing_mul" | "overflowing_neg"
        | "carrying_add" | "borrowing_sub" | "overflowing_shl" | "overflowing_shr"
            if !sequence =>
        {
            Some(format!("({inner}, bool)"))
        }
        "chunks" | "windows" if sequence => Some(format!("[[{}; _]; _]", element(inner)?)),
        "flatten" if sequence => element(inner)
            .filter(|item| item.starts_with('['))
            .or(Some("[?; _]"))
            .map(str::to_owned),
        "enumerate" | "zip" if sequence => Some(format!("[{UNKNOWN}; _]")),
        "first" | "last" if sequence => element(inner).map(str::to_owned),
        "min" | "max" if sequence => element(inner).filter(scalar).map(str::to_owned),
        "sum" | "product" if sequence && inner != BYTES => {
            element(inner).filter(scalar).map(str::to_owned)
        }
        "clamp" | "pow" | "abs" | "signum" | "reverse_bits" | "swap_bytes"
        | "next_power_of_two" | "wrapping_add" | "wrapping_sub" | "wrapping_mul"
        | "wrapping_neg" | "saturating_add" | "saturating_sub" | "saturating_mul" | "div_ceil"
        | "next_multiple_of" | "midpoint" | "isqrt" | "div_euclid" | "rem_euclid"
        | "wrapping_shl" | "wrapping_shr" | "unbounded_shl" | "unbounded_shr"
            if !sequence =>
        {
            same()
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
) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    let mut nesting = 0usize;
    let mut angles = 0usize;
    let mut cast = None;
    let mut negate = false;
    for index in start..end {
        let text = tokens[index].text.as_str();
        match text {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "<" if index > 0 && tokens[index - 1].text == "::" => angles += 1,
            ">" if angles > 0 => angles -= 1,
            _ if nesting > 0 || angles > 0 => {}
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => {
                return Some("bool".into());
            }
            "!" => negate = true,
            "," | ";" => return None,
            _ if tokens[index].matches_terminal("as") => cast = Some(index),
            _ => {}
        }
    }
    if let Some(cast) = cast {
        return Some(
            tokens[cast + 1..end]
                .iter()
                .map(|t| t.text.as_str())
                .collect(),
        );
    }
    if negate {
        return Some("bool".into());
    }
    at(
        doc,
        end.checked_sub(1).filter(|e| *e >= start)?,
        offset,
        depth,
    )
}

fn named(doc: &Analysis, base: usize, offset: usize, depth: usize) -> Option<String> {
    let ty = written(doc, base, offset, depth)?;
    let hit = doc.resolve(0, base)?;
    doc.expanded(hit.file, hit.symbol.selection.start, &ty)
}

fn written(doc: &Analysis, base: usize, offset: usize, depth: usize) -> Option<String> {
    let hit = doc.resolve(0, base)?;
    let symbol = hit.symbol;
    if !constant(doc, symbol, offset) {
        return None;
    }
    if let Some(shape) = crate::const_pattern_shape::shape(doc, hit.file, symbol, depth) {
        return shape;
    }
    if let Some(ty) = fixed(doc, hit.file, symbol) {
        return Some(ty);
    }
    let fallback = textual(doc, hit.file, symbol);
    if fallback.is_none()
        && let Some(ty) = symbol.scalar.as_deref()
    {
        let tuple = (ty == "word")
            .then(|| value(doc, hit.file, symbol, base, offset, depth))
            .flatten()
            .filter(|ty| ty.starts_with('('));
        return match tuple {
            None if ty == "word" && compound(symbol) => None,
            tuple => Some(tuple.unwrap_or_else(|| ty.to_owned())),
        };
    }
    let record = fallback.is_none() && symbol.struct_type.is_some();
    if let Some(kind) =
        value(doc, hit.file, symbol, base, offset, depth).filter(|ty| !record || series(ty))
    {
        return Some(kind);
    }
    if record {
        return None;
    }
    match fallback {
        Some(kind) => Some(plain(kind)),
        None => doc.scalar_type(hit.file, symbol).map(str::to_owned),
    }
}
