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
    let mut aliases = Vec::new();
    let mut visited = HashSet::new();
    gather(root, tree, toks, "", &mut names, &mut aliases, &mut visited);
    for _ in 0..aliases.len() {
        let mut changed = false;
        for (name, target) in &aliases {
            if names.contains(target) {
                changed |= names.insert(name.clone());
            }
        }
        if !changed {
            break;
        }
    }
    names
}

fn gather(
    from: &Path,
    tree: &Cst,
    toks: &[Token],
    prefix: &str,
    names: &mut HashSet<String>,
    aliases: &mut Vec<(String, String)>,
    visited: &mut HashSet<(PathBuf, String)>,
) {
    let key = fs::canonicalize(from).unwrap_or_else(|_| from.to_path_buf());
    if visited.len() >= 256 || !visited.insert((key, prefix.to_owned())) {
        return;
    }
    for decl in header_kids(tree, Rule::Declaration) {
        if let Some(node) = kid(decl, Rule::EnumDefinition)
            && let Some(id) = kid(node, Rule::Identifier)
        {
            names.insert(format!("{prefix}{}", tok_text(toks, id)));
        }
        if let Some(node) = kid(decl, Rule::TypeAlias) {
            if let Some(id) = kid(node, Rule::Identifier) {
                names.insert(format!("alias {prefix}{}", tok_text(toks, id)));
            }
            if let (Some(id), Some(ty)) = (kid(node, Rule::Identifier), kid(node, Rule::ModernType))
                && let Some(named) =
                    kid(ty, Rule::ModernNamedType).and_then(|n| kid(n, Rule::Identifier))
            {
                aliases.push((
                    format!("{prefix}{}", tok_text(toks, id)),
                    format!("{prefix}{}", tok_text(toks, named)),
                ));
            }
        }
    }
    for imp in header_kids(tree, Rule::ImportDeclaration) {
        let Some(raw) =
            kid(imp, Rule::StringLiteral).and_then(|lit| strip_quotes(&toks[lit.start].text))
        else {
            continue;
        };
        let Ok(path) = recant_syntax::resolve_import(from, &raw) else {
            continue;
        };
        let Ok(src) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok((tokens, tree)) = concrete(&src) else {
            continue;
        };
        let namespace = kid(imp, Rule::Identifier).map_or_else(
            || prefix.to_owned(),
            |id| format!("{prefix}{}::", tok_text(toks, id)),
        );
        gather(&path, &tree, &tokens, &namespace, names, aliases, visited);
    }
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

fn raw_scalar(toks: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::ScalarType).map(|s| tok_text(toks, s))
}

pub(super) fn scalar_name(toks: &[Token], n: &Cst) -> String {
    raw_scalar(toks, n).unwrap_or_else(|| "word".into())
}
