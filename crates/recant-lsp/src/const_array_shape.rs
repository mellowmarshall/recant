use crate::analysis::{Analysis, Resolved};
use crate::const_let_methods::BYTES;
use crate::record_array_symbols::INDEXED;
use crate::symbols::Symbol;
use recant_syntax::lexer::Token;

pub(crate) const UNKNOWN: &str = "?";

const ELEMENT: [&str; 2] = ["first", "last"];
const WHOLE: [&str; 12] = [
    "reverse",
    "sort",
    "set",
    "swap",
    "fill",
    "rotate_left",
    "rotate_right",
    "concat",
    "slice",
    "take",
    "skip",
    "repeat",
];

pub(crate) fn element(ty: &str) -> Option<&str> {
    let ty = ty.trim();
    if ty == BYTES {
        return Some("u8");
    }
    let inner = ty.strip_prefix('[')?.strip_suffix(']')?;
    let mut depth = 0usize;
    for (at, c) in inner.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.checked_sub(1)?,
            ';' if depth == 0 => return Some(inner[..at].trim()),
            _ => {}
        }
    }
    None
}

pub(crate) fn member(ty: &str, index: usize) -> Option<&str> {
    let inner = ty.trim().strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0usize;
    let mut from = 0;
    let mut found = 0;
    for (at, c) in inner.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                if found == index {
                    return Some(inner[from..at].trim());
                }
                found += 1;
                from = at + 1;
            }
            _ => {}
        }
    }
    (found == index).then(|| inner[from..].trim())
}

pub(crate) fn declared(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    let text = &doc.graph.files[file].text;
    let annotation = text
        .get(symbol.selection.end..symbol.signature.end)?
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    if !annotation.starts_with('[') {
        return None;
    }
    let mut depth = 0usize;
    let mut ty = String::new();
    let mut gap = false;
    for c in annotation.chars() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        let word = |c: char| c.is_alphanumeric() || c == '_';
        if gap && word(c) && ty.chars().next_back().is_some_and(word) {
            ty.push(' ');
        }
        gap = false;
        ty.push(c);
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(crate::let_annotation::spaced(&ty));
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn subscript(tokens: &[Token], open: usize, close: usize) -> bool {
    close > open + 1 && marks(tokens, open + 1, close).is_some_and(|marks| marks.is_empty())
}

pub(crate) fn marks(tokens: &[Token], start: usize, end: usize) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    let mut nesting = 0usize;
    for (index, token) in tokens.iter().enumerate().take(end).skip(start) {
        match token.text.as_str() {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.checked_sub(1)?,
            "," | ";" | ".." | "..=" if nesting == 0 => found.push(index),
            _ => {}
        }
    }
    Some(found)
}

impl Analysis {
    pub(crate) fn fields(
        &self,
        file: usize,
        base: usize,
        offset: usize,
    ) -> Option<impl Iterator<Item = Resolved<'_>>> {
        let tokens = &self.graph.files[file].tokens;
        let path = crate::record_array_symbols::field_path(tokens, base)?;
        let mut names = path.into_iter();
        names.next()?;
        let root = crate::record_array_symbols::field_base(tokens, base)?;
        let mut hit = self.qualified(file, root, offset)?;
        let mut unwrapped = false;
        for name in names {
            if name == INDEXED {
                unwrapped = true;
                continue;
            }
            let array =
                !unwrapped && crate::const_receiver::sequence(self, hit.file, hit.symbol).is_some();
            if array {
                if ELEMENT.contains(&name) {
                    unwrapped = true;
                    continue;
                }
                if WHOLE.contains(&name) {
                    continue;
                }
                return None;
            }
            let member = self
                .members(&hit)
                .and_then(|mut members| members.find(|field| field.symbol.name == name))?;
            hit = member;
            unwrapped = false;
        }
        if !unwrapped && crate::const_receiver::sequence(self, hit.file, hit.symbol).is_some() {
            return None;
        }
        self.members(&hit)
    }
}
