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

pub(crate) fn methods(tree: &Cst, tokens: &[Token], docs: &mut [ProcDoc]) {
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
        for doc in docs
            .iter_mut()
            .filter(|d| d.name.starts_with(&format!("{owner}::")))
        {
            doc.signature = format!("{head}\n{}", doc.signature);
        }
    }
}
