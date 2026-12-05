use crate::doc::ConstDoc;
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
        doc,
        line,
    })
}
