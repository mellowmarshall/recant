use crate::imports::Source;
use crate::symbols::{Class, Symbol};

const ATTRIBUTE_LINES: usize = 64;

#[doc = "The `///` comment block written directly above a declaration, as `recant doc` reads it."]
pub(crate) fn for_symbol(source: &Source, symbol: &Symbol) -> Option<String> {
    let text = source.text.as_str();
    let start = symbol.span.start;
    let head = text.get(..start)?;
    let named = text.get(symbol.selection.start..symbol.selection.end);
    if symbol.class == Class::Field && named != Some(symbol.name.as_str()) {
        return None;
    }
    let line = head.rfind('\n').map_or(0, |at| at + 1);
    let lead = head[line..].trim();
    let lead = lead
        .strip_suffix("const")
        .filter(|rest| {
            rest.is_empty() || rest.ends_with(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        })
        .map_or(lead, str::trim_end);
    if !lead.is_empty() && !attributes(lead) {
        return None;
    }
    let mut prefix = &head[..line];
    let mut found = Vec::new();
    while let Some((rest, raw)) = prev_line(prefix) {
        let trimmed = raw.trim_start();
        if let Some(doc) = trimmed.strip_prefix("///").filter(|r| !r.starts_with('/')) {
            found.push(doc.strip_prefix(' ').unwrap_or(doc).trim_end());
            prefix = rest;
        } else if found.is_empty()
            && let Some(before) = skip_attribute(prefix)
        {
            prefix = before;
        } else {
            break;
        }
    }
    found.reverse();
    let first = found.iter().position(|l| !l.is_empty())?;
    let last = found.iter().rposition(|l| !l.is_empty())?;
    Some(found[first..=last].join("\n"))
}

fn prev_line(text: &str) -> Option<(&str, &str)> {
    if text.is_empty() {
        return None;
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    let (rest, line) = match body.rfind('\n') {
        Some(at) => (&body[..at + 1], &body[at + 1..]),
        None => ("", body),
    };
    Some((rest, line.strip_suffix('\r').unwrap_or(line)))
}

fn skip_attribute(prefix: &str) -> Option<&str> {
    let (mut cur, last) = prev_line(prefix)?;
    if !last.trim_end().ends_with(']') {
        return None;
    }
    let mut chunk = vec![last];
    for _ in 0..ATTRIBUTE_LINES {
        let line = chunk.last().unwrap().trim_start();
        if line.starts_with("#[") {
            chunk.reverse();
            return attributes(chunk.join("\n").trim()).then_some(cur);
        }
        if line.is_empty() || line.starts_with("//") {
            return None;
        }
        let (rest, prev) = prev_line(cur)?;
        chunk.push(prev);
        cur = rest;
    }
    None
}

fn attributes(text: &str) -> bool {
    let mut rest = text;
    while !rest.is_empty() {
        let Some(body) = rest.strip_prefix("#[") else {
            return false;
        };
        let mut depth = 1usize;
        let mut quote = false;
        let mut end = None;
        let mut chars = body.char_indices();
        while let Some((at, ch)) = chars.next() {
            match ch {
                '\\' if quote => {
                    chars.next();
                }
                '"' => quote = !quote,
                '[' if !quote => depth += 1,
                ']' if !quote => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(at + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return false;
        };
        rest = body[end..].trim_start();
    }
    true
}
