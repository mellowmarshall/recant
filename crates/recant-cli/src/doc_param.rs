use crate::doc::{EnumDoc, ParamDoc};
use crate::doc_extract::{header_kids, kid, kids, spaced_text, strip_quotes, tok_text};
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use recant_syntax::manifest::Manifest;
use recant_syntax::parse::concrete;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn collect_enum_names(
    root: &Path,
    tree: &Cst,
    toks: &[Token],
    own: &[EnumDoc],
    manifest: Option<&Option<Manifest>>,
    snapshot: &recant_syntax::contracts::ImportSnapshot,
) -> HashSet<String> {
    let mut names: HashSet<String> = own.iter().map(|e| e.name.clone()).collect();
    let mut aliases = Vec::new();
    let mut visited = HashSet::new();
    let mut scope = 0usize;
    let mut known: Vec<Manifest> = snapshot.manifests().to_vec();
    if let Some(Some(m)) = manifest
        && !known.iter().any(|k| k.path() == m.path())
    {
        known.push(m.clone());
    }
    let read = |p: &Path| snapshot.read(p);
    gather(
        root,
        tree,
        toks,
        "",
        true,
        manifest,
        &known,
        &read,
        &mut scope,
        &mut names,
        &mut aliases,
        &mut visited,
    );
    for _ in 0..aliases.len() {
        let mut changed = false;
        for (name, target) in &aliases {
            if names.contains(target) {
                changed |= names.insert(name.clone());
            }
            if names.contains(&format!("record {target}")) {
                changed |= names.insert(format!("record {name}"));
            }
        }
        if !changed {
            break;
        }
    }
    names
}

#[allow(clippy::too_many_arguments)]
fn gather(
    from: &Path,
    tree: &Cst,
    toks: &[Token],
    prefix: &str,
    is_root: bool,
    manifest: Option<&Option<Manifest>>,
    known: &[Manifest],
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
    scope: &mut usize,
    names: &mut HashSet<String>,
    aliases: &mut Vec<(String, String)>,
    visited: &mut HashSet<(PathBuf, String)>,
) {
    let key = fs::canonicalize(from).unwrap_or_else(|_| from.to_path_buf());
    if visited.len() >= 256 || !visited.insert((key, prefix.to_owned())) {
        return;
    }
    let sid = *scope;
    *scope += 1;
    let mut private_aliases: HashMap<String, String> = HashMap::new();
    for imp in header_kids(tree, Rule::ImportDeclaration) {
        let Some(raw) =
            kid(imp, Rule::StringLiteral).and_then(|lit| strip_quotes(&toks[lit.start].text))
        else {
            continue;
        };
        let resolved = match manifest {
            Some(m) => recant_syntax::resolve_import_with_manifest(from, m.as_ref(), &raw),
            None => recant_syntax::resolve_import(from, &raw),
        };
        let Ok(path) = resolved else {
            continue;
        };
        let Ok(src) = read(&path) else {
            continue;
        };
        let Ok((tokens, sub_tree)) = concrete(&src) else {
            continue;
        };
        let child_manifest = Manifest::discover_reusing(
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
            known,
        )
        .ok();
        let mut child_known = known.to_vec();
        if let Some(Some(m)) = &child_manifest
            && !child_known.iter().any(|k| k.path() == m.path())
        {
            child_known.push(m.clone());
        }
        let namespace = match kid(imp, Rule::Identifier) {
            Some(id) if is_root => format!("{prefix}{}::", tok_text(toks, id)),
            Some(id) => {
                let alias = tok_text(toks, id);
                let ns = format!("${sid}::{alias}::");
                private_aliases.insert(alias, ns.clone());
                ns
            }
            None => prefix.to_owned(),
        };
        gather(
            &path,
            &sub_tree,
            &tokens,
            &namespace,
            false,
            child_manifest.as_ref(),
            &child_known,
            read,
            scope,
            names,
            aliases,
            visited,
        );
    }
    for decl in header_kids(tree, Rule::Declaration) {
        if let Some(node) =
            kid(decl, Rule::StructDefinition).or_else(|| kid(decl, Rule::EnumDefinition))
            && let Some(id) = kid(node, Rule::Identifier)
        {
            names.insert(format!("record {prefix}{}", tok_text(toks, id)));
        }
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
                let target_raw = tok_text(toks, named);
                let target = if let Some((head, tail)) = target_raw.split_once("::")
                    && let Some(ns) = private_aliases.get(head)
                {
                    format!("{ns}{tail}")
                } else {
                    format!("{prefix}{target_raw}")
                };
                aliases.push((format!("{prefix}{}", tok_text(toks, id)), target));
            }
        }
    }
}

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
