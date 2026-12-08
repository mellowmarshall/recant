use crate::analysis::{Analysis, Report, Resolved};
use crate::statement_selection::Surface;
use crate::symbols::Class;
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

const SCALAR: &str = "match is not exhaustive; add a wildcard";
const VARIANTS: &str = "match is missing variants ";
const DEPTH: usize = 4;

pub(crate) fn reported(report: &Report) -> bool {
    report.message == SCALAR || report.message.starts_with(VARIANTS)
}

pub(crate) fn missing(doc: &Analysis, report: &Report) -> Vec<(String, Span, String)> {
    let source = &doc.graph.files[0];
    let surface = Surface {
        text: &source.text,
        tokens: &source.tokens,
    };
    let Some(tree) = syntax_nodes::tree(source) else {
        return Vec::new();
    };
    let Some((node, result)) = locate(&surface, &tree, report.span, None) else {
        return Vec::new();
    };
    let (title, patterns) = if report.message == SCALAR {
        ("Add wildcard match arm", vec!["_".to_owned()])
    } else {
        let Some(patterns) = variants(doc, &surface, node, report) else {
            return Vec::new();
        };
        ("Add missing match arms", patterns)
    };
    let Some(close) = source.tokens.get(node.end - 1).filter(|t| t.text == "}") else {
        return Vec::new();
    };
    let previous = &source.tokens[node.end - 2];
    let gap = &source.text[previous.span.end..close.span.start];
    let comma = if matches!(previous.text.as_str(), "{" | ",") {
        ""
    } else {
        ","
    };
    let inline = !surface.slice(node).contains('\n');
    let indent = surface.indent(report.span.start);
    let span = Span::new(previous.span.end, close.span.start);
    let comment_tail = if !inline && gap.contains("//") {
        gap.rfind('\n').map_or(gap, |nl| &gap[..nl])
    } else {
        ""
    };
    bodies(doc, &surface, node, result)
        .into_iter()
        .map(|body| {
            let arms: Vec<_> = patterns
                .iter()
                .map(|pattern| format!("{pattern} => {body}"))
                .collect();
            let text = if inline {
                let tail = if previous.text == "," { "," } else { "" };
                format!("{comma} {}{tail} ", arms.join(", "))
            } else {
                let mut text = format!("{comma}{comment_tail}");
                for arm in arms {
                    text.push_str(&format!("\n{indent}  {arm},"));
                }
                text.push_str(&format!("\n{indent}"));
                text
            };
            (title.to_owned(), span, text)
        })
        .collect()
}

fn locate<'t>(
    surface: &Surface<'_>,
    node: &'t Cst,
    span: Span,
    mut result: Option<&'t Cst>,
) -> Option<(&'t Cst, Option<&'t Cst>)> {
    if matches!(node.rule, Rule::ConstFunction | Rule::ConstDeclaration) {
        result = node.kids.iter().find(|n| n.rule == Rule::ModernType);
    }
    if matches!(node.rule, Rule::ConstMatch | Rule::ConstMatchExpression)
        && surface.span(node) == span
    {
        return Some((node, result));
    }
    node.kids
        .iter()
        .filter(|kid| kid.start < kid.end)
        .find_map(|kid| locate(surface, kid, span, result))
}

fn arms(node: &Cst) -> impl Iterator<Item = &Cst> {
    node.kids
        .iter()
        .filter(|n| matches!(n.rule, Rule::ConstMatchArm | Rule::ConstMatchExprArm))
}

fn bodies(doc: &Analysis, surface: &Surface<'_>, node: &Cst, result: Option<&Cst>) -> Vec<String> {
    let mut values = Vec::new();
    if let Some(ty) = result {
        let tokens: Vec<_> = surface.tokens[ty.start..ty.end].iter().collect();
        let offset = surface.span(node).start;
        values.extend(crate::struct_quickfix::type_default(
            doc, 0, &tokens, offset, DEPTH,
        ));
    }
    for value in ["0", "false"] {
        if !values.iter().any(|v| v == value) {
            values.push(value.to_owned());
        }
    }
    if node.rule == Rule::ConstMatch {
        let mut out = vec!["{}".to_owned()];
        out.extend(values.iter().map(|v| format!("{{ return {v} }}")));
        out.extend(values.iter().map(|v| format!("{{ {v} }}")));
        return out;
    }
    if let Some(first) = arms(node).next()
        && let Some(body) = first.kids.last().filter(|n| n.rule == Rule::Expression)
        && !crate::statement_selection::holds(first, &[Rule::TuplePattern, Rule::RecordPattern])
    {
        let copy = surface.slice(body);
        if !values.iter().any(|v| v == copy) {
            values.push(copy.to_owned());
        }
    }
    values
}

fn variants(
    doc: &Analysis,
    surface: &Surface<'_>,
    node: &Cst,
    report: &Report,
) -> Option<Vec<String>> {
    let names: Vec<_> = report
        .message
        .strip_prefix(VARIANTS)?
        .split(';')
        .next()?
        .split(", ")
        .collect();
    let (owner, spelled) = written(doc, surface, node).or_else(|| {
        let owner = declared(doc, &names)?;
        let spelled = crate::struct_quickfix::spelling(doc, &owner, report.span.start)?;
        Some((owner, spelled))
    })?;
    let tokens = &doc.graph.files[owner.file].tokens;
    names
        .into_iter()
        .map(|name| {
            let variant = variant(doc, &owner, name)?;
            let payload: Vec<_> = tokens
                .iter()
                .filter(|t| t.span.start >= variant.selection.end && t.span.end <= variant.span.end)
                .collect();
            let payload = crate::match_quickfix::payload(&payload, true)?;
            Some(format!("{spelled}::{name}{payload}"))
        })
        .collect()
}

fn variant<'a>(
    doc: &'a Analysis,
    owner: &Resolved<'a>,
    name: &str,
) -> Option<&'a crate::symbols::Symbol> {
    doc.indexes[owner.file].iter().find(|s| {
        s.class == Class::Variant
            && s.owner.as_deref() == Some(&owner.symbol.name)
            && s.name == name
    })
}

fn written<'a>(
    doc: &'a Analysis,
    surface: &Surface<'_>,
    node: &Cst,
) -> Option<(Resolved<'a>, String)> {
    let mut tag = None;
    for arm in arms(node) {
        let pattern = arm.kids.iter().find(|n| n.rule == Rule::MatchPattern)?;
        syntax_nodes::walk(pattern, &mut |part| {
            if part.rule == Rule::VariantTag && tag.is_none() {
                tag = Some((part.start, part.end));
            }
        });
    }
    let (start, end) = tag?;
    let words = &surface.tokens[start..end];
    let hit = doc.qualified(0, end - 1, words[0].span.start)?;
    if hit.symbol.class != Class::Variant {
        return None;
    }
    let owner = hit.symbol.owner.as_deref()?;
    let symbol = doc.indexes[hit.file]
        .iter()
        .find(|s| s.class == Class::Enum && s.name == owner)?;
    let spelled = words[..words.len().checked_sub(2)?]
        .iter()
        .map(|t| t.text.as_str())
        .collect();
    Some((
        Resolved {
            file: hit.file,
            symbol,
            secret: false,
        },
        spelled,
    ))
}

fn declared<'a>(doc: &'a Analysis, names: &[&str]) -> Option<Resolved<'a>> {
    let mut found = (0..doc.indexes.len())
        .flat_map(|file| {
            doc.indexes[file]
                .iter()
                .filter(|s| s.class == Class::Enum && s.top_level())
                .map(move |symbol| Resolved {
                    file,
                    symbol,
                    secret: false,
                })
        })
        .filter(|owner| names.iter().all(|name| variant(doc, owner, name).is_some()));
    let owner = found.next()?;
    found.next().is_none().then_some(owner)
}
