use crate::analysis::{Analysis, Resolved};
use crate::imports::Graph;
use crate::symbols::Class;
use crate::utf16::file_path;
use std::collections::BTreeMap;

pub(crate) type Typed = Vec<recant_syntax::const_typed::TypedConst>;

pub(crate) fn collect(graph: &Graph) -> (Vec<BTreeMap<String, String>>, Typed) {
    let mut typed = Vec::new();
    let values = graph
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let path = file_path(&file.uri);
            let read = |path: &std::path::Path| graph.read(path);
            if index > 0 {
                return recant_syntax::const_values::read(path.as_deref(), &file.text, &read)
                    .unwrap_or_default();
            }
            let (values, root) =
                recant_syntax::const_values::read_typed(path.as_deref(), &file.text, &read)
                    .unwrap_or_default();
            typed = root;
            values
        })
        .collect();
    (values, typed)
}

pub(crate) fn value<'a>(doc: &'a Analysis, hit: &Resolved<'_>) -> Option<&'a str> {
    if hit.symbol.class != Class::Const {
        return None;
    }
    let name = match &hit.symbol.owner {
        Some(owner) => format!("{owner}::{}", hit.symbol.name),
        None => hit.symbol.name.clone(),
    };
    doc.const_values
        .get(hit.file)?
        .get(&name)
        .map(String::as_str)
}

pub(crate) fn hint<'a>(
    doc: &'a Analysis,
    node: &recant_syntax::engine::Cst,
) -> Option<(usize, &'a str)> {
    use recant_syntax::grammar::Rule;
    use recant_syntax::lexer::Kind;
    let tokens = &doc.graph.files[0].tokens;
    let name = node.kids.iter().find(|n| n.rule == Rule::Identifier)?;
    let assign = tokens[node.start..node.end]
        .iter()
        .position(|t| t.text == "=")?
        + node.start;
    let mut expr = &tokens[assign + 1..node.end];
    if expr.last().is_some_and(|t| t.text == ";") {
        expr = &expr[..expr.len() - 1];
    }
    let scalar = |token: &recant_syntax::lexer::Token| {
        matches!(
            token.kind,
            Kind::Number(_) | Kind::WideNumber(_) | Kind::Character(_)
        ) || matches!(token.text.as_str(), "true" | "false")
    };
    if matches!(expr, [v] if scalar(v))
        || matches!(expr, [minus, v] if minus.text == "-" && scalar(v))
    {
        return None;
    }
    let hit = doc.resolve(0, name.end - 1)?;
    Some((expr.last()?.span.end, value(doc, &hit)?))
}
