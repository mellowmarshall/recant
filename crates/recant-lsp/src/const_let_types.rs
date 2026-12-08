use crate::analysis::Analysis;
use crate::const_receiver::{opener, operand};
use crate::let_annotation::spaced;
use crate::symbols::Class;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

type Shape = Option<Option<String>>;

const UNTYPED: &str = "{integer}";

pub(crate) fn composite(doc: &Analysis, start: usize, end: usize) -> Shape {
    expression(doc, start, end, 32)
}

fn tokens(doc: &Analysis) -> &[Token] {
    &doc.graph.files[0].tokens
}

fn words(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.text.as_str()).collect()
}

fn top_level(tokens: &[Token], start: usize, end: usize) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut nesting = 0usize;
    let mut angles = 0usize;
    for index in start..end {
        let token = &tokens[index];
        let unary = index == start || found.last() == Some(&(index - 1));
        match token.text.as_str() {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "<" if index > 0 && tokens[index - 1].text == "::" => angles += 1,
            ">" if angles > 0 => angles -= 1,
            "." | "::" => {}
            _ if nesting > 0 || angles > 0 => {}
            "-" | "!" if unary => {}
            _ if token.matches_terminal("as") => found.push(index),
            text if token.kind == Kind::Terminal
                && !text.chars().all(|c| c.is_alphanumeric() || c == '_') =>
            {
                found.push(index)
            }
            _ => {}
        }
    }
    Some(found)
}

fn split(start: usize, end: usize, commas: &[usize]) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut from = start;
    for comma in commas {
        parts.push((from, *comma));
        from = comma + 1;
    }
    if from < end {
        parts.push((from, end));
    }
    parts
}

fn expression(doc: &Analysis, start: usize, end: usize, depth: usize) -> Shape {
    let depth = depth.checked_sub(1)?;
    if end <= start || !top_level(tokens(doc), start, end)?.is_empty() {
        return None;
    }
    tail(doc, start, end - 1, depth)
}

fn tail(doc: &Analysis, start: usize, last: usize, depth: usize) -> Shape {
    let tokens = tokens(doc);
    let token = &tokens[last];
    match token.text.as_str() {
        "]" => {
            let open = opener(tokens, last)?;
            if open > start && operand(&tokens[open - 1]) {
                let outer = tail(doc, start, open - 1, depth)??;
                let inner = outer.strip_prefix('[')?.rsplit_once(';')?.0.trim();
                return matches!(inner.chars().next(), Some('[' | '('))
                    .then(|| Some(inner.to_owned()));
            }
            Some(array(doc, open + 1, last, depth))
        }
        ")" => call(doc, start, last, depth),
        "}" => {
            let open = opener(tokens, last)?;
            let name = open.checked_sub(1)?;
            let hit = doc.resolve(0, name)?;
            if !matches!(hit.symbol.class, Class::Struct | Class::TypeAlias) {
                return None;
            }
            let mut first = name;
            while first >= start + 2 && tokens[first - 1].text == "::" {
                first -= 2;
            }
            Some(Some(words(&tokens[first..open])))
        }
        _ if token.kind == Kind::ByteString => Some(None),
        _ if token.kind == Kind::Identifier && (last == start || tokens[last - 1].text != ".") => {
            named(doc, last, depth)
        }
        _ => None,
    }
}

fn named(doc: &Analysis, index: usize, depth: usize) -> Shape {
    let hit = doc.resolve(0, index)?;
    let symbol = hit.symbol;
    if let Some(ty) = symbol.scalar.as_deref() {
        return matches!(ty.chars().next(), Some('[' | '(')).then(|| Some(spaced(ty)));
    }
    if let Some(ty) = symbol.struct_type.as_deref()
        && !ty.starts_with('$')
    {
        let ty = ty.strip_prefix("type ").unwrap_or(ty);
        return Some(Some(ty.strip_prefix("enum ").unwrap_or(ty).to_owned()));
    }
    let value = symbol
        .initializer
        .as_ref()
        .filter(|n| hit.file == 0 && n.rule == Rule::Expression && n.end <= index)?;
    expression(doc, value.start, value.end, depth)
        .or_else(|| symbol.struct_type.is_some().then_some(None))
}

fn call(doc: &Analysis, start: usize, close: usize, depth: usize) -> Shape {
    let tokens = tokens(doc);
    let open = opener(tokens, close)?;
    if open == start || !operand(&tokens[open - 1]) && tokens[open - 1].text != ">" {
        let commas: Vec<usize> = top_level(tokens, open + 1, close)?
            .into_iter()
            .filter(|c| tokens[*c].text == ",")
            .collect();
        if commas.is_empty() {
            return expression(doc, open + 1, close, depth);
        }
        return Some(tuple(doc, open + 1, close, &commas, depth));
    }
    let callee = crate::const_generics::callee(tokens, open)?;
    if let Some(hit) = doc.resolve(0, callee) {
        let ty = hit
            .symbol
            .scalar
            .as_deref()
            .filter(|_| hit.symbol.class == Class::ConstFunction)?;
        return matches!(ty.chars().next(), Some('[' | '(')).then(|| Some(spaced(ty)));
    }
    if callee < start + 2 || tokens[callee - 1].text != "." {
        return None;
    }
    let base = tail(doc, start, callee - 2, depth);
    match (tokens[callee].text.as_str(), base) {
        ("to_le_bytes" | "to_be_bytes", None) => {
            let width = match scalar(doc, start, callee - 1)?.as_str() {
                "u8" | "i8" => 1,
                "u16" | "i16" => 2,
                "u64" | "i64" => 8,
                _ => 4,
            };
            Some(Some(format!("[u8; {width}]")))
        }
        ("reverse" | "sort" | "rotate_left" | "rotate_right", Some(shape)) => Some(shape),
        ("repeat", Some(Some(shape))) => Some(repeated(tokens, callee, &shape)),
        (
            "len" | "count" | "contains" | "starts_with" | "ends_with" | "is_sorted" | "sum"
            | "product" | "min" | "max" | "first" | "last",
            Some(_),
        ) => None,
        (_, Some(_)) => Some(None),
        (_, None) => None,
    }
}

fn repeated(tokens: &[Token], callee: usize, shape: &str) -> Option<String> {
    let [colons, open, count, close] = tokens.get(callee + 1..callee + 5)? else {
        return None;
    };
    if colons.text != "::" || open.text != "<" || close.text != ">" {
        return None;
    }
    let (element, length) = shape
        .strip_prefix('[')?
        .strip_suffix(']')?
        .rsplit_once(';')?;
    let total = length
        .trim()
        .parse::<u32>()
        .ok()?
        .checked_mul(count.text.parse().ok()?)?;
    (total > 0).then(|| format!("[{}; {total}]", element.trim()))
}

fn same_width(method: &str) -> bool {
    matches!(
        method,
        "wrapping_add"
            | "wrapping_sub"
            | "wrapping_mul"
            | "wrapping_neg"
            | "saturating_add"
            | "saturating_sub"
            | "saturating_mul"
            | "div_ceil"
            | "next_multiple_of"
            | "midpoint"
            | "isqrt"
    )
}

fn scalar(doc: &Analysis, start: usize, end: usize) -> Option<String> {
    let tokens = tokens(doc);
    let ops = top_level(tokens, start, end)?;
    if let Some(cast) = ops.last().filter(|c| tokens[**c].matches_terminal("as")) {
        return Some(words(&tokens[cast + 1..end]));
    }
    match &tokens[start..end] {
        [word] if matches!(word.text.as_str(), "true" | "false") => Some("bool".into()),
        [number] if matches!(number.kind, Kind::Number(_) | Kind::WideNumber(_)) => {
            Some(UNTYPED.into())
        }
        [minus, number] if minus.text == "-" && matches!(number.kind, Kind::Number(_)) => {
            Some(UNTYPED.into())
        }
        [word] if word.kind == Kind::Identifier => {
            let hit = doc.resolve(0, start)?;
            let ty = doc.scalar_type(hit.file, hit.symbol)?;
            Some(if ty == "word" { UNTYPED } else { ty }.to_owned())
        }
        [open, ..] if open.text == "(" && opener(tokens, end - 1) == Some(start) => {
            scalar(doc, start + 1, end - 1)
        }
        [.., close] if close.text == ")" => {
            let name = opener(tokens, end - 1)?.checked_sub(1)?;
            (name >= start + 2 && tokens[name - 1].text == "." && same_width(&tokens[name].text))
                .then(|| scalar(doc, start, name - 1))?
        }
        _ => None,
    }
}

fn element(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    match expression(doc, start, end, depth) {
        Some(shape) => shape,
        None => scalar(doc, start, end),
    }
}

fn unify(types: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let mut known: Option<String> = None;
    for ty in types {
        let ty = ty?;
        if ty == UNTYPED {
            continue;
        }
        if known.as_ref().is_some_and(|k| *k != ty) {
            return None;
        }
        known = Some(ty);
    }
    Some(known.unwrap_or_else(|| "u32".into()))
}

fn array(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    let tokens = tokens(doc);
    let ops = top_level(tokens, start, end)?;
    let marks = |text: &str| -> Vec<usize> {
        ops.iter()
            .copied()
            .filter(|o| tokens[*o].text == text)
            .collect()
    };
    if let [semi] = marks(";")[..] {
        let ty = unify([element(doc, start, semi, depth)])?;
        let length = &tokens[semi + 1..end];
        return matches!(length, [n] if matches!(n.kind, Kind::Number(_)))
            .then(|| format!("[{ty}; {}]", words(length)));
    }
    let parts = split(start, end, &marks(","));
    if parts.is_empty() {
        return None;
    }
    let ty = unify(parts.iter().map(|(s, e)| element(doc, *s, *e, depth)))?;
    Some(format!("[{ty}; {}]", parts.len()))
}

fn tuple(
    doc: &Analysis,
    start: usize,
    end: usize,
    commas: &[usize],
    depth: usize,
) -> Option<String> {
    let fields = split(start, end, commas)
        .into_iter()
        .map(|(s, e)| unify([element(doc, s, e, depth)]))
        .collect::<Option<Vec<_>>>()?;
    Some(format!("({})", fields.join(", ")))
}
