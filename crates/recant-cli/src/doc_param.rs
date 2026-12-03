use crate::doc::{EnumDoc, ParamDoc};
use crate::doc_extract::{header_kids, kid, kids, strip_quotes, tok_text};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use recant_syntax::parse::concrete;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn collect_enum_names(
    root: &Path,
    tree: &Cst,
    toks: &[Token],
    own: &[EnumDoc],
) -> HashSet<String> {
    let mut names: HashSet<String> = own.iter().map(|e| e.name.clone()).collect();
    let mut visited = HashSet::new();
    visited.insert(root.to_path_buf());
    let mut pending = import_targets(root, tree, toks);
    while let Some(path) = pending.pop() {
        let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !visited.insert(key.clone()) {
            continue;
        }
        let Ok(src) = fs::read_to_string(&key) else {
            continue;
        };
        let Ok((imp_toks, imp_tree)) = concrete(&src) else {
            continue;
        };
        for decl in header_kids(&imp_tree, Rule::Declaration) {
            if let Some(node) = kid(decl, Rule::EnumDefinition)
                && let Some(id) = kid(node, Rule::Identifier)
            {
                names.insert(tok_text(&imp_toks, id));
            }
        }
        pending.extend(import_targets(&key, &imp_tree, &imp_toks));
    }
    names
}

fn import_targets(from: &Path, tree: &Cst, toks: &[Token]) -> Vec<PathBuf> {
    header_kids(tree, Rule::ImportDeclaration)
        .into_iter()
        .filter_map(|imp| {
            let lit = kid(imp, Rule::StringLiteral)?;
            let raw = strip_quotes(&toks.get(lit.start)?.text)?;
            recant_syntax::resolve_import(from, &raw).ok()
        })
        .collect()
}

pub(super) fn read_param(toks: &[Token], n: &Cst, enums: &HashSet<String>) -> Option<ParamDoc> {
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

pub(super) fn decl_name_ty(
    toks: &[Token],
    child: &Cst,
    enums: &HashSet<String>,
) -> Option<(String, String)> {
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
            let ty_name = tok_text(toks, ty);
            let is_enum = child.rule == Rule::EnumDeclaration
                || (kid(child, Rule::ModernNamedType).is_some() && enums.contains(&ty_name));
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

fn raw_scalar(toks: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::ScalarType).map(|s| tok_text(toks, s))
}

pub(super) fn scalar_name(toks: &[Token], n: &Cst) -> String {
    raw_scalar(toks, n).unwrap_or_else(|| "word".into())
}
