use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::StructLayout;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(crate) struct Alias {
    pub(crate) kind: AliasKind,
    pub(crate) secret: bool,
}

impl Alias {
    pub(crate) fn imported(&self) -> Self {
        let mut copy = self.clone();
        if let AliasKind::Array(_, length) = &mut copy.kind {
            length.mark_imported();
        }
        copy
    }
}

#[derive(Clone, Debug)]
pub(crate) enum AliasKind {
    Scalar(Rule),
    Array(Box<AliasKind>, crate::const_word::Syntax),
    Named(String, bool),
}

pub(crate) fn prepare(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    layout: &mut StructLayout,
) -> Result<HashMap<String, Alias>, Diagnostic> {
    layout.bound_underscore |= crate::const_fn_generics::binds_underscore(tree, tokens);
    let reader = Reader::new(tokens);
    let mut raw = HashMap::new();
    let mut const_functions = HashSet::new();
    let mut structs: HashSet<String> = layout
        .types
        .keys()
        .filter(|s| !s.starts_with("enum "))
        .cloned()
        .collect();
    let mut enums: HashSet<String> = layout
        .types
        .keys()
        .filter_map(|s| s.strip_prefix("enum ").map(str::to_owned))
        .collect();
    let mut names: HashSet<String> = layout
        .consts
        .keys()
        .cloned()
        .chain(structs.iter().cloned())
        .chain(enums.iter().cloned())
        .chain(layout.aliases.keys().cloned())
        .chain(layout.const_fns.keys().cloned())
        .collect();
    for decl in header_kids(tree, Declaration) {
        let node = &decl.kids[0];
        if !matches!(
            node.rule,
            TypeAlias | StructDefinition | EnumDefinition | ConstDeclaration | ConstFunction
        ) {
            continue;
        }
        let id = kids(node, Identifier)[0];
        let name = reader.name(id)?;
        if node.rule == ConstFunction {
            if !names.insert(name.text.clone()) {
                return Err(crate::const_fn::invalid(
                    name.span,
                    "const fn name collides with a declaration",
                ));
            }
            const_functions.insert(name.text.clone());
        } else if const_functions.contains(&name.text) || layout.const_fns.contains_key(&name.text)
        {
            return Err(crate::const_fn::invalid(
                name.span,
                "declaration name collides with a const fn",
            ));
        }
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
            if node.rule == StructDefinition {
                structs.insert(name.text);
            } else if node.rule == EnumDefinition {
                enums.insert(name.text);
            }
        }
    }
    for proc in kids(tree, Procedure) {
        let name = reader.name(kids(proc, Identifier)[0])?;
        if raw.contains_key(&name.text)
            || layout.aliases.contains_key(&name.text)
            || const_functions.contains(&name.text)
            || layout.const_fns.contains_key(&name.text)
        {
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
            &structs,
            &enums,
            &reader,
            &mut resolved,
            &mut HashSet::new(),
        )?;
    }
    let mut types = resolved.clone();
    for (names, is_enum) in [(&structs, false), (&enums, true)] {
        for name in names {
            types.entry(name.clone()).or_insert_with(|| Alias {
                kind: AliasKind::Named(name.clone(), is_enum),
                secret: false,
            });
        }
    }
    types.entry("word".into()).or_insert(Alias {
        kind: AliasKind::Scalar(Identifier),
        secret: false,
    });
    expand(tree, tokens, &types)?;
    crate::const_word::register_records(tree, tokens, layout)?;
    Ok(resolved)
}

pub(crate) fn resolve(
    name: &str,
    raw: &HashMap<String, Cst>,
    structs: &HashSet<String>,
    enums: &HashSet<String>,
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
    let mut alias = read_type(node, reader, &mut |target, span| {
        if raw.contains_key(target) || resolved.contains_key(target) {
            resolve(target, raw, structs, enums, reader, resolved, visiting)
        } else if structs.contains(target) {
            Ok(Alias {
                kind: AliasKind::Named(target.to_owned(), false),
                secret: false,
            })
        } else if enums.contains(target) {
            Ok(Alias {
                kind: AliasKind::Named(target.to_owned(), true),
                secret: false,
            })
        } else if target == "word" {
            Ok(Alias {
                kind: AliasKind::Scalar(Identifier),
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
    if let AliasKind::Array(_, length) = &mut alias.kind
        && length.is_imported()
    {
        length.reanchor(reader.span(node));
    }
    visiting.remove(name);
    resolved.insert(name.to_owned(), alias.clone());
    Ok(alias)
}

pub(crate) fn read_type(
    node: &Cst,
    reader: &Reader<'_>,
    lookup: &mut impl FnMut(&str, Span) -> Result<Alias, Diagnostic>,
) -> Result<Alias, Diagnostic> {
    let mut alias = match node.rule {
        ModernType | ModernScalarType => read_type(node.kids.last().unwrap(), reader, lookup)?,
        ScalarType => Alias {
            kind: AliasKind::Scalar(node.kids[0].rule),
            secret: false,
        },
        ModernTupleType => crate::tuples::read_type(node, reader, lookup)?,
        ModernArrayType => {
            let element = node
                .kids
                .iter()
                .find(|k| {
                    matches!(
                        k.rule,
                        ModernScalarType | ScalarType | ModernArrayType | ModernTupleType
                    )
                })
                .unwrap();
            let elem = read_type(element, reader, lookup)?;
            let size = kids(node, ConstWord)[0];
            let syntax = crate::const_word::Syntax::capture(size, reader.toks);
            Alias {
                kind: AliasKind::Array(Box::new(elem.kind), syntax),
                secret: elem.secret,
            }
        }
        ModernNamedType => {
            let id = kids(node, Identifier)[0];
            let name = reader.name(id)?;
            let alias = lookup(&name.text, name.span)?;
            match (reader.toks[node.start].text.as_str(), &alias.kind) {
                ("struct", AliasKind::Named(_, false)) | ("enum", AliasKind::Named(_, true)) => {
                    alias
                }
                ("struct", _) => {
                    return Err(Diagnostic::new(
                        Code::UnknownStruct,
                        name.span,
                        format!("unknown struct type `{}`", name.text),
                    ));
                }
                ("enum", _) => {
                    return Err(Diagnostic::new(
                        Code::UnknownStruct,
                        name.span,
                        format!("unknown enum type `{}`", name.text),
                    ));
                }
                _ => alias,
            }
        }
        _ => return Err(reader.odd(node)),
    };
    alias.secret |= node.kids.iter().any(|k| k.rule == SecretQualifier);
    Ok(alias)
}

pub(crate) fn token_node(
    tokens: &mut Vec<Token>,
    rule: Rule,
    text: String,
    kind: Kind,
    span: Span,
) -> Cst {
    let start = tokens.len();
    tokens.push(Token { kind, text, span });
    Cst {
        rule,
        start,
        end: start + 1,
        kids: Vec::new(),
    }
}

pub(crate) fn scalar(tokens: &mut Vec<Token>, rule: Rule, span: Span) -> Cst {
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

pub(crate) fn expand(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    if node.rule == ConstFunction {
        crate::const_fn_parse::aliases(node, tokens, aliases);
        return Ok(());
    }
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
    crate::tuples::expand(node, tokens, aliases)?;
    crate::assoc_consts::aliases(node, tokens, aliases);
    crate::local_records::expand_type(node, tokens, aliases)?;
    if matches!(node.rule, TupleVariant | VariantField) {
        crate::enum_records::expand_types(node, tokens, aliases)?;
    }
    crate::ed2027_angles::check_slice_scalar(node, tokens, aliases)?;
    if node.rule == ModernScalarType {
        let span = Reader::new(tokens).span(node);
        let alias = read_type(node, &Reader::new(tokens), &mut |name, span| {
            aliases.get(name).cloned().ok_or_else(|| {
                Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
            })
        })?;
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
                let bare_modern =
                    node.rule == StructDeclaration && crate::read_decl::infer_enum(node);
                if !bare_modern {
                    if node.rule == StructDeclaration
                        && !matches!(alias.kind, AliasKind::Named(_, false))
                    {
                        return Err(Diagnostic::new(
                            Code::UnknownStruct,
                            type_name.span,
                            format!("unknown struct type `{}`", type_name.text),
                        ));
                    }
                    if node.rule == EnumDeclaration
                        && !matches!(alias.kind, AliasKind::Named(_, true))
                    {
                        return Err(Diagnostic::new(
                            Code::UnknownStruct,
                            type_name.span,
                            format!("unknown enum type `{}`", type_name.text),
                        ));
                    }
                }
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
                    AliasKind::Array(element, length) => {
                        node.rule = ArrayDeclaration;
                        let size = length.insert(tokens, type_name.span);
                        parts.extend([
                            name,
                            crate::record_array_alias::array_type(tokens, element, type_name.span),
                            size,
                        ]);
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
                    }
                }
                node.kids = parts;
            }
        }
    }
    if node.rule == ArrayDeclaration {
        crate::record_array_alias::expand_array(node, tokens, aliases)?;
    }
    for child in &mut node.kids {
        if node.rule == ConstDeclaration && child.rule == ModernType {
            continue;
        }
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
