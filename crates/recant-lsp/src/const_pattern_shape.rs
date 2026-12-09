use crate::analysis::Analysis;
use crate::const_array_shape::{annotates, commas, member};
use crate::const_let_methods::item;
use crate::const_receiver::opener;
use crate::symbols::{Class, Symbol};
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn shape(
    doc: &Analysis,
    file: usize,
    symbol: &Symbol,
    depth: usize,
) -> Option<Option<String>> {
    let node = symbol
        .initializer
        .as_ref()
        .filter(|n| file == 0 && n.rule == Rule::ConstLet)?;
    if node.kids.iter().any(|n| n.rule == Rule::ModernType) {
        return None;
    }
    let pattern = node
        .kids
        .iter()
        .find(|n| n.rule == Rule::ConstBindingPattern)?;
    let value = node.kids.iter().find(|n| n.rule == Rule::Expression)?;
    let tokens = &doc.graph.files[0].tokens;
    let mut record = false;
    crate::syntax_nodes::walk(pattern, &mut |n| {
        record |= n.rule == Rule::ConstStructPattern && covers(tokens, n, symbol.selection);
    });
    if record {
        return None;
    }
    located(
        doc,
        pattern,
        symbol.selection,
        (value.start, value.end),
        depth,
    )
}

pub(crate) fn scalar(ty: &str) -> Option<&'static str> {
    ["bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"]
        .into_iter()
        .find(|name| *name == ty)
}

pub(crate) fn compound(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    shape(doc, file, symbol, 32)?.filter(|ty| {
        matches!(ty.chars().next(), Some('[' | '('))
            && !ty.contains('{')
            && annotates(doc, symbol.selection.start, ty)
    })
}

fn bound<'a>(doc: &Analysis, file: usize, symbol: &'a Symbol) -> Option<&'a Cst> {
    let value = symbol.initializer.as_ref().filter(|n| {
        file == 0
            && symbol.class == Class::Variable
            && symbol.scalar.is_none()
            && n.rule == Rule::Expression
    })?;
    let tokens = &doc.graph.files[0].tokens;
    let after = tokens.partition_point(|t| t.span.start < symbol.selection.end);
    (after + 1 == value.start
        && tokens[after].text == "="
        && crate::const_receiver::constant(doc, symbol, symbol.selection.start))
    .then_some(value)
}

pub(crate) fn hinted(doc: &Analysis, file: usize, symbol: &Symbol) -> Option<String> {
    let value = bound(doc, file, symbol)?;
    crate::const_let_types::composite(doc, value.start, value.end)?.filter(|ty| ty != "u32")
}

pub(crate) fn opaque(doc: &Analysis, file: usize, symbol: &Symbol) -> bool {
    bound(doc, file, symbol)
        .is_some_and(|value| crate::const_value_types::compound(doc, value.start, value.end))
}

fn covers(tokens: &[Token], node: &Cst, selection: Span) -> bool {
    tokens[node.start].span.start <= selection.start
        && selection.end <= tokens[node.end - 1].span.end
}

fn part<'a>(tokens: &[Token], pattern: &'a Cst, selection: Span) -> Option<(usize, &'a Cst)> {
    pattern
        .kids
        .iter()
        .filter(|n| n.rule == Rule::ConstBindingPattern)
        .enumerate()
        .find(|(_, part)| covers(tokens, part, selection))
}

fn located(
    doc: &Analysis,
    pattern: &Cst,
    selection: Span,
    (start, end): (usize, usize),
    depth: usize,
) -> Option<Option<String>> {
    let tokens = &doc.graph.files[0].tokens;
    if pattern.rule == Rule::ConstBindingPattern {
        return located(doc, pattern.kids.first()?, selection, (start, end), depth);
    }
    let grouped =
        end > start + 1 && tokens[start].text == "(" && opener(tokens, end - 1) == Some(start);
    if pattern.rule == Rule::ConstTuplePattern && grouped {
        let commas = commas(tokens, start + 1, end - 1)?;
        if commas.is_empty() {
            return located(doc, pattern, selection, (start + 1, end - 1), depth);
        }
        let (index, part) = part(tokens, pattern, selection)?;
        let from = match index.checked_sub(1) {
            Some(before) => commas.get(before)? + 1,
            None => start + 1,
        };
        let to = commas.get(index).copied().unwrap_or(end - 1);
        return located(doc, part, selection, (from, to), depth);
    }
    let whole = crate::const_let_types::field(doc, start, end, depth);
    Some(whole.and_then(|ty| projected(tokens, pattern, selection, &ty)))
}

fn projected(tokens: &[Token], pattern: &Cst, selection: Span, ty: &str) -> Option<String> {
    match pattern.rule {
        Rule::ConstBindingPattern => projected(tokens, pattern.kids.first()?, selection, ty),
        Rule::ConstNamePattern => Some(ty.to_owned()),
        Rule::ConstTuplePattern => {
            let (index, part) = part(tokens, pattern, selection)?;
            projected(tokens, part, selection, member(ty, index)?)
        }
        Rule::ConstArrayPattern => {
            let (_, part) = part(tokens, pattern, selection)?;
            projected(tokens, part, selection, item(ty)?)
        }
        _ => None,
    }
}
