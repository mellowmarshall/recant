#![doc = "CST node builders for concrete monomorphized types and declarations."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::mono_types::{ConstArgExpr, NamedKind, TypeExpr, TypeKind, needs_outer_secret};
use crate::read::kids;
use crate::type_alias::{scalar, token_node};
use recant_ast::span::Span;

#[doc = "Build a `ModernType` CST node for a concrete `TypeExpr`."]
pub(crate) fn build_modern_type(ty: &TypeExpr, tokens: &mut Vec<Token>, span: Span) -> Cst {
    let inner = build_type_inner(&ty.kind, tokens, span);
    let mut kids = Vec::new();
    if needs_outer_secret(ty) {
        kids.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    let start = inner.start;
    let end = inner.end;
    kids.push(inner);
    Cst {
        rule: ModernType,
        start,
        end,
        kids,
    }
}

pub(crate) fn build_type_inner(kind: &TypeKind, tokens: &mut Vec<Token>, span: Span) -> Cst {
    match kind {
        TypeKind::Scalar(rule) => scalar(tokens, *rule, span),
        TypeKind::Named { name, .. } => {
            let id = token_node(tokens, Identifier, name.clone(), Kind::Identifier, span);
            Cst {
                rule: ModernNamedType,
                start: id.start,
                end: id.end,
                kids: vec![id],
            }
        }
        TypeKind::Array(elem, dim) => {
            let elem_cst = build_array_elem(elem, tokens, span);
            let dim_cst = build_const_word(dim, tokens, span);
            Cst {
                rule: ModernArrayType,
                start: elem_cst.start,
                end: dim_cst.end,
                kids: vec![elem_cst, dim_cst],
            }
        }
        TypeKind::Simd(elem, dim) => {
            let elem_cst = build_modern_type(elem, tokens, span);
            let dim_cst = build_const_word(dim, tokens, span);
            Cst {
                rule: ModernSimdType,
                start: elem_cst.start,
                end: dim_cst.end,
                kids: vec![elem_cst, dim_cst],
            }
        }
        TypeKind::Tuple(elems) => {
            let parts: Vec<Cst> = elems
                .iter()
                .map(|e| build_modern_type(e, tokens, span))
                .collect();
            let start = parts.first().map_or(tokens.len(), |c| c.start);
            let end = parts.last().map_or(start, |c| c.end);
            Cst {
                rule: ModernTupleType,
                start,
                end,
                kids: parts,
            }
        }
        TypeKind::Slice(elem) => {
            let inner = build_array_elem(elem, tokens, span);
            Cst {
                rule: ModernSliceType,
                start: inner.start,
                end: inner.end,
                kids: vec![inner],
            }
        }
        TypeKind::Param(name) => {
            let id = token_node(tokens, Identifier, name.clone(), Kind::Identifier, span);
            Cst {
                rule: ModernNamedType,
                start: id.start,
                end: id.end,
                kids: vec![id],
            }
        }
        TypeKind::SelfType => {
            let id = token_node(tokens, Identifier, "Self".into(), Kind::Identifier, span);
            Cst {
                rule: ModernNamedType,
                start: id.start,
                end: id.end,
                kids: vec![id],
            }
        }
    }
}

pub(crate) fn build_array_elem(ty: &TypeExpr, tokens: &mut Vec<Token>, span: Span) -> Cst {
    let secret = needs_outer_secret(ty);
    let inner = match &ty.kind {
        TypeKind::Scalar(r) => scalar(tokens, *r, span),
        TypeKind::Array(..) | TypeKind::Simd(..) | TypeKind::Tuple(..) => {
            build_type_inner(&ty.kind, tokens, span)
        }
        _ => {
            let inner = build_type_inner(&ty.kind, tokens, span);
            let mut kids = Vec::new();
            if secret {
                kids.push(token_node(
                    tokens,
                    SecretQualifier,
                    "secret".into(),
                    Kind::Terminal,
                    span,
                ));
            }
            kids.push(inner);
            return Cst {
                rule: ModernScalarType,
                start: kids[0].start,
                end: kids.last().unwrap().end,
                kids,
            };
        }
    };
    if !secret {
        return inner;
    }
    let sec = token_node(
        tokens,
        SecretQualifier,
        "secret".into(),
        Kind::Terminal,
        span,
    );
    Cst {
        rule: ModernScalarType,
        start: sec.start,
        end: inner.end,
        kids: vec![sec, inner],
    }
}

pub(crate) fn build_const_word(dim: &ConstArgExpr, tokens: &mut Vec<Token>, span: Span) -> Cst {
    match dim {
        ConstArgExpr::Value(v) => {
            let num = token_node(tokens, Number, v.to_string(), Kind::Number(*v), span);
            Cst {
                rule: ConstWord,
                start: num.start,
                end: num.end,
                kids: vec![num],
            }
        }
        ConstArgExpr::Param(name) => {
            let id = token_node(tokens, Identifier, name.clone(), Kind::Identifier, span);
            Cst {
                rule: ConstWord,
                start: id.start,
                end: id.end,
                kids: vec![id],
            }
        }
        ConstArgExpr::Raw(raw) => {
            let lexed = crate::lexer::lex(raw);
            if lexed.errors.is_empty() && !lexed.tokens.is_empty() {
                let stream = crate::parse::Tokens {
                    toks: &lexed.tokens,
                    source: None,
                };
                if let Ok(tree) = crate::engine::run(&stream, ConstWord, 0)
                    && tree.end == lexed.tokens.len()
                {
                    return crate::type_generics::clone_cst_into(
                        &tree,
                        &lexed.tokens,
                        tokens,
                        Some(span),
                    );
                }
            }
            let id = token_node(tokens, Identifier, raw.clone(), Kind::Identifier, span);
            Cst {
                rule: ConstWord,
                start: id.start,
                end: id.end,
                kids: vec![id],
            }
        }
    }
}

#[doc = "Rewrite a declaration CST node to hold a concrete `TypeExpr`."]
pub(crate) fn rewrite_decl_node(
    decl: &mut Cst,
    var_name: Cst,
    ty: &TypeExpr,
    tokens: &mut Vec<Token>,
    span: Span,
    is_enum: bool,
) {
    let mut parts: Vec<Cst> = kids(decl, SecretQualifier).into_iter().cloned().collect();
    if needs_outer_secret(ty) && parts.is_empty() {
        parts.push(token_node(
            tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    match &ty.kind {
        TypeKind::Scalar(rule) => {
            decl.rule = VariableDeclaration;
            parts.push(var_name);
            parts.push(scalar(tokens, *rule, span));
        }
        TypeKind::Named {
            name,
            explicit_kind,
            ..
        } => {
            let enum_flag = is_enum || *explicit_kind == Some(NamedKind::Enum);
            decl.rule = if enum_flag {
                EnumDeclaration
            } else {
                StructDeclaration
            };
            parts.push(token_node(
                tokens,
                Identifier,
                name.clone(),
                Kind::Identifier,
                span,
            ));
            parts.push(var_name);
            if !enum_flag {
                parts.push(Cst {
                    rule: ModernNamedType,
                    start: decl.start,
                    end: decl.end,
                    kids: Vec::new(),
                });
            }
        }
        TypeKind::Array(elem, dim) => {
            decl.rule = ArrayDeclaration;
            parts.push(var_name);
            parts.push(build_array_elem(elem, tokens, span));
            parts.push(build_const_word(dim, tokens, span));
        }
        TypeKind::Simd(elem, dim) => {
            decl.rule = ArrayDeclaration;
            parts.push(var_name);
            let elem_cst = build_array_elem(elem, tokens, span);
            let dim_cst = build_const_word(dim, tokens, span);
            let marker = crate::ed2027_simd::simd_marker(elem_cst.start, dim_cst.end);
            parts.extend([elem_cst, dim_cst, marker]);
        }
        TypeKind::Tuple(_) => {
            decl.rule = VariableDeclaration;
            parts.push(var_name);
            parts.push(build_type_inner(&ty.kind, tokens, span));
        }
        TypeKind::Slice(elem) => {
            decl.rule = SliceDeclaration;
            parts.push(var_name);
            parts.push(build_array_elem(elem, tokens, span));
        }
        TypeKind::Param(_) | TypeKind::SelfType => {}
    }
    decl.kids = parts;
}
