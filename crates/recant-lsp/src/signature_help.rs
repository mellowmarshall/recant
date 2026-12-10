use crate::analysis::{Analysis, Resolved};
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
    if tokens[open - 1].text != "::" {
        return None;
    }
    let Some(hit) = doc.resolve(0, callee).or_else(|| generic_type(doc, callee)) else {
        return crate::const_builtins::turbofish(doc, callee, active);
    };
    if !matches!(
        hit.symbol.class,
        Class::Procedure | Class::ConstFunction | Class::Struct | Class::Enum
    ) || (hit.file == 0 && hit.symbol.selection == tokens[callee].span)
    {
        return None;
    }
    let declaration = &doc.graph.files[hit.file];
    let span = hit.symbol.signature;
    let label = declaration.text.get(span.start..span.end)?.trim();
    let (label, params) = generics(label)?;
    let active = active.min(params.len().saturating_sub(1));
    let comment = crate::doc_comments::for_symbol(declaration, hit.symbol);
    Some(help(label.to_owned(), params, comment, active))
}

fn generic_type(doc: &Analysis, callee: usize) -> Option<Resolved<'_>> {
    let tokens = &doc.graph.files[0].tokens;
    let token = &tokens[callee];
    if callee >= 2
        && tokens[callee - 1].text == "::"
        && (callee < 3 || !matches!(tokens[callee - 3].text.as_str(), "." | "::"))
    {
        let module = doc.module(0, &tokens[callee - 2].text)?;
        return doc.exported_in(module, &token.text, &[Class::Struct, Class::Enum]);
    }
    if callee > 0 && matches!(tokens[callee - 1].text.as_str(), "." | "::") {
        return None;
    }
    [Class::Struct, Class::Enum]
        .into_iter()
        .find_map(|class| doc.named(0, token.span.start, &token.text, Some(class)))
}

fn generics(label: &str) -> Option<(&str, Vec<&str>)> {
    let tokens = recant_syntax::lexer::lex(label).tokens;
    let header = tokens
        .iter()
        .position(|t| matches!(t.text.as_str(), "(" | "{" | "="))
        .unwrap_or(tokens.len());
    let open = tokens[..header].iter().position(|t| t.text == "<")?;
    let label = if tokens.get(header).is_some_and(|t| t.text == "{") {
        label[..tokens[header].span.start].trim_end()
    } else {
        label
    };
    let mut previous = tokens[open].span.end;
    let mut depth = 0usize;
    let mut params = Vec::new();
    for token in &tokens[open + 1..] {
        match token.text.as_str() {
            ">" if depth == 0 => {
                let last = label.get(previous..token.span.start)?.trim();
                if !last.is_empty() {
                    params.push(last);
                }
                return (!params.is_empty()).then_some((label, params));
            }
            "," if depth == 0 => {
                params.push(label.get(previous..token.span.start)?.trim());
                previous = token.span.end;
            }
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

fn help(label: String, params: Vec<&str>, comment: Option<String>, active: usize) -> Json {
    let mut signature = vec![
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
    ];
    if let Some(comment) = comment {
        signature.push((
            "documentation",
            object([("kind", string("markdown")), ("value", string(comment))]),
        ));
    }
    object([
        (
            "signatures",
            Json::Array(vec![Json::Object(
                signature
                    .into_iter()
                    .map(|(key, value)| (key.into(), value))
                    .collect(),
            )]),
        ),
        ("activeSignature", number(0)),
        ("activeParameter", number(active)),
    ])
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
    let method = dotted && params.first().is_some_and(|param| is_self(param));
    if method {
        params.remove(0);
    }
    let label = if method {
        format!("{head}({}{tail}", params.join(", "))
    } else {
        label.to_owned()
    };
    let comment = crate::doc_comments::for_symbol(declaration, hit.symbol);
    Some(help(label, params, comment, active))
}

fn is_self(param: &str) -> bool {
    let rest = param.trim();
    let rest = rest.strip_prefix('&').map_or(rest, str::trim_start);
    let rest = rest
        .strip_prefix("mut")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .map_or(rest, str::trim_start);
    rest == "self"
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
    let mut stack = Vec::new();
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
                '(' | '[' | '{' => {
                    stack.push(ch);
                    code.push((at, ch));
                }
                ')' | ']' | '}' => {
                    let opener = match ch {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    if stack.last() == Some(&opener) {
                        stack.pop();
                    }
                    code.push((at, ch));
                }
                ',' | ';' => code.push((at, ch)),
                '<' if text[..at].trim_end().ends_with("::") => {
                    stack.push(ch);
                    code.push((at, ch));
                }
                '>' if stack.last() == Some(&'<') => {
                    stack.pop();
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
