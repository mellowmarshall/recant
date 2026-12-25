#![doc = "Token- and comment-preserving range formatting over `recant-fmt`."]

use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use crate::utf16::Position;
use recant_ast::span::Span;
use recant_syntax::lexer::Token;

pub(crate) fn format(doc: &Analysis, start: Position, end: Position) -> Json {
    let text = &doc.graph.files[0].text;
    let Ok(formatted) = recant_fmt::format_str(text) else {
        return Json::Array(Vec::new());
    };
    let before = split_lines(text);
    let after = split_lines(&formatted);
    let last = if end.line > start.line && end.character == 0 {
        end.line
    } else {
        end.line.saturating_add(1)
    };
    let offsets = line_offsets(&before);
    let after_offsets = line_offsets(&after);
    let original = &doc.graph.files[0].tokens;
    let lexed = recant_syntax::lexer::lex(&formatted);
    if !lexed.errors.is_empty() {
        return Json::Array(Vec::new());
    }
    let after_tokens = lexed.tokens;
    let before_toks = tokens_by_line(original, &offsets, before.len());
    let after_toks = tokens_by_line(&after_tokens, &after_offsets, after.len());
    let mut changes = Vec::new();
    for (a, b, c, d) in hunks(&before, &after) {
        for (sa, sb, sc, sd) in split_hunk(a, b, c, d, &before_toks, &after_toks) {
            if sb - sa == sd - sc {
                for i in sa..sb {
                    if start.line <= i && i < last {
                        let eol = first_eol(&before[i..=i]).unwrap_or("\n");
                        changes.push((
                            Span::new(offsets[i], offsets[i + 1]),
                            adapt_eol(after[sc + i - sa], eol),
                        ));
                    }
                }
            } else if start.line <= sa && sa < last && sb <= last {
                let eol = first_eol(&before[sa..sb])
                    .or_else(|| first_eol(&before))
                    .unwrap_or("\n");
                changes.push((
                    Span::new(offsets[sa], offsets[sb]),
                    adapt_eol(&after[sc..sd].concat(), eol),
                ));
            }
        }
    }
    if changes.is_empty() {
        return Json::Array(Vec::new());
    }
    let mut spliced = text.clone();
    for (span, replacement) in changes.iter().rev() {
        spliced.replace_range(span.start..span.end, replacement);
    }
    let original_trivia = trivia(text, original);
    let unchanged = recant_syntax::parse::with_concrete(&spliced, |tokens, _| {
        tokens
            .iter()
            .map(|t| &t.text)
            .eq(original.iter().map(|t| &t.text))
            && trivia(&spliced, &tokens) == original_trivia
    })
    .unwrap_or(false);
    if !unchanged {
        return Json::Array(Vec::new());
    }
    Json::Array(
        changes
            .into_iter()
            .map(|(span, replacement)| {
                object([
                    ("range", doc.lines[0].range(text, span)),
                    ("newText", string(replacement)),
                ])
            })
            .collect(),
    )
}

fn split_lines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            let end = if bytes.get(i + 1) == Some(&b'\n') {
                i + 2
            } else {
                i + 1
            };
            out.push(&s[start..end]);
            start = end;
            i = end;
        } else if bytes[i] == b'\n' {
            out.push(&s[start..=i]);
            start = i + 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

fn line_offsets(lines: &[&str]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(lines.len() + 1);
    offsets.push(0);
    for line in lines {
        offsets.push(offsets.last().unwrap() + line.len());
    }
    offsets
}

fn first_eol(lines: &[&str]) -> Option<&'static str> {
    for line in lines {
        if line.ends_with("\r\n") {
            return Some("\r\n");
        }
        if line.ends_with('\n') {
            return Some("\n");
        }
        if line.ends_with('\r') {
            return Some("\r");
        }
    }
    None
}

fn adapt_eol(text: &str, eol: &str) -> String {
    if eol == "\n" {
        text.to_owned()
    } else {
        text.replace('\n', eol)
    }
}

fn tokens_by_line<'a>(tokens: &'a [Token], offsets: &[usize], count: usize) -> Vec<Vec<&'a str>> {
    let mut by_line = vec![Vec::new(); count];
    let mut line = 0;
    for token in tokens {
        while line + 1 < offsets.len() && offsets[line + 1] <= token.span.start {
            line += 1;
        }
        if let Some(bucket) = by_line.get_mut(line) {
            bucket.push(token.text.as_str());
        }
    }
    by_line
}

fn split_hunk(
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    before: &[Vec<&str>],
    after: &[Vec<&str>],
) -> Vec<(usize, usize, usize, usize)> {
    if b - a == d - c || a == b || c == d {
        return vec![(a, b, c, d)];
    }
    let mut parts = Vec::new();
    let (mut sa, mut sc) = (a, c);
    let (mut i, mut j) = (a, c);
    let mut bt: Vec<&str> = Vec::new();
    let mut at: Vec<&str> = Vec::new();
    while i < b || j < d {
        if bt.is_empty() && at.is_empty() {
            if i < b {
                bt.extend_from_slice(&before[i]);
                i += 1;
            }
            if j < d {
                at.extend_from_slice(&after[j]);
                j += 1;
            }
        } else if bt.len() < at.len() && i < b {
            bt.extend_from_slice(&before[i]);
            i += 1;
        } else if at.len() < bt.len() && j < d {
            at.extend_from_slice(&after[j]);
            j += 1;
        } else if i < b {
            bt.extend_from_slice(&before[i]);
            i += 1;
        } else if j < d {
            at.extend_from_slice(&after[j]);
            j += 1;
        }
        if !bt.is_empty() && bt == at {
            parts.push((sa, i, sc, j));
            sa = i;
            sc = j;
            bt.clear();
            at.clear();
        }
    }
    if sa < b || sc < d {
        if let Some(last) = parts.last_mut()
            && bt.is_empty()
            && at.is_empty()
        {
            last.1 = b;
            last.3 = d;
        } else {
            parts.push((sa, b, sc, d));
        }
    }
    parts
}

fn trivia<'a>(src: &'a str, tokens: &[Token]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for token in tokens {
        if token.span.start >= cursor {
            collect_trivia(&src[cursor..token.span.start], &mut out);
        }
        cursor = token.span.end.max(cursor);
    }
    if cursor <= src.len() {
        collect_trivia(&src[cursor..], &mut out);
    }
    out
}

fn collect_trivia<'a>(gap: &'a str, out: &mut Vec<&'a str>) {
    for line in gap.split(['\r', '\n']) {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            out.push(trimmed);
        }
    }
}

fn hunks(a: &[&str], b: &[&str]) -> Vec<(usize, usize, usize, usize)> {
    let mut matches = Vec::new();
    align(a, b, 0, 0, &mut matches);
    matches.push((a.len(), b.len()));
    let mut result = Vec::new();
    let (mut start, mut other) = (0, 0);
    for (i, j) in matches {
        if start != i || other != j {
            result.push((start, i, other, j));
        }
        start = i + 1;
        other = j + 1;
    }
    result
}

fn same_line(a: &str, b: &str) -> bool {
    a == b
        || a.strip_suffix("\r\n")
            .or_else(|| a.strip_suffix('\r'))
            .is_some_and(|s| b.strip_suffix('\n') == Some(s))
}

fn scores<'a>(a: impl Iterator<Item = &'a str>, b: &[&str], reverse: bool) -> Vec<usize> {
    let mut row = vec![0; b.len() + 1];
    for line in a {
        let mut diagonal = 0;
        for j in 0..b.len() {
            let old = row[j + 1];
            let index = if reverse { b.len() - j - 1 } else { j };
            row[j + 1] = if same_line(line, b[index]) {
                diagonal + 1
            } else {
                old.max(row[j])
            };
            diagonal = old;
        }
    }
    row
}

fn align(a: &[&str], b: &[&str], x: usize, y: usize, matches: &mut Vec<(usize, usize)>) {
    let prefix = a.iter().zip(b).take_while(|(a, b)| same_line(a, b)).count();
    matches.extend((0..prefix).map(|i| (x + i, y + i)));
    let (a, b, x, y) = (&a[prefix..], &b[prefix..], x + prefix, y + prefix);
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(a, b)| same_line(a, b))
        .count();
    let (a_end, b_end) = (a.len() - suffix, b.len() - suffix);
    let (a, b) = (&a[..a_end], &b[..b_end]);
    if a.len() == 1 {
        if let Some(j) = b.iter().position(|line| same_line(a[0], line)) {
            matches.push((x, y + j));
        }
    } else if !a.is_empty() && !b.is_empty() {
        let middle = a.len() / 2;
        let left = scores(a[..middle].iter().copied(), b, false);
        let right = scores(a[middle..].iter().rev().copied(), b, true);
        let split = (0..=b.len())
            .max_by_key(|&i| left[i] + right[b.len() - i])
            .unwrap();
        drop(left);
        drop(right);
        align(&a[..middle], &b[..split], x, y, matches);
        align(&a[middle..], &b[split..], x + middle, y + split, matches);
    }
    matches.extend((0..suffix).map(|i| (x + a_end + i, y + b_end + i)));
}
