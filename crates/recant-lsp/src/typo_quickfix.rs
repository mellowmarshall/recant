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
    let limit = if typo.len() <= 3 { 1 } else { 2 };
    let mut ranked: Vec<(usize, &str)> = symbols
        .into_iter()
        .filter(|symbol| wanted(symbol) && !symbol.name.starts_with('$'))
        .map(|symbol| (distance(typo, &symbol.name), symbol.name.as_str()))
        .filter(|(distance, _)| (1..=limit).contains(distance))
        .collect();
    ranked.sort();
    ranked.dedup();
    Some(
        ranked
            .into_iter()
            .take(CHECKED)
            .map(|(_, name)| {
                (
                    format!("Replace `{typo}` with `{name}`"),
                    report.span,
                    name.to_owned(),
                )
            })
            .collect(),
    )
}

fn identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[doc = "The optimal string alignment distance: an adjacent transposition is one edit."]
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}
