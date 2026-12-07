use crate::doc::ProcDoc;
use crate::doc_extract::{kid, kids, tok_text};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn arguments(node: &Cst, tokens: &[Token]) -> String {
    let parts: Vec<_> = kids(node, Rule::ConstWord)
        .into_iter()
        .map(|n| {
            tokens[n.start..n.end]
                .iter()
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    format!("<{}>", parts.join(", "))
}

fn parameters(node: &Cst, tokens: &[Token]) -> String {
    let Some(params) = kid(node, Rule::ConstParameters) else {
        return String::new();
    };
    let names: Vec<_> = kids(params, Rule::ConstParameter)
        .into_iter()
        .filter_map(|p| kid(p, Rule::Identifier))
        .map(|n| format!("const {}: u32", tok_text(tokens, n)))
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

pub(crate) fn methods(tree: &Cst, tokens: &[Token], source: &str, docs: &mut [ProcDoc]) {
    let lines = recant_ast::span::Lines::new(source);
    for block in kids(tree, Rule::ImplBlock) {
        if kid(block, Rule::ConstParameters).is_none()
            && kid(block, Rule::TypeConstArguments).is_none()
        {
            continue;
        }
        let Some(id) = kid(block, Rule::Identifier) else {
            continue;
        };
        let owner = tok_text(tokens, id);
        let args = kid(block, Rule::TypeConstArguments)
            .map(|a| arguments(a, tokens))
            .unwrap_or_default();
        let head = format!("impl{} {owner}{args}", parameters(block, tokens));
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
        let Some(owner) = kid(block, Rule::Identifier) else {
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
                name: format!("{}::{}", tok_text(tokens, owner), tok_text(tokens, name)),
                expr: source[start..end]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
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

pub(crate) fn const_functions(tree: &Cst, tokens: &[Token], source: &str, docs: &mut Vec<ProcDoc>) {
    let lines = recant_ast::span::Lines::new(source);
    let mut functions = Vec::new();
    for header in kids(tree, Rule::ModuleHeader) {
        for decl in kids(header, Rule::Declaration) {
            if let Some(function) = kid(decl, Rule::ConstFunction) {
                functions.push((None, function));
            }
        }
    }
    for block in kids(tree, Rule::ImplBlock) {
        if let Some(owner) = kid(block, Rule::Identifier) {
            for function in kids(block, Rule::ConstFunction) {
                functions.push((Some(tok_text(tokens, owner)), function));
            }
        }
    }
    for (owner, function) in functions {
        let (Some(name), Some(body)) = (
            kid(function, Rule::Identifier),
            kid(function, Rule::ConstBlock),
        ) else {
            continue;
        };
        let start = tokens[function.start].span.start;
        let end = tokens[body.start - 1].span.end;
        docs.push(ProcDoc {
            name: owner.map_or_else(
                || tok_text(tokens, name),
                |owner| format!("{owner}::{}", tok_text(tokens, name)),
            ),
            signature: source[start..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            params: Vec::new(),
            doc: crate::doc_extract::leading_doc(
                &lines,
                &source.lines().collect::<Vec<_>>(),
                start,
            ),
            line: lines.pos(start).line,
            requires: Vec::new(),
            ensures: Vec::new(),
            loops: Vec::new(),
            deny: Vec::new(),
            budgets: Vec::new(),
            cost: None,
        });
    }
}
