use crate::analysis::Analysis;
use crate::const_pattern_symbols::ValueType;
use crate::json::{Json, number, object, string};
use crate::symbols::Class;
use crate::utf16::Position;
use crate::{const_generics, record_array_symbols, syntax_nodes};
use recant_syntax::grammar::Rule;
use std::borrow::Cow;

pub(crate) fn find(doc: &Analysis, start: Position, end: Position) -> Json {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let mut hints = Vec::new();
    let mut push = |offset, label: String, kind| {
        let position = doc.lines[0].position(&source.text, offset);
        if start <= position && position <= end {
            let mut hint = object([
                ("position", position.json()),
                ("label", string(&label)),
                ("paddingRight", Json::Bool(kind == 2)),
                ("paddingLeft", Json::Bool(kind == 0)),
            ]);
            if kind != 0
                && let Json::Object(fields) = &mut hint
            {
                fields.insert("kind".into(), number(kind));
            }
            hints.push((position, label.clone(), hint));
        }
    };
    crate::spatial_inlay::collect(doc, |offset, label| push(offset, label, 0));
    if let Some(tree) = syntax_nodes::tree(source) {
        syntax_nodes::walk(tree, &mut |node| {
            if node.rule == Rule::ConstDeclaration
                && let Some((offset, value)) = crate::const_values::hint(doc, node)
            {
                push(offset, format!("= {value}"), 0);
            }
            if let Some((offset, ty)) = pattern(doc, node) {
                push(offset, format!(": {ty}"), 1);
            }
            if let Some((offset, ty)) = binding(doc, node) {
                push(offset, format!(": {ty}"), 1);
            }
            for (offset, ty) in payload(doc, node) {
                push(offset, format!(": {ty}"), 1);
            }
            if matches!(node.rule, Rule::ConstCall | Rule::ConstMethodSuffix) {
                if let Some(open) = node.kids.iter().find(|n| n.rule == Rule::LeftParenthesis)
                    && let Some(callee) = const_generics::callee(tokens, open.start)
                    && let Some(hit) = doc
                        .resolve(0, callee)
                        .filter(|h| h.symbol.class == Class::ConstFunction)
                {
                    let signature = hit.symbol.signature;
                    let dotted = callee > 0 && tokens[callee - 1].text == ".";
                    let params = doc.graph.files[hit.file]
                        .text
                        .get(signature.start..signature.end)
                        .map(crate::signature_help::names)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|name| !dotted || *name != Some("self"));
                    for (arg, param) in node
                        .kids
                        .iter()
                        .take_while(|n| n.rule != Rule::RightParenthesis)
                        .filter(|n| n.rule == Rule::Expression)
                        .zip(params)
                    {
                        if let Some(name) = param
                            && tokens[arg.start..arg.end]
                                .iter()
                                .map(|t| t.text.as_str())
                                .collect::<String>()
                                != name
                        {
                            push(tokens[arg.start].span.start, format!("{name}:"), 2);
                        }
                    }
                }
                return;
            }
            if node.rule != Rule::ArgumentList {
                return;
            }
            let Some(callee) = const_generics::callee(tokens, node.start) else {
                return;
            };
            let Some(first) = record_array_symbols::call_start(tokens, callee) else {
                return;
            };
            if first == 0
                || !matches!(
                    tokens[first - 1].text.as_str(),
                    "call" | "uncall" | "cant" | "recant"
                )
            {
                return;
            }
            let Some(hit) = doc
                .resolve(0, callee)
                .filter(|h| h.symbol.class == Class::Procedure)
            else {
                return;
            };
            let dotted = callee > 0 && tokens[callee - 1].text == ".";
            let mut params: Vec<_> = doc.indexes[hit.file]
                .iter()
                .filter(|p| {
                    matches!(p.class, Class::Variable | Class::Array)
                        && p.selection.start > hit.symbol.selection.end
                        && p.selection.end <= hit.symbol.signature.end
                        && (!dotted || p.name != "self")
                })
                .collect();
            params.sort_by_key(|p| p.selection.start);
            for (arg, param) in node
                .kids
                .iter()
                .filter(|n| n.rule == Rule::Argument)
                .zip(params)
            {
                let words = &tokens[arg.start..arg.end];
                let leaf = words
                    .iter()
                    .rev()
                    .find(|t| t.kind == recant_syntax::lexer::Kind::Identifier);
                let simple = words.iter().all(|t| {
                    t.kind == recant_syntax::lexer::Kind::Identifier
                        || matches!(t.text.as_str(), "&" | "." | "mut")
                });
                if param.name == "_" || (simple && leaf.is_some_and(|t| t.text == param.name)) {
                    continue;
                }
                push(tokens[arg.start].span.start, format!("{}:", param.name), 2);
            }
        });
    }
    hints.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    hints.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    Json::Array(hints.into_iter().map(|(_, _, hint)| hint).collect())
}

fn pattern<'a>(
    doc: &'a Analysis,
    node: &recant_syntax::engine::Cst,
) -> Option<(usize, Cow<'a, str>)> {
    if node.rule != Rule::ConstNamePattern {
        return None;
    }
    let name = crate::const_pattern_symbols::name(node)?;
    let span = doc.graph.files[0].tokens[name.start].span;
    let hit = doc.resolve(0, name.start)?;
    if hit.file != 0
        || hit.symbol.selection != span
        || !hit.symbol.initializer.as_ref().is_some_and(|n| {
            matches!(
                n.rule,
                Rule::ConstLet | Rule::ConstFor | Rule::ConstComprehension
            )
        })
    {
        return None;
    }
    let ty: Cow<'a, str> = match doc.scalar_type(hit.file, hit.symbol) {
        Some(ty) => ty.into(),
        None => match doc.const_pattern_type(hit.file, hit.symbol, 16)? {
            ValueType::Record(record) => doc.spelled(record.file, &record.symbol.name)?.into(),
            _ => return None,
        },
    };
    (ty != "word" && !ty.contains('$')).then_some((span.end, ty))
}

fn binding<'a>(
    doc: &'a Analysis,
    node: &recant_syntax::engine::Cst,
) -> Option<(usize, Cow<'a, str>)> {
    use Rule::*;
    if !matches!(
        node.rule,
        ConstLet | ConstFor | ConstComprehension | LocalStatement | LetStatement | ForStatement
    ) {
        return None;
    }
    let ranged = crate::const_fn_symbols::ranged(node);
    if node.rule == ConstComprehension && !ranged {
        return None;
    }
    let tokens = &doc.graph.files[0].tokens;
    if node.rule == LocalStatement && !recant_syntax::edition::is_modern(tokens) {
        return None;
    }
    let name = crate::const_pattern_symbols::name(node)?;
    if tokens[name.start].text == "_" {
        return None;
    }
    if node.rule == ConstFor && !ranged {
        let pattern = node.kids.iter().find(|n| n.rule == ConstBindingPattern)?;
        pattern.kids.iter().find(|n| n.rule == ConstNamePattern)?;
        let hit = doc.resolve(0, name.start)?;
        let ty = doc.scalar_type(hit.file, hit.symbol)?;
        return Some((tokens[name.end - 1].span.end, ty.into()));
    }
    let looped = matches!(node.rule, ForStatement | ConstFor | ConstComprehension);
    let expressions: Vec<_> = if matches!(node.rule, ConstFor | ConstComprehension) {
        crate::const_fn_symbols::range_bounds(node)
    } else {
        node.kids
            .iter()
            .filter(|n| n.rule == Expression)
            .take(2)
            .collect()
    };
    let first = *expressions.first()?;
    if !looped
        && tokens[node.start..first.start]
            .iter()
            .any(|t| t.text == ":" || crate::symbols::scalar(&t.text))
    {
        return None;
    }
    if node.rule == ConstLet
        && let Some(shape) = crate::const_let_types::composite(doc, first.start, first.end)
    {
        return Some((tokens[name.end - 1].span.end, shape?.into()));
    }
    let hit = doc.resolve(0, name.start);
    if let Some(ty) = hit.as_ref().and_then(|h| h.symbol.struct_type.as_deref()) {
        if ty.starts_with('$') {
            return None;
        }
        return Some((
            tokens[name.end - 1].span.end,
            ty.strip_prefix("type ").unwrap_or(ty).into(),
        ));
    }
    if matches!(node.rule, LocalStatement | LetStatement)
        && let Some(ty) = hit.and_then(|h| crate::features::inferred(doc, &h))
    {
        return (!ty.contains('$')).then(|| (tokens[name.end - 1].span.end, ty.into()));
    }
    if matches!(node.rule, LocalStatement | LetStatement) {
        if crate::runtime_bool::expression(doc, 0, first, 64) {
            return Some((tokens[name.end - 1].span.end, "bool".into()));
        }
        if crate::runtime_bool::reads_word(doc, 0, first) {
            return None;
        }
    }
    if node.rule == ConstLet && crate::const_value_types::compound(doc, first.start, first.end) {
        return None;
    }
    let count = if looped { 2 } else { 1 };
    let mut known = None;
    for expr in expressions.into_iter().take(count) {
        let mut cast = false;
        syntax_nodes::walk(expr, &mut |n| cast |= n.rule == CastType);
        if cast {
            return None;
        }
        if let Some(ty) = doc.expression_type(0, expr, 64)? {
            if known.is_some_and(|previous| previous != ty) {
                return None;
            }
            known = Some(ty);
        }
    }
    if matches!(node.rule, LocalStatement | LetStatement)
        && known.is_none_or(|ty| ty == "word")
        && crate::runtime_bool::combines(doc, 0, first)
    {
        return None;
    }
    let word = &tokens[first.start];
    if node.rule == ConstLet
        && (word.kind == recant_syntax::lexer::Kind::Terminal
            && word.text.chars().all(char::is_alphabetic)
            && !matches!(word.text.as_str(), "true" | "false")
            || known.is_none_or(|ty| ty == "word")
                && !crate::const_let_types::signless(doc, 0, first.start, first.end, 16))
    {
        return None;
    }
    let ty = known.unwrap_or("u32");
    Some((
        tokens[name.end - 1].span.end,
        if ty == "word" { "u32" } else { ty }.into(),
    ))
}

fn payload(doc: &Analysis, node: &recant_syntax::engine::Cst) -> Vec<(usize, String)> {
    if !matches!(
        node.rule,
        Rule::TuplePattern | Rule::RecordPattern | Rule::ModernRecordPattern
    ) {
        return Vec::new();
    }
    let tokens = &doc.graph.files[0].tokens;
    node.kids
        .iter()
        .filter(|n| n.rule == Rule::Identifier && tokens[n.start].text != "_")
        .filter_map(|name| {
            let span = tokens[name.start].span;
            let hit = doc.resolve(0, name.start)?;
            let symbol = hit.symbol;
            if hit.file != 0
                || symbol.class != Class::Variable
                || symbol.selection != span
                || crate::const_receiver::constant(doc, symbol, span.start)
            {
                return None;
            }
            crate::features::shown_type(doc, &hit)
                .filter(|ty| ty != "word" && !ty.contains('$'))
                .map(|ty| (span.end, ty))
        })
        .collect()
}
