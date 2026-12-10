use crate::analysis::{Analysis, Report, Resolved};
use crate::symbols::{self, Class};
use recant_ast::span::Span;

const PUBLIC: &str = " public `";
const PARAMETER: &str = " public parameter `";
const CALLEE: &str = "` of `";
const SECRET: &str = "secret";

pub(crate) fn fix(doc: &Analysis, report: &Report) -> Vec<(String, Span, String)> {
    let Some((target, callee)) = target(&report.message) else {
        return Vec::new();
    };
    let mut path = target
        .split('.')
        .map(|part| part.split('[').next().unwrap_or(part));
    let Some(raw_root) = path.next().filter(|root| !root.is_empty()) else {
        return Vec::new();
    };
    let (root, hit) = match callee {
        Some(callee) => {
            let Some(hit) = parameter(doc, report.span.start, callee, raw_root) else {
                return Vec::new();
            };
            (raw_root, hit)
        }
        None => {
            let stripped = strip_lane(raw_root);
            if let Some(hit) = variable(doc, report.span.start, raw_root) {
                (raw_root, hit)
            } else if stripped != raw_root
                && let Some(hit) = variable(doc, report.span.start, stripped)
            {
                (stripped, hit)
            } else {
                return Vec::new();
            }
        }
    };
    let mut fixes = Vec::new();
    if hit.file == 0 {
        let title = format!("Mark `{root}` as secret");
        fixes.extend(
            marks(doc, &hit)
                .into_iter()
                .map(|(span, text)| (title.clone(), span, text)),
        );
    }
    let mut fields = Vec::new();
    let mut owner = hit;
    for name in path {
        let stripped = strip_lane(name);
        let Some(field) = doc.members(&owner).and_then(|mut members| {
            members.find(|field| {
                field.symbol.record_field()
                    && (field.symbol.name == name || field.symbol.name == stripped)
            })
        }) else {
            break;
        };
        fields.push(Resolved {
            file: field.file,
            symbol: field.symbol,
            secret: field.secret,
        });
        owner = field;
    }
    for field in fields.iter().rev().filter(|field| field.file == 0) {
        let Some(owner) = field
            .symbol
            .owner
            .as_deref()
            .filter(|o| !o.starts_with('$'))
        else {
            continue;
        };
        let title = format!("Mark field `{owner}.{}` as secret", field.symbol.name);
        fixes.extend(
            marks(doc, field)
                .into_iter()
                .map(|(span, text)| (title.clone(), span, text)),
        );
    }
    fixes
}

fn target(message: &str) -> Option<(&str, Option<&str>)> {
    if let Some(at) = message.find(PARAMETER) {
        let rest = &message[at + PARAMETER.len()..];
        let (name, rest) = rest.split_once(CALLEE)?;
        return Some((name, Some(rest.split('`').next()?)));
    }
    let rest = &message[message.find(PUBLIC)? + PUBLIC.len()..];
    Some((rest.split('`').next()?, None))
}

fn strip_lane(name: &str) -> &str {
    name.strip_suffix("__lo")
        .or_else(|| name.strip_suffix("__hi"))
        .unwrap_or(name)
}

fn parameter<'a>(
    doc: &'a Analysis,
    offset: usize,
    callee: &str,
    name: &str,
) -> Option<Resolved<'a>> {
    let procedure = match callee.split_once("::") {
        Some((owner, method)) => doc.indexes[0].iter().find(|symbol| {
            symbol.class == Class::Procedure
                && symbol.name == method
                && symbol.owner.as_deref() == Some(owner)
        })?,
        None => {
            doc.named(0, offset, callee, Some(Class::Procedure))
                .filter(|hit| hit.file == 0)?
                .symbol
        }
    };
    doc.indexes[0]
        .iter()
        .find(|symbol| {
            symbol.name == name
                && matches!(symbol.class, Class::Variable | Class::Array)
                && symbol.scope == Some(procedure.span)
                && symbol.selection.end <= procedure.signature.end
        })
        .map(|symbol| Resolved {
            file: 0,
            symbol,
            secret: symbol.secret,
        })
}

fn variable<'a>(doc: &'a Analysis, offset: usize, name: &str) -> Option<Resolved<'a>> {
    let opening = doc.indexes[0]
        .iter()
        .filter(|symbol| {
            symbol.name == name
                && symbol.class == Class::Variable
                && symbol.scope.is_some()
                && symbols::contains(symbol.span, offset)
                && !symbol.visible(offset)
        })
        .min_by_key(|symbol| symbol.span.end - symbol.span.start)
        .map(|symbol| Resolved {
            file: 0,
            symbol,
            secret: symbol.secret,
        });
    opening
        .or_else(|| doc.named(0, offset, name, Some(Class::Variable)))
        .or_else(|| doc.named(0, offset, name, Some(Class::Array)))
}

fn marks(doc: &Analysis, hit: &Resolved<'_>) -> Vec<(Span, String)> {
    let symbol = hit.symbol;
    let tokens = &doc.graph.files[0].tokens;
    let insert = |at: usize| vec![(Span::new(at, at), format!("{SECRET} "))];
    let Some(name) = symbols::token_at(tokens, symbol.selection.start)
        .filter(|index| tokens[*index].span == symbol.selection)
    else {
        return Vec::new();
    };
    let first = tokens.partition_point(|token| token.span.start < symbol.span.start);
    if symbol.secret || first > name || tokens[first..name].iter().any(|t| t.text == SECRET) {
        return Vec::new();
    }
    let text = |index: usize| tokens.get(index).map(|token| token.text.as_str());
    if text(name + 1) == Some(":") {
        let mut ty = name + 2;
        if text(ty) == Some("&") {
            ty += 1 + usize::from(text(ty + 1) == Some("mut"));
        }
        return match tokens.get(ty) {
            Some(token) if token.text != SECRET => insert(token.span.start),
            _ => Vec::new(),
        };
    }
    if !matches!(text(first), Some("let" | "local")) {
        return insert(symbol.span.start);
    }
    let mut found = Vec::new();
    if first + 1 == name
        && recant_syntax::edition::is_modern(tokens)
        && let Some(value) = symbol.initializer.as_ref()
    {
        let end = symbol.selection.end;
        found.extend(
            crate::let_annotation::runtime_types(doc, hit, value)
                .into_iter()
                .map(|ty| (Span::new(end, end), format!(": {SECRET} {ty}"))),
        );
    }
    found.extend(insert(tokens[first + 1].span.start));
    found
}
