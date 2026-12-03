use crate::doc::ParamDoc;
use crate::doc_extract::{kid, kids, tok_text};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(super) fn read_param(toks: &[Token], n: &Cst) -> Option<ParamDoc> {
    let child = kid(n, Rule::ParameterDeclaration)?.kids.first()?;
    let secret =
        kid(child, Rule::SecretQualifier).is_some() || kid(n, Rule::SecretQualifier).is_some();
    let borrow = if kid(n, Rule::MutableQualifier).is_some() {
        "&mut "
    } else if kid(n, Rule::And).is_some() {
        "&"
    } else {
        ""
    };
    let (name, ty) = decl_name_ty(toks, child)?;
    let secrecy = if secret { "secret " } else { "" };
    let prefix = format!("{borrow}{secrecy}");
    let sig = match child.rule {
        Rule::ArrayDeclaration => {
            let sz = tok_text(toks, kid(child, Rule::ConstWord)?);
            match raw_scalar(toks, child) {
                Some(t) => format!("{prefix}array {t} {name}[{sz}]"),
                None => format!("{prefix}array {name}[{sz}]"),
            }
        }
        _ => format!("{prefix}{ty} {name}"),
    };
    Some(ParamDoc {
        name,
        ty,
        secret,
        sig,
    })
}

pub(super) fn decl_name_ty(toks: &[Token], child: &Cst) -> Option<(String, String)> {
    match child.rule {
        Rule::ArrayDeclaration => {
            let n = tok_text(toks, kid(child, Rule::Identifier)?);
            let sz = tok_text(toks, kid(child, Rule::ConstWord)?);
            let ty = match raw_scalar(toks, child) {
                Some(t) => format!("array {t}[{sz}]"),
                None => format!("array[{sz}]"),
            };
            Some((n, ty))
        }
        Rule::StructDeclaration | Rule::EnumDeclaration => {
            let ids = kids(child, Rule::Identifier);
            let [ty, n] = ids.as_slice() else {
                return None;
            };
            let kind = if child.rule == Rule::EnumDeclaration {
                "enum"
            } else {
                "struct"
            };
            Some((tok_text(toks, n), format!("{kind} {}", tok_text(toks, ty))))
        }
        Rule::VariableDeclaration => {
            let n = tok_text(toks, kid(child, Rule::Identifier)?);
            Some((n, scalar_name(toks, child)))
        }
        _ => None,
    }
}

fn raw_scalar(toks: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::ScalarType).map(|s| tok_text(toks, s))
}

pub(super) fn scalar_name(toks: &[Token], n: &Cst) -> String {
    raw_scalar(toks, n).unwrap_or_else(|| "word".into())
}
