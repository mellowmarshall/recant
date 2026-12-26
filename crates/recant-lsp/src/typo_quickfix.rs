use crate::analysis::{Analysis, Report};
use crate::symbols::{Class, Symbol};
use recant_ast::diag::Code;
use recant_ast::span::Span;

const CHECKED: usize = 8;

#[doc = "The closest declared spellings for a misspelled name, nearest first; `None` for a code with no spelling fix."]
pub(crate) fn fix(
    doc: &Analysis,
    report: &Report,
    code: Code,
) -> Option<Vec<(String, Span, String)>> {
    let wanted: fn(&Symbol) -> bool = match code {
        Code::Undeclared => |s| matches!(s.class, Class::Variable | Class::Array | Class::Const),
        Code::UnknownProcedure => |s| matches!(s.class, Class::Procedure | Class::ConstFunction),
        Code::UnknownStruct => {
            |s| matches!(s.class, Class::Struct | Class::Enum | Class::TypeAlias)
        }
        Code::UnknownField => Symbol::record_field,
        _ => return None,
    };
    let Some(typo) = doc.graph.files[0]
        .text
        .get(report.span.start..report.span.end)
        .filter(|typo| identifier(typo))
    else {
        return Some(Vec::new());
    };
    let visible = doc
        .visible(0, report.span.start)
        .map(|resolved| resolved.symbol);
    let owned = doc
        .indexes
        .iter()
        .flatten()
        .filter(|symbol| symbol.owner.is_some());
    let symbols: Vec<&Symbol> = match code {
        Code::UnknownProcedure => visible.chain(owned).collect(),
        Code::UnknownField => owned.collect(),
        _ => visible.collect(),
    };
    let names = symbols
        .into_iter()
        .filter(|symbol| wanted(symbol))
        .map(|s| s.name.as_str());
    Some(replacements(typo, report.span, names, code))
}

pub(crate) fn replacements<'a>(
    typo: &str,
    span: Span,
    names: impl Iterator<Item = &'a str>,
    code: Code,
) -> Vec<(String, Span, String)> {
    let trait_name = code == Code::UnknownTrait;
    let limit = if typo.len() <= 3 && !trait_name { 1 } else { 2 };
    let mut ranked: Vec<_> = names
        .filter(|name| {
            *name != typo && !name.starts_with('$') && name.len().abs_diff(typo.len()) <= limit
        })
        .map(|name| {
            let edits = if trait_name && name.eq_ignore_ascii_case(typo) {
                0
            } else {
                distance(typo, name)
            };
            (edits, name)
        })
        .filter(|(edits, _)| *edits <= limit)
        .collect();
    ranked.sort_unstable();
    ranked.dedup();
    ranked
        .into_iter()
        .take(CHECKED)
        .map(|(_, name)| {
            (
                format!("Replace `{typo}` with `{name}`"),
                span,
                name.to_owned(),
            )
        })
        .collect()
}

fn identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Optimal string alignment for ASCII identifiers. Only distances up to two
/// can produce suggestions, so keep the two preceding rows and a narrow band.
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().abs_diff(b.len()) > 2 {
        return 3;
    }
    let mut previous: Vec<_> = (0..=b.len()).collect();
    let mut older = vec![3; b.len() + 1];
    let mut row = vec![3; b.len() + 1];
    for i in 1..=a.len() {
        let first = i.saturating_sub(2).max(1);
        row[first - 1] = i.min(3);
        for j in first..=b.len().min(i + 2) {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (previous[j] + 1)
                .min(row[j - 1] + 1)
                .min(previous[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(older[j - 2] + 1);
            }
            row[j] = best;
        }
        std::mem::swap(&mut older, &mut previous);
        std::mem::swap(&mut previous, &mut row);
    }
    previous[b.len()]
}
