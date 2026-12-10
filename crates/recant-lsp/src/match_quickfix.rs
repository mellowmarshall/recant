use crate::analysis::{Analysis, Report, Resolved};
use crate::symbols::Class;
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn missing(doc: &Analysis, report: &Report) -> Vec<(String, Span, String)> {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let Some(tree) = syntax_nodes::tree(source) else {
        return Vec::new();
    };
    let mut matched = None;
    syntax_nodes::walk(&tree, &mut |node| {
        if node.rule == Rule::MatchStatement && tokens[node.start].span.start == report.span.start {
            matched = Some(node.clone());
        }
    });
    let Some(node) = matched else {
        return Vec::new();
    };
    let Some(close) = tokens.get(node.end - 1) else {
        return Vec::new();
    };
    let prefix = if tokens.get(node.end - 2).is_some_and(|t| t.text == "}") {
        ","
    } else {
        ""
    };
    let at = Span::new(close.span.start, close.span.start);
    if report.message == "scalar match is not exhaustive; add a wildcard" {
        return vec![(
            "Add wildcard match arm".into(),
            at,
            format!("{prefix}\n_ => {{}}\n"),
        )];
    }
    if close.text != "}" {
        return Vec::new();
    }
    let Some((definition, spellings)) = scrutinee(doc, &node, report.span.start) else {
        return Vec::new();
    };
    let modern = recant_syntax::edition::is_modern(tokens);
    let body = if modern { "{}" } else { "{ skip }" };
    let Some(arms) = variants(doc, &definition, report) else {
        return Vec::new();
    };
    spellings
        .into_iter()
        .map(|spelling| {
            let arms: Vec<_> = arms
                .iter()
                .map(|arm| format!("{spelling}::{arm} => {body}"))
                .collect();
            (
                "Add missing match arms".into(),
                at,
                format!("{prefix}\n{}\n", arms.join(",\n")),
            )
        })
        .collect()
}

fn scrutinee<'a>(
    doc: &'a Analysis,
    node: &Cst,
    offset: usize,
) -> Option<(Resolved<'a>, Vec<String>)> {
    let tokens = &doc.graph.files[0].tokens;
    let mut place = node
        .kids
        .iter()
        .find(|n| matches!(n.rule, Rule::Place | Rule::ArrayElement | Rule::Expression))?;
    while !matches!(place.rule, Rule::Place | Rule::ArrayElement) {
        let [child] = place.kids.as_slice() else {
            return None;
        };
        place = child;
    }
    let base = place
        .kids
        .iter()
        .find(|n| n.rule == Rule::Place)
        .unwrap_or(place);
    let projected = place.rule == Rule::ArrayElement
        && tokens.get(place.end - 1).is_some_and(|t| t.text != "]");
    let hit = doc.resolve(0, if projected { place.end } else { base.end } - 1)?;
    let declared = hit.symbol.struct_type.as_deref();
    let definition = match declared {
        Some(ty) => {
            doc.resolve_record(hit.file, hit.symbol.selection.start, ty, false)?
                .0
        }
        None => doc.inferred_record(&hit)?,
    };
    if definition.symbol.class != Class::Enum {
        return None;
    }
    let mut spellings = Vec::new();
    if let Some(ty) = declared.filter(|_| hit.file == 0) {
        let ty = ty.strip_prefix("type ").unwrap_or(ty);
        spellings.push(ty.strip_prefix("enum ").unwrap_or(ty).to_owned());
    }
    spellings.extend(crate::struct_quickfix::spellings(doc, &definition, offset));
    spellings.extend(written(doc, node, &definition));
    let mut seen = Vec::new();
    spellings.retain(|spelling| {
        let fresh = !seen.contains(spelling);
        if fresh {
            seen.push(spelling.clone());
        }
        fresh
    });
    Some((definition, spellings))
}

fn written(doc: &Analysis, node: &Cst, definition: &Resolved<'_>) -> Option<String> {
    let tokens = &doc.graph.files[0].tokens;
    let mut tag = None;
    for arm in node.kids.iter().filter(|n| n.rule == Rule::MatchArm) {
        let pattern = arm.kids.iter().find(|n| n.rule == Rule::MatchPattern)?;
        syntax_nodes::walk(pattern, &mut |part| {
            if part.rule == Rule::VariantTag && tag.is_none() {
                tag = Some((part.start, part.end));
            }
        });
    }
    let (start, end) = tag?;
    let words = &tokens[start..end];
    let hit = doc.qualified(0, end - 1, words[0].span.start)?;
    if hit.symbol.class != Class::Variant
        || hit.file != definition.file
        || hit.symbol.owner.as_deref() != Some(&definition.symbol.name)
    {
        return None;
    }
    Some(
        words[..words.len().checked_sub(2)?]
            .iter()
            .map(|t| t.text.as_str())
            .collect(),
    )
}

fn variants(doc: &Analysis, definition: &Resolved<'_>, report: &Report) -> Option<Vec<String>> {
    let owner = &definition.symbol.name;
    report
        .message
        .strip_prefix("match is missing variants ")?
        .split(", ")
        .map(|name| {
            let variant = doc.indexes[definition.file].iter().find(|s| {
                s.class == Class::Variant && s.owner.as_deref() == Some(owner) && s.name == name
            })?;
            let variant_tokens: Vec<_> = doc.graph.files[definition.file]
                .tokens
                .iter()
                .filter(|t| t.span.start >= variant.selection.end && t.span.end <= variant.span.end)
                .collect();
            Some(format!("{name}{}", payload(&variant_tokens, false)?))
        })
        .collect()
}

pub(crate) fn payload(tokens: &[&Token], discard: bool) -> Option<String> {
    match tokens.first().map(|t| t.text.as_str()) {
        Some("(") => {
            let mut depth = 0;
            let mut count = 1;
            for token in &tokens[1..tokens.len().checked_sub(1)?] {
                match token.text.as_str() {
                    "(" | "[" | "{" | "<" => depth += 1,
                    ")" | "]" | "}" | ">" => depth -= 1,
                    "," if depth == 0 => count += 1,
                    _ => {}
                }
            }
            Some(format!(
                "({})",
                (0..count)
                    .map(|n| if discard {
                        "_".to_owned()
                    } else {
                        format!("_{n}")
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
        Some("{") if discard => Some(" { .. }".into()),
        Some("{") => {
            let mut fields = Vec::new();
            let mut depth = 0;
            let mut start = 1;
            for (i, token) in tokens.iter().enumerate().skip(1) {
                if depth == 0 && matches!(token.text.as_str(), "," | "}") {
                    let part = &tokens[start..i];
                    if !part.is_empty() {
                        let name = part
                            .iter()
                            .position(|t| t.text == ":")
                            .and_then(|colon| colon.checked_sub(1))
                            .unwrap_or(part.len() - 1);
                        fields.push(part[name].text.clone());
                    }
                    start = i + 1;
                } else {
                    match token.text.as_str() {
                        "{" | "[" | "(" | "<" => depth += 1,
                        "}" | "]" | ")" | ">" => depth -= 1,
                        _ => {}
                    }
                }
            }
            Some(format!(" {{ {} }}", fields.join(", ")))
        }
        _ => Some(String::new()),
    }
}
