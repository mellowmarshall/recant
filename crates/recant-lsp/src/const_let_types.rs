use crate::analysis::Analysis;
use crate::const_array_shape::{annotates, member};
use crate::const_let_methods::{
    BYTES, UNTYPED, ascii, fits, item, merge, resized, returns, signed, stores, typed,
};
use crate::const_receiver::{opener, operand};
use crate::let_annotation::spaced;
use crate::symbols::{Class, Symbol};
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

type Shape = Option<Option<String>>;

pub(crate) const PREDICATES: [&str; 8] = ["==", "!=", "<", ">", "<=", ">=", "&&", "||"];

pub(crate) fn composite(doc: &Analysis, start: usize, end: usize) -> Shape {
    let tokens = tokens(doc);
    let ops = top_level(tokens, start, end)?;
    let shape = if predicate(tokens, &ops) {
        Some("bool".into())
    } else if ops.iter().any(|o| tokens[*o].matches_terminal("as")) {
        return None;
    } else if ops.is_empty() {
        expression(doc, start, end, 32)?
    } else if ops.iter().all(|o| arithmetic(&tokens[*o])) {
        scalar(doc, start, end, 32)
    } else {
        return None;
    };
    Some(shape.and_then(|ty| {
        if ty == UNTYPED {
            return signless(doc, 0, start, end, 16).then(|| "u32".into());
        }
        (!ty.contains('{') && annotates(doc, tokens[start].span.start, &ty)).then_some(ty)
    }))
}

pub(crate) fn signless(
    doc: &Analysis,
    file: usize,
    start: usize,
    end: usize,
    depth: usize,
) -> bool {
    let Some(depth) = depth.checked_sub(1) else {
        return false;
    };
    let tokens = &doc.graph.files[file].tokens;
    (start..end).all(|index| {
        let token = &tokens[index];
        if token.text == "-" || matches!(token.kind, Kind::WideNumber(_)) {
            return false;
        }
        if token.kind != Kind::Identifier || index > start && tokens[index - 1].text == "." {
            return true;
        }
        let Some(hit) = doc.resolve(file, index) else {
            return true;
        };
        let value = hit.symbol.initializer.as_ref().filter(|n| {
            hit.symbol.scalar.is_none()
                && matches!(n.rule, Rule::Expression | Rule::ConstLet)
                && (hit.file != file || n.end <= index)
        });
        value.is_none_or(|n| signless(doc, hit.file, n.start, n.end, depth))
    })
}

fn tokens(doc: &Analysis) -> &[Token] {
    &doc.graph.files[0].tokens
}

fn words(tokens: &[Token]) -> String {
    tokens.iter().map(|t| t.text.as_str()).collect()
}

fn predicate(tokens: &[Token], ops: &[usize]) -> bool {
    ops.iter()
        .any(|o| PREDICATES.contains(&tokens[*o].text.as_str()))
}

fn top_level(tokens: &[Token], start: usize, end: usize) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut nesting = 0usize;
    let mut angles = 0usize;
    let mut signed = false;
    for index in start..end {
        let token = &tokens[index];
        let unary = index == start || signed || found.last() == Some(&(index - 1));
        signed = false;
        match token.text.as_str() {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "<" if index > 0 && tokens[index - 1].text == "::" => angles += 1,
            ">" if angles > 0 => angles -= 1,
            "." | "::" => {}
            _ if nesting > 0 || angles > 0 => {}
            "-" | "!" | "~" if unary => signed = true,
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

fn arithmetic(token: &Token) -> bool {
    matches!(
        token.text.as_str(),
        "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"
    )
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
    let tokens = tokens(doc);
    if end <= start || !top_level(tokens, start, end)?.is_empty() {
        return None;
    }
    let sign = tokens[start].text.as_str();
    if !matches!(sign, "-" | "!" | "~") {
        return tail(doc, start, end - 1, depth);
    }
    if sign == "!" {
        return Some(Some("bool".into()));
    }
    let inner = element(doc, start + 1, end, depth)?;
    let ok = match sign {
        "~" => inner == UNTYPED || signed(&inner) || matches!(inner.as_str(), "u32" | "u64"),
        _ => inner == UNTYPED || signed(&inner),
    };
    Some(ok.then_some(inner))
}

fn tail(doc: &Analysis, start: usize, last: usize, depth: usize) -> Shape {
    let tokens = tokens(doc);
    let token = &tokens[last];
    match token.text.as_str() {
        "]" => {
            let open = opener(tokens, last)?;
            if open > start && operand(&tokens[open - 1]) {
                let plain = top_level(tokens, open + 1, last)?
                    .iter()
                    .all(|o| !matches!(tokens[*o].text.as_str(), "," | ".." | "..="));
                let outer = element(doc, start, open, depth).filter(|_| plain);
                return Some(outer.and_then(|ty| item(&ty).map(str::to_owned)));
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
        "MIN" | "MAX" if last > start && tokens[last - 1].text == "::" => {
            associated(tokens, start, last)
        }
        "BITS" | "BYTES" if last > start && tokens[last - 1].text == "::" => {
            Some(associated(tokens, start, last)?.map(|_| "u32".into()))
        }
        _ if token.kind == Kind::ByteString => Some(Some(BYTES.into())),
        _ if token.kind == Kind::Identifier && (last == start || tokens[last - 1].text != ".") => {
            named(doc, last, depth)
        }
        _ if last > start && tokens[last - 1].text == "." => {
            let Kind::Number(index) = token.kind else {
                return Some(field_type(doc, last, depth));
            };
            let outer = element(
                doc,
                start,
                last.checked_sub(1).filter(|_| last >= start + 2)?,
                depth,
            );
            Some(outer.and_then(|pair| member(&pair, index as usize).map(str::to_owned)))
        }
        _ => None,
    }
}

fn field_type(doc: &Analysis, last: usize, depth: usize) -> Option<String> {
    let hit = doc.resolve(0, last)?;
    if hit.symbol.class == Class::Array && hit.symbol.owner.is_some() {
        return crate::const_array_shape::declared(doc, hit.file, hit.symbol);
    }
    if hit.symbol.class != Class::Field {
        return None;
    }
    if let Some(shape) = named(doc, last, depth) {
        return shape;
    }
    let ty = doc.scalar_type(hit.file, hit.symbol)?;
    Some(if ty == "word" { UNTYPED } else { ty }.to_owned())
}

fn named(doc: &Analysis, index: usize, depth: usize) -> Shape {
    let hit = doc.resolve(0, index)?;
    let symbol = hit.symbol;
    if let Some(shape) = crate::const_pattern_shape::shape(doc, hit.file, symbol, depth) {
        return Some(shape);
    }
    if let Some(ty) = symbol.scalar.as_deref() {
        if matches!(ty.chars().next(), Some('[' | '(')) {
            return Some(doc.spelled(hit.file, &spaced(ty)));
        }
        return (symbol.class == Class::Const).then(|| constant(doc, hit.file, symbol, depth));
    }
    if hit.file != 0
        && symbol.class == Class::Const
        && let Some(ty) = crate::foreign_types::scalar(doc, hit.file, symbol, depth)
    {
        return Some(Some(ty));
    }
    let value = symbol
        .initializer
        .as_ref()
        .filter(|n| hit.file == 0 && n.rule == Rule::Expression && n.end <= index);
    let inferred = value.and_then(|n| expression(doc, n.start, n.end, depth));
    if let Some(Some(ty)) = &inferred
        && ty.starts_with('[')
    {
        return inferred;
    }
    if let Some(ty) = symbol.struct_type.as_deref()
        && !ty.starts_with('$')
    {
        let ty = ty.strip_prefix("type ").unwrap_or(ty);
        return Some(doc.spelled(hit.file, ty.strip_prefix("enum ").unwrap_or(ty)));
    }
    let value = value?;
    inferred
        .or_else(|| symbol.struct_type.is_some().then_some(None))
        .or_else(|| truth(doc, value.start, value.end, depth).then(|| Some("bool".into())))
}

fn truth(doc: &Analysis, start: usize, end: usize, depth: usize) -> bool {
    scalar(doc, start, end, depth).as_deref() == Some("bool")
}

pub(crate) fn boolean(doc: &Analysis, file: usize, symbol: &Symbol) -> bool {
    let local = file == 0 && symbol.class == Class::Variable && symbol.scalar.is_none();
    let value = symbol
        .initializer
        .as_ref()
        .filter(|n| local && n.rule == Rule::Expression);
    value.is_some_and(|n| {
        crate::const_receiver::constant(doc, symbol, symbol.selection.start)
            && element(doc, n.start, n.end, 32).as_deref() == Some("bool")
    })
}

fn constant(doc: &Analysis, file: usize, symbol: &Symbol, depth: usize) -> Option<String> {
    let ty = symbol.scalar.as_deref()?;
    if file != 0 {
        return crate::foreign_types::scalar(doc, file, symbol, depth);
    }
    if ty != "word" {
        return (ty == "bool" || typed(ty)).then(|| ty.to_owned());
    }
    let value = symbol.initializer.as_ref()?;
    let (start, end) = (value.start, value.end);
    let tokens = tokens(doc);
    let ops = top_level(tokens, start, end)?;
    if predicate(tokens, &ops) {
        return Some("bool".into());
    }
    match expression(doc, start, end, depth) {
        Some(shape) => shape,
        None => scalar(doc, start, end, depth),
    }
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
        if matches!(ty.chars().next(), Some('[' | '(')) {
            return Some(doc.spelled(hit.file, &spaced(ty)));
        }
        let record = hit.symbol.struct_type.as_deref()?;
        doc.resolve_record(hit.file, hit.symbol.selection.start, record, false)?;
        let record = record.strip_prefix("type ").unwrap_or(record);
        let named = ty
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == ':');
        let shown = if named && ty != "Self" { ty } else { record };
        return Some(doc.spelled(hit.file, shown));
    }
    if matches!(
        tokens[callee].text.as_str(),
        "from_le_bytes" | "from_be_bytes"
    ) {
        return associated(tokens, start, callee);
    }
    if callee < start + 2 || tokens[callee - 1].text != "." {
        return None;
    }
    let method = tokens[callee].text.as_str();
    let receiver = element(doc, start, callee - 1, depth)
        .filter(|_| !(ascii(method) && byte_read(doc, start, callee - 2, depth)))
        .map(|shape| crate::const_byte_splits::sized(doc, start, callee - 1, method, shape));
    if matches!(method, "repeat" | "skip" | "split_at") {
        return Some(
            receiver.and_then(|shape| resized(method, &turbofish(tokens, callee)?.text, &shape)),
        );
    }
    let commas: Vec<usize> = top_level(tokens, open + 1, close)?
        .into_iter()
        .filter(|c| tokens[*c].text == ",")
        .collect();
    let parts = split(open + 1, close, &commas);
    let args: Vec<_> = parts
        .iter()
        .map(|&(s, e)| element(doc, s, e, depth))
        .collect();
    let plain = parts
        .last()
        .is_some_and(|&(s, e)| signless(doc, 0, s, e, 16));
    let character = parts
        .last()
        .is_some_and(|&(s, e)| e == s + 1 && matches!(tokens[s].kind, Kind::Character(_)));
    let value = match args.last() {
        _ if character => Some(UNTYPED),
        value => value.and_then(Option::as_deref),
    };
    Some(
        receiver
            .filter(|ty| stores(method, ty, value, plain))
            .and_then(|ty| returns(method, &ty, &args)),
    )
}

fn byte_read(doc: &Analysis, start: usize, last: usize, depth: usize) -> bool {
    let tokens = tokens(doc);
    tokens[last].text == "]"
        && opener(tokens, last)
            .is_some_and(|open| element(doc, start, open, depth).as_deref() == Some(BYTES))
}

fn associated(tokens: &[Token], start: usize, name: usize) -> Shape {
    let owner = name.checked_sub(2).filter(|owner| *owner >= start)?;
    (tokens[name - 1].text == "::" && typed(&tokens[owner].text))
        .then(|| Some(tokens[owner].text.clone()))
}

fn turbofish(tokens: &[Token], callee: usize) -> Option<&Token> {
    let [colons, open, count, close] = tokens.get(callee + 1..callee + 5)? else {
        return None;
    };
    (colons.text == "::" && open.text == "<" && close.text == ">").then_some(count)
}

fn scalar(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    let depth = depth.checked_sub(1)?;
    let tokens = tokens(doc);
    let ops = top_level(tokens, start, end)?;
    if predicate(tokens, &ops) {
        return Some("bool".into());
    }
    if let Some(cast) = ops.last().filter(|c| tokens[**c].matches_terminal("as")) {
        return Some(words(&tokens[cast + 1..end]));
    }
    if !ops.is_empty() {
        let parts = split(start, end, &ops).into_iter();
        return ops
            .iter()
            .all(|o| arithmetic(&tokens[*o]))
            .then(|| merge(parts.map(|(s, e)| element(doc, s, e, depth))))?;
    }
    match &tokens[start..end] {
        [word] if matches!(word.text.as_str(), "true" | "false") => Some("bool".into()),
        [number] if matches!(number.kind, Kind::Number(_) | Kind::WideNumber(_)) => {
            Some(UNTYPED.into())
        }
        [.., dot, _] if dot.text == "." => {
            let hit = doc.resolve(0, end - 1)?;
            let ty = doc.scalar_type(hit.file, hit.symbol)?;
            Some(if ty == "word" { UNTYPED } else { ty }.to_owned())
        }
        [word] if word.kind == Kind::Identifier => {
            let hit = doc.resolve(0, start)?;
            let ty = doc.scalar_type(hit.file, hit.symbol)?;
            Some(if ty == "word" { UNTYPED } else { ty }.to_owned())
        }
        [open, ..] if open.text == "(" && opener(tokens, end - 1) == Some(start) => {
            scalar(doc, start + 1, end - 1, depth)
        }
        [.., close] if close.text == ")" => {
            let open = opener(tokens, end - 1)?;
            let hit = doc.resolve(0, crate::const_generics::callee(tokens, open)?)?;
            let ty = hit.symbol.scalar.as_deref()?;
            (hit.symbol.class == Class::ConstFunction).then(|| spaced(ty))
        }
        _ => None,
    }
}

pub(crate) fn element(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    let ty = match expression(doc, start, end, depth) {
        Some(shape) => shape,
        None => scalar(doc, start, end, depth),
    }?;
    let offset = tokens(doc).get(start)?.span.start;
    match doc.expanded(0, offset, &ty) {
        Some(full) if full != ty => Some(spaced(&full.replace("; ", ";").replace(", ", ","))),
        Some(_) => Some(ty),
        None => None,
    }
}

fn unify(
    doc: &Analysis,
    start: usize,
    end: usize,
    types: impl IntoIterator<Item = Option<String>>,
) -> Option<String> {
    let ty = merge(types)?;
    if ty != UNTYPED {
        return Some(ty);
    }
    signless(doc, 0, start, end, 16).then(|| "u32".into())
}

pub(crate) fn field(doc: &Analysis, start: usize, end: usize, depth: usize) -> Option<String> {
    unify(doc, start, end, [element(doc, start, end, depth)])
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
        let ty = unify(doc, start, semi, [element(doc, start, semi, depth)])?;
        let length = &tokens[semi + 1..end];
        return matches!(length, [n] if matches!(n.kind, Kind::Number(_)))
            .then(|| format!("[{ty}; {}]", words(length)));
    }
    let parts = split(start, end, &marks(","));
    if parts.is_empty() || tokens[start..end].iter().any(|t| t.matches_terminal("for")) {
        return None;
    }
    let types: Vec<_> = parts
        .iter()
        .map(|&(s, e)| element(doc, s, e, depth))
        .collect();
    let merged = merge(types.iter().cloned())?;
    let ty = if merged == UNTYPED {
        signless(doc, 0, start, end, 16).then(|| "u32".into())?
    } else {
        let valid = parts.iter().zip(&types).all(|(&(s, e), inferred)| {
            inferred.as_deref() != Some(UNTYPED) || fits(tokens, s, e, &merged)
        });
        if !valid {
            return None;
        }
        merged
    };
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
        .map(|(s, e)| field(doc, s, e, depth))
        .collect::<Option<Vec<_>>>()?;
    Some(format!("({})", fields.join(", ")))
}
