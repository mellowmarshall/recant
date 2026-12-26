use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::type_alias::{Alias, AliasKind, read_type, scalar, token_node};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashMap;

pub(crate) fn array_type(tokens: &mut Vec<Token>, element: &AliasKind, span: Span) -> Cst {
    match element {
        AliasKind::Scalar(rule) => scalar(tokens, *rule, span),
        AliasKind::Named(name, _) => {
            let id = token_node(tokens, Identifier, name.clone(), Kind::Identifier, span);
            Cst {
                rule: ModernNamedType,
                start: id.start,
                end: id.end,
                kids: vec![id],
            }
        }
        AliasKind::Array(element, length) => {
            let start = tokens.len();
            let kids = vec![
                array_type(tokens, element, span),
                length.insert(tokens, span),
            ];
            Cst {
                rule: ModernArrayType,
                start,
                end: tokens.len(),
                kids,
            }
        }
        AliasKind::Simd(rule, length) => {
            let start = tokens.len();
            let elem = scalar(tokens, *rule, span);
            let size = length.insert(tokens, span);
            let end = tokens.len();
            let marker = crate::ed2027_simd::simd_marker(start, end);
            Cst {
                rule: ModernArrayType,
                start,
                end,
                kids: vec![elem, size, marker],
            }
        }
    }
}

pub(crate) fn expand_array(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    let Some(at) = node.kids.iter().position(|k| {
        matches!(
            k.rule,
            ModernScalarType | ModernNamedType | ModernArrayType | ModernTupleType
        ) || (k.rule == ModernSimdType && !k.kids.is_empty())
    }) else {
        return Ok(());
    };
    let span = Reader::new(tokens).span(&node.kids[at]);
    let alias = read_type(&node.kids[at], &Reader::new(tokens), &mut |name, span| {
        aliases.get(name).cloned().ok_or_else(|| {
            Diagnostic::new(Code::UnknownStruct, span, format!("unknown type `{name}`"))
        })
    })?;
    if alias.secret && kids(node, SecretQualifier).is_empty() {
        node.kids.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    match alias.kind {
        AliasKind::Scalar(rule) => node.kids[at] = scalar(tokens, rule, span),
        AliasKind::Named(name, is_enum) => {
            let size = crate::const_word::text(kids(node, ConstWord)[0], tokens);
            let name = if is_enum {
                crate::enums::type_key(&name)
            } else {
                name
            };
            let ty = token_node(
                tokens,
                Identifier,
                format!("[{name};{size}]"),
                Kind::Identifier,
                span,
            );
            node.kids.remove(at);
            node.kids.insert(0, ty);
            node.rule = StructDeclaration;
        }
        kind @ (AliasKind::Array(..) | AliasKind::Simd(..)) => {
            node.kids[at] = array_type(tokens, &kind, span);
        }
    }
    Ok(())
}

pub(crate) fn expand_named_decl(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    let ids = kids(node, Identifier);
    let [ty, name] = ids.as_slice() else {
        return Ok(());
    };
    let type_name = Reader::new(tokens).name(ty)?;
    let Some(alias) = aliases.get(&type_name.text) else {
        return Ok(());
    };
    let bare_modern = node.rule == StructDeclaration && crate::read_decl::infer_enum(node);
    if !bare_modern {
        if node.rule == StructDeclaration && !matches!(alias.kind, AliasKind::Named(_, false)) {
            return Err(Diagnostic::new(
                Code::UnknownStruct,
                type_name.span,
                format!("unknown struct type `{}`", type_name.text),
            ));
        }
        if node.rule == EnumDeclaration && !matches!(alias.kind, AliasKind::Named(_, true)) {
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
            parts.extend([name, array_type(tokens, element, type_name.span), size]);
        }
        AliasKind::Simd(rule, length) => {
            node.rule = ArrayDeclaration;
            let (elem, size, marker) =
                crate::ed2027_simd::build_simd_parts(tokens, *rule, length, type_name.span);
            parts.extend([name, elem, size, marker]);
        }
        AliasKind::Named(target, is_enum) => {
            node.rule = if *is_enum {
                EnumDeclaration
            } else {
                StructDeclaration
            };
            let id = token_node(
                tokens,
                Identifier,
                target.clone(),
                Kind::Identifier,
                type_name.span,
            );
            parts.extend([id, name]);
        }
    }
    node.kids = parts;
    Ok(())
}
