use crate::doc::ParamDoc;
use crate::doc_extract::{kid, kids, spaced_text, tok_text};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use std::collections::HashSet;

pub(super) fn read_param(
    toks: &[Token],
    n: &Cst,
    enums: &HashSet<String>,
    owner: Option<&str>,
) -> Option<ParamDoc> {
    if n.rule == Rule::ReceiverParameter {
        return Some(ParamDoc {
            name: "self".into(),
            ty: owner?.into(),
            secret: kid(n, Rule::SecretQualifier).is_some(),
            sig: spaced_text(toks, n),
        });
    }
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
    let (name, ty) = decl_name_ty(toks, child, enums)?;
    let secrecy = if secret { "secret " } else { "" };
    let prefix = format!("{borrow}{secrecy}");
    let sig = match child.rule {
        Rule::ArrayDeclaration => {
            let sz = spaced_text(toks, kid(child, Rule::ConstWord)?);
            if composite(toks, child).is_some() || is_record_array(toks, child, enums) {
                return Some(ParamDoc {
                    name: name.clone(),
                    ty: ty.clone(),
                    secret,
                    sig: format!("{name}: {prefix}{ty}"),
                });
            }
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

pub(super) fn decl_name_ty(
    toks: &[Token],
    child: &Cst,
    enums: &HashSet<String>,
) -> Option<(String, String)> {
    match child.rule {
        Rule::ArrayDeclaration => {
            let n = tok_text(toks, kid(child, Rule::Identifier)?);
            let sz = spaced_text(toks, kid(child, Rule::ConstWord)?);
            let ty = if composite(toks, child).is_some() || is_record_array(toks, child, enums) {
                format!("[{}; {sz}]", scalar_name(toks, child))
            } else {
                match raw_scalar(toks, child) {
                    Some(t) => format!("array {t}[{sz}]"),
                    None => format!("array[{sz}]"),
                }
            };
            Some((n, ty))
        }
        Rule::StructDeclaration | Rule::EnumDeclaration => {
            let ids = kids(child, Rule::Identifier);
            let [ty, n] = ids.as_slice() else {
                return None;
            };
            let base_name = tok_text(toks, ty);
            let mut ty_name = base_name.clone();
            if let Some(args) = kid(child, Rule::TypeConstArguments) {
                ty_name.push_str(&crate::doc_generic::arguments(args, toks));
            }
            let is_enum = child.rule == Rule::EnumDeclaration
                || (kid(child, Rule::ModernNamedType).is_some() && enums.contains(&base_name));
            if !is_enum && enums.contains(&format!("alias {ty_name}")) {
                return Some((tok_text(toks, n), ty_name));
            }
            let kind = if is_enum { "enum" } else { "struct" };
            Some((tok_text(toks, n), format!("{kind} {ty_name}")))
        }
        Rule::VariableDeclaration => {
            let n = tok_text(toks, kid(child, Rule::Identifier)?);
            Some((n, scalar_name(toks, child)))
        }
        _ => None,
    }
}

fn composite(toks: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::ModernTupleType)
        .or_else(|| kid(n, Rule::ModernArrayType))
        .map(|ty| spaced_text(toks, ty))
}

fn raw_scalar(toks: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::ScalarType)
        .or_else(|| kid(n, Rule::ModernScalarType))
        .map(|s| tok_text(toks, s))
}

pub(super) fn scalar_name(toks: &[Token], n: &Cst) -> String {
    composite(toks, n)
        .or_else(|| raw_scalar(toks, n))
        .unwrap_or_else(|| "word".into())
}

fn is_record_array(toks: &[Token], n: &Cst, types: &HashSet<String>) -> bool {
    kid(n, Rule::ModernScalarType)
        .and_then(|ty| kid(ty, Rule::ModernNamedType))
        .and_then(|ty| kid(ty, Rule::Identifier))
        .is_some_and(|id| types.contains(&format!("record {}", tok_text(toks, id))))
        && toks[n.start..n.end].iter().any(|t| t.text == ":")
}
