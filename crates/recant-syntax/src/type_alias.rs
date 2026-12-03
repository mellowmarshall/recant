use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::span::Span;
use crate::structs::StructLayout;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(crate) struct Alias {
    pub(crate) kind: AliasKind,
    pub(crate) secret: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum AliasKind {
    Scalar(Rule),
    Array(Rule, Token),
    Named(String, bool),
}

pub(crate) fn prepare(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    layout: &StructLayout,
) -> Result<HashMap<String, Alias>, Diagnostic> {
    let reader = Reader::new(tokens);
    let mut raw = HashMap::new();
    let mut records: HashSet<String> = layout
        .types
        .keys()
        .map(|s| s.trim_start_matches("enum ").to_owned())
        .collect();
    let mut names: HashSet<String> = layout
        .consts
        .keys()
        .cloned()
        .chain(records.iter().cloned())
        .chain(layout.aliases.keys().cloned())
        .collect();
    for decl in header_kids(tree, Declaration) {
        let node = &decl.kids[0];
        if !matches!(
            node.rule,
            TypeAlias | StructDefinition | EnumDefinition | ConstDeclaration
        ) {
            continue;
        }
        let id = kids(node, Identifier)[0];
        let name = reader.name(id)?;
        if node.rule == TypeAlias {
            if !names.insert(name.text.clone()) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    name.span,
                    format!("type `{}` is declared twice", name.text),
                ));
            }
            raw.insert(name.text, kids(node, ModernType)[0].clone());
        } else {
            if raw.contains_key(&name.text) || layout.aliases.contains_key(&name.text) {
                return Err(Diagnostic::new(
                    Code::Duplicate,
                    name.span,
                    format!("`{}` has the name of a type alias", name.text),
                ));
            }
            names.insert(name.text.clone());
            if matches!(node.rule, StructDefinition | EnumDefinition) {
                records.insert(name.text);
            }
        }
    }
    for proc in kids(tree, Procedure) {
        let name = reader.name(kids(proc, Identifier)[0])?;
        if raw.contains_key(&name.text) || layout.aliases.contains_key(&name.text) {
            return Err(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("procedure `{}` has the name of a type alias", name.text),
            ));
        }
    }
    let mut resolved = layout.aliases.clone();
    let mut pending: Vec<_> = raw.keys().cloned().collect();
    pending.sort();
    for name in pending {
        resolve(
            &name,
            &raw,
            &records,
            &reader,
            &mut resolved,
            &mut HashSet::new(),
        )?;
    }
    expand(tree, tokens, &resolved)?;
    Ok(resolved)
}

fn resolve(
    name: &str,
    raw: &HashMap<String, Cst>,
    records: &HashSet<String>,
    reader: &Reader<'_>,
    resolved: &mut HashMap<String, Alias>,
    visiting: &mut HashSet<String>,
) -> Result<Alias, Diagnostic> {
    if let Some(alias) = resolved.get(name) {
        return Ok(alias.clone());
    }
    let node = &raw[name];
    if visiting.len() >= 128 || !visiting.insert(name.to_owned()) {
        return Err(Diagnostic::new(
            Code::UnknownStruct,
            reader.span(node),
            format!("cyclic type alias `{name}`"),
        ));
    }
    let alias = read_type(node, records, reader, &mut |target, span| {
        if raw.contains_key(target) || resolved.contains_key(target) {
            resolve(target, raw, records, reader, resolved, visiting)
        } else if records.contains(target) {
            Ok(Alias {
                kind: AliasKind::Named(target.to_owned(), false),
                secret: false,
            })
        } else {
            Err(Diagnostic::new(
                Code::UnknownStruct,
                span,
                format!("unknown type `{target}`"),
            ))
        }
    })?;
    visiting.remove(name);
    resolved.insert(name.to_owned(), alias.clone());
    Ok(alias)
}

fn read_type(
    node: &Cst,
    records: &HashSet<String>,
    reader: &Reader<'_>,
    lookup: &mut impl FnMut(&str, Span) -> Result<Alias, Diagnostic>,
) -> Result<Alias, Diagnostic> {
    let mut alias = match node.rule {
        ModernType | ModernScalarType => {
            read_type(node.kids.last().unwrap(), records, reader, lookup)?
        }
        ScalarType => Alias {
            kind: AliasKind::Scalar(node.kids[0].rule),
            secret: false,
        },
        ModernArrayType => {
            let element = node
                .kids
                .iter()
                .find(|k| matches!(k.rule, ModernScalarType | ScalarType))
                .unwrap();
            let elem = read_type(element, records, reader, lookup)?;
            let AliasKind::Scalar(rule) = elem.kind else {
                return Err(Diagnostic::new(
                    Code::TypeMismatch,
                    reader.span(element),
                    "array element type must be scalar",
                ));
            };
            let size = kids(node, ConstWord)[0];
            let leaf = crate::read::leaf(size);
            let mut token = reader.toks[leaf.start].clone();
            token.text = reader.toks[leaf.start..leaf.end]
                .iter()
                .map(|t| t.text.as_str())
                .collect();
            token.span = reader.span(size);
            Alias {
                kind: AliasKind::Array(rule, token),
                secret: elem.secret,
            }
        }
        ModernNamedType => {
            let id = kids(node, Identifier)[0];
            let name = reader.name(id)?;
            let mut alias = lookup(&name.text, name.span)?;
            if reader.toks[node.start].text == "enum" && records.contains(&name.text) {
                alias.kind = AliasKind::Named(name.text, true);
            }
            alias
        }
        _ => return Err(reader.odd(node)),
    };
    alias.secret |= node.kids.iter().any(|k| k.rule == SecretQualifier);
    Ok(alias)
}

fn token_node(tokens: &mut Vec<Token>, rule: Rule, text: String, kind: Kind, span: Span) -> Cst {
    let start = tokens.len();
    tokens.push(Token { kind, text, span });
    Cst {
        rule,
        start,
        end: start + 1,
        kids: Vec::new(),
    }
}

fn scalar(tokens: &mut Vec<Token>, rule: Rule, span: Span) -> Cst {
    let text = crate::types::ScalarType::from_rule(rule)
        .unwrap()
        .name()
        .to_owned();
    let node = token_node(tokens, rule, text, Kind::Terminal, span);
    Cst {
        rule: ScalarType,
        start: node.start,
        end: node.end,
        kids: vec![node],
    }
}

fn expand(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    node.kids.retain(|k| {
        !(k.rule == Declaration && k.kids.first().is_some_and(|c| c.rule == TypeAlias))
    });
    if node.rule == Parameter {
        let explicit = kids(node, SecretQualifier).len();
        let decl = node
            .kids
            .iter()
            .find(|k| k.rule == ParameterDeclaration)
            .and_then(|k| k.kids.first());
        if explicit > 0 && decl.is_some_and(|d| !kids(d, SecretQualifier).is_empty()) {
            return Err(Diagnostic::new(
                Code::Syntax,
                Reader::new(tokens).span(node),
                "duplicate `secret` qualifier on parameter",
            ));
        }
    }
    if node.rule == ModernScalarType {
        let span = Reader::new(tokens).span(node);
        let alias = read_type(
            node,
            &HashSet::new(),
            &Reader::new(tokens),
            &mut |name, span| {
                aliases.get(name).cloned().ok_or_else(|| {
                    Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
                })
            },
        )?;
        let AliasKind::Scalar(rule) = alias.kind else {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "this position requires a scalar type alias",
            ));
        };
        *node = scalar(tokens, rule, span);
        if alias.secret {
            node.kids.push(token_node(
                tokens,
                SecretQualifier,
                "secret".into(),
                Kind::Terminal,
                span,
            ));
        }
        return Ok(());
    }
    if matches!(node.rule, StructDeclaration | EnumDeclaration) {
        let ids = kids(node, Identifier);
        if let [ty, name] = ids.as_slice() {
            let type_name = Reader::new(tokens).name(ty)?;
            if let Some(alias) = aliases.get(&type_name.text) {
                let name = (*name).clone();
                let explicit = kids(node, SecretQualifier);
                if explicit.len() > 1 {
                    return Err(Diagnostic::new(
                        Code::Syntax,
                        Reader::new(tokens).span(node),
                        "duplicate `secret` qualifier on declaration",
                    ));
                }
                let mut parts: Vec<Cst> = explicit.into_iter().cloned().collect();
                if alias.secret && parts.is_empty() {
                    parts.push(token_node(
                        tokens,
                        SecretQualifier,
                        "secret".into(),
                        Kind::Terminal,
                        type_name.span,
                    ));
                }
                match &alias.kind {
                    AliasKind::Scalar(rule) => {
                        node.rule = VariableDeclaration;
                        parts.extend([name, scalar(tokens, *rule, type_name.span)]);
                    }
                    AliasKind::Array(rule, length) => {
                        node.rule = ArrayDeclaration;
                        let rule_len = if length.kind == Kind::Identifier {
                            Identifier
                        } else {
                            Number
                        };
                        let len = token_node(
                            tokens,
                            rule_len,
                            length.text.clone(),
                            length.kind,
                            type_name.span,
                        );
                        let size = Cst {
                            rule: ConstWord,
                            start: len.start,
                            end: len.end,
                            kids: vec![len],
                        };
                        parts.extend([name, scalar(tokens, *rule, type_name.span), size]);
                    }
                    AliasKind::Named(target, is_enum) => {
                        node.rule = if *is_enum {
                            EnumDeclaration
                        } else {
                            StructDeclaration
                        };
                        parts.extend([
                            token_node(
                                tokens,
                                Identifier,
                                target.clone(),
                                Kind::Identifier,
                                type_name.span,
                            ),
                            name,
                        ]);
                        if !is_enum {
                            parts.push(Cst {
                                rule: ModernNamedType,
                                start: node.start,
                                end: node.end,
                                kids: Vec::new(),
                            });
                        }
                    }
                }
                node.kids = parts;
            }
        }
    }
    for child in &mut node.kids {
        expand(child, tokens, aliases)?;
    }
    let scalar_secret = matches!(node.rule, LocalStatement | LetStatement | ArrayDeclaration)
        && kids(node, ScalarType)
            .iter()
            .any(|ty| !kids(ty, SecretQualifier).is_empty());
    if scalar_secret && kids(node, SecretQualifier).is_empty() {
        let span = Reader::new(tokens).span(node);
        node.kids.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    if node.rule == Parameter
        && !kids(node, SecretQualifier).is_empty()
        && let Some(decl) = node
            .kids
            .iter_mut()
            .find(|k| k.rule == ParameterDeclaration)
            .and_then(|k| k.kids.first_mut())
    {
        decl.kids.retain(|k| k.rule != SecretQualifier);
    }
    Ok(())
}
