use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::symbols::Class;

pub(crate) fn find(doc: &Analysis, offset: usize) -> Json {
    signature(doc, offset).unwrap_or(Json::Null)
}

fn signature(doc: &Analysis, offset: usize) -> Option<Json> {
    arguments(&doc.graph.files[0].text, offset)?
        .into_iter()
        .find_map(|(open, active, generic)| {
            if generic {
                turbofish(doc, open, active)
            } else {
                call(doc, open, active)
            }
        })
}

fn turbofish(doc: &Analysis, open: usize, active: usize) -> Option<Json> {
    let tokens = &doc.graph.files[0].tokens;
    let open = tokens
        .iter()
        .position(|token| token.span.start == open && token.text == "<")?;
    let callee = open.checked_sub(2)?;
    if tokens[open - 1].text != "::" || doc.resolve(0, callee).is_some() {
        return None;
    }
    crate::const_builtins::turbofish(doc, callee, active)
}

fn call(doc: &Analysis, open: usize, active: usize) -> Option<Json> {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let open = tokens
        .iter()
        .position(|token| token.span.start == open && token.text == "(")?;
    let callee = crate::const_generics::callee(tokens, open)?;
    if let Some(help) = crate::scalar_constructors::signature(tokens, callee, active) {
        return Some(help);
    }
    let Some(hit) = doc.resolve(0, callee) else {
        return crate::const_builtins::signature(doc, callee, active);
    };
    if !matches!(hit.symbol.class, Class::Procedure | Class::ConstFunction)
        || (hit.file == 0 && hit.symbol.selection == tokens[callee].span)
    {
        return None;
    }
    let declaration = &doc.graph.files[hit.file];
    let span = hit.symbol.signature;
    let label = declaration.text.get(span.start..span.end)?.trim();
    let (head, mut params, tail) = parameters(label)?;
    let dotted = callee > 0 && tokens[callee - 1].text == ".";
    if dotted && !params.is_empty() {
        params.remove(0);
    }
    let label = if dotted {
        format!("{head}({}{tail}", params.join(", "))
    } else {
        label.to_owned()
    };
    Some(object([
        (
            "signatures",
            Json::Array(vec![object([
                ("label", string(label)),
                (
                    "parameters",
                    Json::Array(
                        params
                            .into_iter()
                            .map(|p| object([("label", string(p))]))
                            .collect(),
                    ),
                ),
            ])]),
        ),
        ("activeSignature", number(0)),
        ("activeParameter", number(active)),
    ]))
}

fn arguments(text: &str, offset: usize) -> Option<Vec<(usize, usize, bool)>> {
    let code = punctuation(text, offset)?;
    let mut stack = Vec::new();
    let mut commas = 0;
    let mut calls = Vec::new();
    for (at, ch) in code.into_iter().rev() {
        match ch {
            ')' => stack.push('('),
            ']' => stack.push('['),
            '}' => stack.push('{'),
            '>' => stack.push('<'),
            '(' | '[' | '{' if stack.is_empty() => {
                if ch == '(' {
                    calls.push((at, commas, false));
                }
                commas = 0;
            }
            '<' if stack.is_empty() => {
                calls.push((at, commas, true));
                commas = 0;
            }
            '(' | '[' | '{' | '<' => {
                if stack.pop() != Some(ch) {
                    break;
                }
            }
            ',' if stack.is_empty() => commas += 1,
            ';' if stack.is_empty() => break,
            _ => {}
        }
    }
    Some(calls)
}

fn punctuation(text: &str, offset: usize) -> Option<Vec<(usize, char)>> {
    let mut chars = text[..offset].char_indices().peekable();
    let mut quote = None;
    let mut comment = false;
    let mut generic = 0usize;
    let mut code = Vec::new();
    while let Some((at, ch)) = chars.next() {
        if comment {
            comment = !matches!(ch, '\n' | '\r');
        } else if let Some(end) = quote {
            if ch == '\\' {
                chars.next();
            } else if ch == end {
                quote = None;
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch == '/' && chars.peek().is_some_and(|(_, c)| *c == '/') {
            chars.next();
            comment = true;
        } else {
            match ch {
                '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' => code.push((at, ch)),
                '<' if text[..at].ends_with("::") => {
                    generic += 1;
                    code.push((at, ch));
                }
                '>' if generic > 0 => {
                    generic -= 1;
                    code.push((at, ch));
                }
                _ => {}
            }
        }
    }
    (quote.is_none() && !comment).then_some(code)
}

pub(crate) fn names(label: &str) -> Vec<Option<&str>> {
    let Some((_, params, _)) = parameters(label) else {
        return Vec::new();
    };
    params
        .into_iter()
        .map(|param| {
            let name = param.split_once(':').map_or(param, |(name, _)| name).trim();
            let name = name.strip_prefix("mut ").map_or(name, str::trim);
            let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
            (plain && name != "_").then_some(name)
        })
        .collect()
}

fn parameters(label: &str) -> Option<(&str, Vec<&str>, &str)> {
    let tokens = recant_syntax::lexer::lex(label).tokens;
    let open = tokens.iter().position(|t| t.text == "(")?;
    let start = tokens[open].span.end;
    let mut previous = start;
    let mut stack = Vec::new();
    let mut params = Vec::new();
    for token in &tokens[open + 1..] {
        match token.text.as_str() {
            ")" if stack.is_empty() => {
                let last = label[previous..token.span.start].trim();
                if !last.is_empty() {
                    params.push(last);
                }
                return Some((&label[..start - 1], params, &label[token.span.start..]));
            }
            "," if stack.is_empty() => {
                params.push(label[previous..token.span.start].trim());
                previous = token.span.end;
            }
            "(" | "[" | "{" | "<" => stack.push(token.text.as_str()),
            ")" | "]" | "}" | ">" => {
                stack.pop()?;
            }
            ">>" if stack.last() == Some(&"<") => {
                stack.pop()?;
                if stack.last() == Some(&"<") {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
    None
}
