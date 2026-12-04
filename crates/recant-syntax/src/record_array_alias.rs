use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::read::{Reader, kids};
use crate::span::Span;
use crate::type_alias::{Alias, AliasKind, read_type, scalar, token_node};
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
        AliasKind::Array(..) => unreachable!("nested arrays refused"),
    }
}

pub(crate) fn expand_array(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    aliases: &HashMap<String, Alias>,
) -> Result<(), Diagnostic> {
    let Some(at) = node
        .kids
        .iter()
        .position(|k| matches!(k.rule, ModernScalarType | ModernNamedType))
    else {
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
            let size = Reader::new(tokens).const_word(kids(node, ConstWord)[0])?;
            let size = match size {
                crate::structs::ConstWord::Lit(v, _) => v.to_string(),
                crate::structs::ConstWord::Ident(n) => n.text,
            };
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
            node.kids.retain(|k| k.rule != ConstWord);
            node.kids.insert(0, ty);
            node.rule = StructDeclaration;
        }
        AliasKind::Array(..) => {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "nested array element types are not supported",
            ));
        }
    }
    Ok(())
}
