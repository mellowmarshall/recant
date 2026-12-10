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
    let lead = lead.strip_suffix("const").map_or(lead, str::trim_end);
    if !lead.is_empty() && !attributes(lead) {
        return None;
    }
    let lines: Vec<&str> = head[..line].lines().collect();
    let mut at = lines.len();
    let mut found = Vec::new();
    while at > 0 {
        let raw = lines[at - 1].trim_start();
        if let Some(rest) = raw.strip_prefix("///").filter(|r| !r.starts_with('/')) {
            found.push(rest.strip_prefix(' ').unwrap_or(rest).trim_end());
            at -= 1;
        } else if found.is_empty()
            && let Some(first) = attribute_start(&lines[..at])
        {
            at = first;
        } else {
            break;
        }
    }
    found.reverse();
    let first = found.iter().position(|l| !l.is_empty())?;
    let last = found.iter().rposition(|l| !l.is_empty())?;
    Some(found[first..=last].join("\n"))
}

fn attribute_start(lines: &[&str]) -> Option<usize> {
    if !lines.last()?.trim_end().ends_with(']') {
        return None;
    }
    let floor = lines.len().saturating_sub(ATTRIBUTE_LINES);
    for first in (floor..lines.len()).rev() {
        let line = lines[first].trim_start();
        if line.starts_with("#[") {
            return attributes(lines[first..].join("\n").trim()).then_some(first);
        }
        if line.is_empty() || line.starts_with("//") {
            return None;
        }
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
