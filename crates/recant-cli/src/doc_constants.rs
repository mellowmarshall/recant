use crate::doc::ConstDoc;
use crate::doc_extract::{cst_span, header_kids, kid, leading_doc, norm_ws, tok_text};
use recant_ast::span::Lines;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn declaration(
    node: &Cst,
    tokens: &[Token],
    lines: &Lines<'_>,
    doc: Option<String>,
    line: u32,
) -> Option<ConstDoc> {
    let name = node.kids.iter().find(|n| n.rule == Rule::Identifier)?;
    let value = node
        .kids
        .iter()
        .find(|n| matches!(n.rule, Rule::ConstArrayValue | Rule::Expression))?;
    let span = tokens[value.start].span.to(tokens[value.end - 1].span);
    Some(ConstDoc {
        name: tokens[name.start..name.end]
            .iter()
            .map(|t| t.text.as_str())
            .collect(),
        expr: lines
            .text(span)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        value: None,
        doc,
        line,
    })
}

pub(crate) fn aliases(
    tree: &Cst,
    toks: &[Token],
    lines: &Lines<'_>,
    raw_lines: &[&str],
) -> Vec<ConstDoc> {
    header_kids(tree, Rule::Declaration)
        .into_iter()
        .filter_map(|d| {
            let a = kid(d, Rule::TypeAlias)?;
            let name = kid(a, Rule::Identifier)?;
            let ty = kid(a, Rule::ModernType)?;
            let span = cst_span(toks, a);
            Some(ConstDoc {
                name: tok_text(toks, name),
                expr: norm_ws(lines.text(cst_span(toks, ty))),
                value: None,
                doc: leading_doc(lines, raw_lines, span.start),
                line: lines.pos(span.start).line,
            })
        })
        .collect()
}
