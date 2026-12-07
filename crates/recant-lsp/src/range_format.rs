use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use crate::utf16::Position;
use recant_ast::span::Span;

pub(crate) fn format(doc: &Analysis, start: Position, end: Position) -> Json {
    let text = &doc.graph.files[0].text;
    let Ok(formatted) = recant_fmt::format_str(text) else {
        return Json::Array(Vec::new());
    };
    let before: Vec<_> = text.split_inclusive('\n').collect();
    let after: Vec<_> = formatted.split_inclusive('\n').collect();
    let last = if end.line > start.line && end.character == 0 {
        end.line
    } else {
        end.line.saturating_add(1)
    };
    let mut offsets = vec![0];
    for line in &before {
        offsets.push(offsets.last().unwrap() + line.len());
    }
    let mut changes = Vec::new();
    for (a, b, c, d) in hunks(&before, &after) {
        if b - a == d - c {
            for i in a..b {
                if start.line <= i && i < last {
                    changes.push((
                        Span::new(offsets[i], offsets[i + 1]),
                        after[c + i - a].to_owned(),
                    ));
                }
            }
        } else if start.line <= a && a < last && b <= last {
            changes.push((Span::new(offsets[a], offsets[b]), after[c..d].concat()));
        }
    }
    let mut spliced = text.clone();
    for (span, replacement) in changes.iter().rev() {
        spliced.replace_range(span.start..span.end, replacement);
    }
    let original = &doc.graph.files[0].tokens;
    let unchanged_tokens = recant_syntax::parse::with_concrete(&spliced, |tokens, _| {
        tokens
            .iter()
            .map(|t| &t.text)
            .eq(original.iter().map(|t| &t.text))
    })
    .unwrap_or(false);
    if !unchanged_tokens {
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
