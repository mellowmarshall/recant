use crate::analysis::{Analysis, Report};
use crate::symbols::Class;
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn missing(doc: &Analysis, report: &Report) -> Option<(String, Span, String)> {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let tree = syntax_nodes::tree(source)?;
    let mut matched = None;
    syntax_nodes::walk(&tree, &mut |node| {
        if node.rule == Rule::MatchStatement && tokens[node.start].span.start == report.span.start {
            matched = Some(node.clone());
        }
    });
    let node = matched?;
    if report.message == "scalar match is not exhaustive; add a wildcard" {
        let close = tokens.get(node.end - 1)?;
        let prefix = if tokens.get(node.end - 2).is_some_and(|t| t.text == "}") {
            ","
        } else {
            ""
        };
        return Some((
            "Add wildcard match arm".into(),
            Span::new(close.span.start, close.span.start),
            format!("{prefix}\n_ => {{}}\n"),
        ));
    }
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
    let ty = hit.symbol.struct_type.as_deref()?;
    let (definition, _) = doc.resolve_record(hit.file, hit.symbol.selection.start, ty, false)?;
    let owner = &definition.symbol.name;
    let spelling = ty
        .strip_prefix("type ")
        .or_else(|| ty.strip_prefix("enum "))
        .unwrap_or(ty);
    let names = report
        .message
        .strip_prefix("match is missing variants ")?
        .split(", ");
    let modern = recant_syntax::edition::is_modern(tokens);
    let body = if modern { "{}" } else { "{ skip }" };
    let mut arms = Vec::new();
    for name in names {
        let variant = doc.indexes[definition.file].iter().find(|s| {
            s.class == Class::Variant && s.owner.as_deref() == Some(owner) && s.name == name
        })?;
        let variant_tokens: Vec<_> = doc.graph.files[definition.file]
            .tokens
            .iter()
            .filter(|t| t.span.start >= variant.selection.end && t.span.end <= variant.span.end)
            .collect();
        let payload = payload(&variant_tokens, false)?;
        arms.push(format!("{spelling}::{name}{payload} => {body}"));
    }
    let close = tokens.get(node.end - 1)?;
    if close.text != "}" {
        return None;
    }
    let separator = ",\n";
    let prefix = if tokens.get(node.end - 2).is_some_and(|t| t.text == "}") {
        ","
    } else {
        ""
    };
    let text = format!("{prefix}\n{}\n", arms.join(separator));
    Some((
        "Add missing match arms".into(),
        Span::new(close.span.start, close.span.start),
        text,
    ))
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
