use recant_syntax::lexer::{Kind, Token};

pub(super) fn top_level(tokens: &[Token], start: usize, end: usize) -> Option<Vec<usize>> {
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

pub(super) fn arithmetic(token: &Token) -> bool {
    matches!(
        token.text.as_str(),
        "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"
    )
}

pub(super) fn split(start: usize, end: usize, commas: &[usize]) -> Vec<(usize, usize)> {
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
