use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

pub(crate) const INDEXED: &str = "[]";

pub(crate) fn record_type(tokens: &[Token], node: &Cst) -> Option<String> {
    if node.rule == Rule::ModernTupleType {
        return Some(crate::tuple_symbols::key(node));
    }
    if node.rule == Rule::ModernNamedType {
        let id = node.kids.iter().find(|k| k.rule == Rule::Identifier)?;
        let text: String = tokens[id.start..id.end]
            .iter()
            .map(|t| t.text.as_str())
            .collect();
        return Some(match tokens[node.start].text.as_str() {
            "enum" => format!("enum {text}"),
            "struct" => text,
            _ => format!("type {text}"),
        });
    }
    node.kids
        .iter()
        .filter(|k| {
            matches!(
                k.rule,
                Rule::ModernNamedType
                    | Rule::ModernTupleType
                    | Rule::ModernArrayType
                    | Rule::ModernScalarType
                    | Rule::ModernType
            )
        })
        .find_map(|k| record_type(tokens, k))
}

pub(crate) fn field_path(tokens: &[Token], end: usize) -> Option<Vec<&str>> {
    receiver_chain(tokens, end, 64).map(|(_, _, names)| names)
}

pub(crate) fn call_start(tokens: &[Token], mut at: usize) -> Option<usize> {
    loop {
        if matches!(tokens.get(at)?.text.as_str(), ">" | ">>") {
            at = crate::const_generics::callee(tokens, at + 1)?;
        }
        while tokens.get(at)?.text == "]" {
            let mut depth = 1;
            while depth > 0 {
                at = at.checked_sub(1)?;
                match tokens[at].text.as_str() {
                    "]" => depth += 1,
                    "[" => depth -= 1,
                    _ => {}
                }
            }
            at = at.checked_sub(1)?;
        }
        if at >= 2 && matches!(tokens[at - 1].text.as_str(), "." | "::") {
            at -= 2;
        } else {
            return Some(at);
        }
    }
}

pub(crate) fn field_base(tokens: &[Token], at: usize) -> Option<usize> {
    receiver_chain(tokens, at, 64).map(|(_, root, _)| root)
}

fn receiver_chain(tokens: &[Token], end: usize, depth: usize) -> Option<(usize, usize, Vec<&str>)> {
    let depth = depth.checked_sub(1)?;
    let token = tokens.get(end)?;
    match token.text.as_str() {
        ")" => {
            let open = crate::const_receiver::opener(tokens, end)?;
            let call = open > 0
                && (crate::const_receiver::operand(&tokens[open - 1])
                    || (matches!(tokens[open - 1].text.as_str(), ">" | ">>")
                        && crate::const_generics::callee(tokens, open).is_some()));
            if call {
                let callee = crate::const_generics::callee(tokens, open)?;
                receiver_chain(tokens, callee, depth)
            } else {
                if end <= open + 1 {
                    return None;
                }
                let (start, root, names) = receiver_chain(tokens, end - 1, depth)?;
                (start == open + 1).then_some((open, root, names))
            }
        }
        "]" => {
            let open = crate::const_receiver::opener(tokens, end)?;
            let (start, root, mut names) = receiver_chain(tokens, open.checked_sub(1)?, depth)?;
            names.push(INDEXED);
            Some((start, root, names))
        }
        _ => {
            if token.kind != Kind::Identifier && !crate::tuple_symbols::positional(tokens, end) {
                return None;
            }
            if end >= 2 && tokens[end - 1].text == "." {
                let (start, root, mut names) = receiver_chain(tokens, end - 2, depth)?;
                names.push(token.text.as_str());
                return Some((start, root, names));
            }
            let mut start = end;
            while start >= 2
                && tokens[start - 1].text == "::"
                && tokens[start - 2].kind == Kind::Identifier
            {
                start -= 2;
            }
            Some((start, end, vec![token.text.as_str()]))
        }
    }
}
