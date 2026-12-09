use crate::analysis::Analysis;
use crate::const_receiver::opener;
use crate::symbols::{Class, Symbol};
use recant_syntax::lexer::{Kind, Token};

pub(crate) fn constant(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    let (start, end) = unannotated(doc, file, symbol)?;
    let tokens = &doc.graph.files[file].tokens;
    if file != 0 {
        return bytes(tokens, start, end).or_else(|| record(tokens, start, end));
    }
    let (start, end) = source(doc, start, end, 16);
    literal(doc, start, end, 16)
        .or_else(|| crate::const_let_types::element(doc, start, end, 32))
        .filter(|ty| !ty.contains('{'))
}

pub(crate) fn shape(doc: &Analysis, start: usize, end: usize) -> Option<String> {
    let (start, end) = source(doc, start, end, 16);
    tuple(doc, start, end, 16)
}

fn unannotated(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<(usize, usize)> {
    let assigned = doc.graph.files[file]
        .text
        .get(symbol.selection.end..symbol.signature.end)?
        .trim_start()
        .starts_with('=');
    let value = symbol.initializer.as_ref()?;
    (symbol.class == Class::Const && assigned && value.end > value.start)
        .then_some((value.start, value.end))
}

fn literal(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    bytes(tokens, start, end)
        .or_else(|| variant(doc, start, end))
        .or_else(|| tuple(doc, start, end, depth))
}

fn tuple(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    let fields = parts(&doc.graph.files[0].tokens, start, end)?
        .into_iter()
        .map(|(from, to)| {
            let (from, to) = source(doc, from, to, depth);
            literal(doc, from, to, depth)
                .or_else(|| crate::const_let_types::field(doc, from, to, 32))
                .filter(|ty| !ty.contains('{'))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(format!("({})", fields.join(", ")))
}

fn bytes(tokens: &[Token], start: usize, end: usize) -> Option<String> {
    let [token] = tokens.get(start..end)? else {
        return None;
    };
    if token.kind != Kind::ByteString {
        return None;
    }
    let length = recant_syntax::decode_byte_string(&token.text)?.len();
    Some(format!("[u8; {length}]"))
}

fn path(tokens: &[Token], start: usize, end: usize) -> usize {
    let mut last = start;
    while last + 2 < end
        && tokens[last].kind == Kind::Identifier
        && tokens[last + 1].text == "::"
        && tokens[last + 2].kind == Kind::Identifier
    {
        last += 2;
    }
    last
}

fn words(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.text.as_str()).collect()
}

fn braced(tokens: &[Token], name: usize, end: usize, opens: &[&str]) -> bool {
    name + 1 < end
        && opens.contains(&tokens[name + 1].text.as_str())
        && opener(tokens, end - 1) == Some(name + 1)
}

fn record(tokens: &[Token], start: usize, end: usize) -> Option<String> {
    let name = path(tokens, start, end);
    (tokens[name].kind == Kind::Identifier && braced(tokens, name, end, &["{"]))
        .then(|| words(&tokens[start..=name]))
}

fn variant(doc: &Analysis, start: usize, end: usize) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    let name = path(tokens, start, end);
    let owner = name.checked_sub(2).filter(|owner| *owner >= start)?;
    if name + 1 != end && !braced(tokens, name, end, &["(", "{"]) {
        return None;
    }
    let is = |index: usize, class: Class| {
        doc.resolve(0, index)
            .is_some_and(|hit| hit.symbol.class == class)
    };
    (is(name, Class::Variant) && is(owner, Class::Enum)).then(|| words(&tokens[start..=owner]))
}

fn source(doc: &Analysis, start: usize, end: usize, depth: usize) -> (usize, usize) {
    let tokens = &doc.graph.files[0].tokens;
    let Some(depth) = depth.checked_sub(1) else {
        return (start, end);
    };
    let next = match &tokens[start..end] {
        [name] if name.kind == Kind::Identifier => doc
            .resolve(0, start)
            .filter(|hit| hit.file == 0)
            .and_then(|hit| unannotated(doc, 0, hit.symbol)),
        [_, .., dot, index] if dot.text == "." => match index.kind {
            Kind::Number(index) => {
                let (from, to) = source(doc, start, end - 2, depth);
                let index = usize::try_from(index).ok();
                parts(tokens, from, to).and_then(|parts| parts.get(index?).copied())
            }
            _ => None,
        },
        _ => None,
    };
    next.map_or((start, end), |(from, to)| source(doc, from, to, depth))
}

fn parts(tokens: &[Token], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let close = end.checked_sub(1).filter(|close| *close > start)?;
    if tokens[start].text != "(" || opener(tokens, close) != Some(start) {
        return None;
    }
    let commas = crate::const_array_shape::commas(tokens, start + 1, close)?;
    let mut from = start + 1;
    let mut spans = Vec::new();
    for comma in commas.iter().copied().chain([close]) {
        if comma > from {
            spans.push((from, comma));
        }
        from = comma + 1;
    }
    (!commas.is_empty()).then_some(spans)
}
