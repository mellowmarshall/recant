use crate::doc::{ConstFnDoc, ProcDoc};
use crate::doc_extract::{kid, kids, spaced_text, tok_text};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn arguments(node: &Cst, tokens: &[Token]) -> String {
    let parts: Vec<_> = node
        .kids
        .iter()
        .filter(|n| matches!(n.rule, Rule::ConstWord | Rule::ModernType))
        .map(|n| spaced_text(tokens, n))
        .collect();
    format!("<{}>", parts.join(", "))
}

fn parameters(node: &Cst, tokens: &[Token]) -> String {
    let Some(params) = kid(node, Rule::ConstParameters) else {
        return String::new();
    };
    let names: Vec<_> = params
        .kids
        .iter()
        .filter(|p| matches!(p.rule, Rule::ConstParameter | Rule::TypeParameter))
        .map(|p| spaced_text(tokens, p))
        .collect();
    format!("<{}>", names.join(", "))
}

pub(crate) fn type_signature(node: &Cst, tokens: &[Token]) -> String {
    let kind = if node.rule == Rule::EnumDefinition {
        "enum"
    } else {
        "struct"
    };
    let name = kid(node, Rule::Identifier)
        .map(|id| tok_text(tokens, id))
        .unwrap_or_default();
    format!("{kind} {name}{}", parameters(node, tokens))
}

fn block_owner(block: &Cst, tokens: &[Token]) -> Option<String> {
    if let Some(id) = kid(block, Rule::Identifier) {
        return Some(tok_text(tokens, id));
    }
    kid(block, Rule::ModernType).map(|ty| spaced_text(tokens, ty))
}

fn generic_blocks<'t>(tree: &'t Cst, tokens: &[Token]) -> Vec<(&'t Cst, String, String)> {
    kids(tree, Rule::ImplBlock)
        .into_iter()
        .filter(|block| {
            kid(block, Rule::ConstParameters).is_some()
                || kid(block, Rule::TypeConstArguments).is_some()
                || kid(block, Rule::ImplTraitHeader).is_some()
        })
        .filter_map(|block| {
            let owner = block_owner(block, tokens)?;
            let args = kid(block, Rule::TypeConstArguments)
                .map(|a| arguments(a, tokens))
                .unwrap_or_default();
            let trait_head = kid(block, Rule::ImplTraitHeader)
                .map(|h| format!("{} ", spaced_text(tokens, h)))
                .unwrap_or_default();
            let head = format!(
                "impl{} {trait_head}{owner}{args}",
                parameters(block, tokens)
            );
            Some((block, owner, head))
        })
        .collect()
}

pub(crate) fn const_methods(tree: &Cst, tokens: &[Token], source: &str, docs: &mut [ConstFnDoc]) {
    let lines = recant_ast::span::Lines::new(source);
    for (block, owner, head) in generic_blocks(tree, tokens) {
        for function in kids(block, Rule::ConstFunction) {
            let Some(id) = kid(function, Rule::Identifier) else {
                continue;
            };
            let name = format!("{owner}::{}", tok_text(tokens, id));
            let line = lines.pos(tokens[function.start].span.start).line;
            if let Some(doc) = docs
                .iter_mut()
                .find(|d| d.name == name && d.line == line && !d.signature.starts_with("impl"))
            {
                doc.signature = format!("{head}\n{}", doc.signature);
            }
        }
    }
}

pub(crate) fn methods(tree: &Cst, tokens: &[Token], source: &str, docs: &mut [ProcDoc]) {
    let lines = recant_ast::span::Lines::new(source);
    for (block, owner, head) in generic_blocks(tree, tokens) {
        for method in kids(block, Rule::Procedure) {
            let attributes = kids(method, Rule::Attribute);
            let keyword = attributes.last().map_or(method.start, |a| a.end);
            let line = lines.pos(tokens[keyword].span.start).line;
            let Some(id) = kid(method, Rule::Identifier) else {
                continue;
            };
            let name = format!("{owner}::{}", tok_text(tokens, id));
            let Some(doc) = docs
                .iter_mut()
                .find(|d| d.name == name && d.line == line && !d.signature.starts_with("impl"))
            else {
                continue;
            };
            let mut parts = vec![head.clone()];
            if kid(method, Rule::ConstParameters).is_none() {
                for attribute in attributes {
                    let start = tokens[attribute.start].span.start;
                    let end = tokens[attribute.end - 1].span.end;
                    parts.push(
                        source[start..end]
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                }
            }
            parts.push(doc.signature.clone());
            doc.signature = parts.join("\n");
        }
    }
}

pub(crate) fn constants(
    tree: &Cst,
    tokens: &[Token],
    source: &str,
    docs: &mut Vec<crate::doc::ConstDoc>,
) {
    let lines = recant_ast::span::Lines::new(source);
    for block in kids(tree, Rule::ImplBlock) {
        let Some(owner) = block_owner(block, tokens) else {
            continue;
        };
        for constant in kids(block, Rule::ConstDeclaration) {
            let (Some(name), Some(expr)) = (
                kid(constant, Rule::Identifier),
                kid(constant, Rule::ConstArrayValue).or_else(|| kid(constant, Rule::Expression)),
            ) else {
                continue;
            };
            let start = tokens[expr.start].span.start;
            let end = tokens[expr.end - 1].span.end;
            docs.push(crate::doc::ConstDoc {
                name: format!("{owner}::{}", tok_text(tokens, name)),
                expr: source[start..end]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                value: None,
                doc: crate::doc_extract::leading_doc(
                    &lines,
                    &source.lines().collect::<Vec<_>>(),
                    tokens[constant.start].span.start,
                ),
                line: lines.pos(tokens[constant.start].span.start).line,
            });
        }
    }
}
