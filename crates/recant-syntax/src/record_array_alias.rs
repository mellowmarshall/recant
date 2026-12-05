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
        )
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
        kind @ AliasKind::Array(..) => {
            node.kids[at] = array_type(tokens, &kind, span);
        }
    }
    Ok(())
}
