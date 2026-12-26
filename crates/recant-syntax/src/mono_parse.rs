#![doc = "Parsing generic parameters, arguments, and type expressions from CST nodes."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParam, GenericParamKind, NamedKind, TraitBoundSpec, TypeExpr,
    TypeKind,
};
use crate::read::{Reader, kids, leaf};
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

pub(crate) fn parse_generic_params(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    outer_types: &HashSet<String>,
    outer_consts: &HashSet<String>,
) -> Result<Vec<GenericParam>, Diagnostic> {
    let reader = Reader::new(tokens);
    let mut out = Vec::new();
    let mut local_types = outer_types.clone();
    let mut local_consts = outer_consts.clone();
    for list in kids(node, ConstParameters) {
        for child in &list.kids {
            match child.rule {
                ConstParameter => {
                    if let Some(id) = kids(child, Identifier).first() {
                        local_consts.insert(reader.name(id)?.text);
                    }
                }
                TypeParameter => {
                    if let Some(id) = kids(child, Identifier).first() {
                        local_types.insert(reader.name(id)?.text);
                    }
                }
                _ => {}
            }
        }
    }
    for list in kids(node, ConstParameters) {
        for child in &list.kids {
            match child.rule {
                ConstParameter => {
                    let ids = kids(child, Identifier);
                    if let Some(ty) = ids.get(1) {
                        let ty_name = reader.name(ty)?;
                        if ty_name.text != "usize" {
                            return Err(Diagnostic::new(
                                Code::InvalidConst,
                                ty_name.span,
                                format!(
                                    "const generic parameter type must be `u32` or `usize`, found `{}`",
                                    ty_name.text
                                ),
                            ));
                        }
                    }
                    let name = reader.name(ids[0])?;
                    local_consts.insert(name.text.clone());
                    out.push(GenericParam {
                        name,
                        kind: GenericParamKind::Const,
                    });
                }
                TypeParameter => {
                    let name = reader.name(kids(child, Identifier)[0])?;
                    local_types.insert(name.text.clone());
                    let mut bounds = Vec::new();
                    for blist in kids(child, TraitBounds) {
                        for bound in kids(blist, TraitBound) {
                            let trait_id = reader.name(kids(bound, Identifier)[0])?;
                            let ta_kids = kids(bound, TypeConstArguments);
                            let args = if let Some(ta) = ta_kids.first() {
                                parse_raw_args(ta, tokens, layout, &local_types, &local_consts)?
                            } else {
                                Vec::new()
                            };
                            bounds.push(TraitBoundSpec {
                                trait_name: trait_id.text,
                                args,
                                span: reader.span(bound),
                            });
                        }
                    }
                    out.push(GenericParam {
                        name,
                        kind: GenericParamKind::Type { bounds },
                    });
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

pub(crate) fn parse_raw_args(
    args_node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    type_params: &HashSet<String>,
    const_params: &HashSet<String>,
) -> Result<Vec<GenericArg>, Diagnostic> {
    let reader = Reader::new(tokens);
    let mut out = Vec::new();
    for child in &args_node.kids {
        match child.rule {
            ModernType => {
                out.push(GenericArg::Type(parse_type_expr(
                    child,
                    tokens,
                    layout,
                    type_params,
                    const_params,
                )?));
            }
            ConstWord => {
                if let Some(id) = single_ident(child, &reader) {
                    if id.text == "_" {
                        out.push(GenericArg::Hole);
                    } else if const_params.contains(&id.text) {
                        out.push(GenericArg::Const(ConstArgExpr::Param(id.text)));
                    } else if let Ok(v) = crate::const_generics_infer::word(child, tokens, layout) {
                        out.push(GenericArg::Const(ConstArgExpr::Value(v)));
                    } else if id.text == "Self" {
                        out.push(GenericArg::Type(TypeExpr {
                            secret: false,
                            kind: TypeKind::SelfType,
                        }));
                    } else if type_params.contains(&id.text) {
                        out.push(GenericArg::Type(TypeExpr {
                            secret: false,
                            kind: TypeKind::Param(id.text),
                        }));
                    } else {
                        out.push(GenericArg::Type(TypeExpr::named(id.text, Vec::new())));
                    }
                } else if let Ok(v) = crate::const_generics_infer::word(child, tokens, layout) {
                    out.push(GenericArg::Const(ConstArgExpr::Value(v)));
                } else {
                    out.push(GenericArg::Const(ConstArgExpr::Raw(
                        crate::const_word::text(child, tokens),
                    )));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

pub(crate) fn parse_expected_args(
    args_node: &Cst,
    expected: &[GenericParam],
    tokens: &[Token],
    layout: &StructLayout,
    type_params: &HashSet<String>,
    const_params: &HashSet<String>,
    bound_underscore: bool,
) -> Result<Vec<GenericArg>, Diagnostic> {
    let reader = Reader::new(tokens);
    let items: Vec<&Cst> = args_node
        .kids
        .iter()
        .filter(|k| matches!(k.rule, ModernType | ConstWord))
        .collect();
    if items.len() != expected.len() {
        return Err(Diagnostic::new(
            Code::GenericArity,
            reader.span(args_node),
            format!(
                "expected {} generic argument(s), found {}",
                expected.len(),
                items.len()
            ),
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for (item, param) in items.into_iter().zip(expected) {
        match (&param.kind, item.rule) {
            (GenericParamKind::Type { .. }, ModernType) => {
                out.push(GenericArg::Type(parse_type_expr(
                    item,
                    tokens,
                    layout,
                    type_params,
                    const_params,
                )?));
            }
            (GenericParamKind::Type { .. }, ConstWord) => {
                let Some(id) = single_ident(item, &reader) else {
                    return Err(Diagnostic::new(
                        Code::GenericArity,
                        reader.span(item),
                        format!(
                            "expected a type argument for `{}`, found a constant expression",
                            param.name.text
                        ),
                    ));
                };
                if id.text == "_" && !bound_underscore {
                    out.push(GenericArg::Hole);
                } else if id.text == "Self" {
                    out.push(GenericArg::Type(TypeExpr {
                        secret: false,
                        kind: TypeKind::SelfType,
                    }));
                } else if type_params.contains(&id.text) {
                    out.push(GenericArg::Type(TypeExpr {
                        secret: false,
                        kind: TypeKind::Param(id.text),
                    }));
                } else {
                    out.push(GenericArg::Type(TypeExpr::named(id.text, Vec::new())));
                }
            }
            (GenericParamKind::Const, ModernType) => {
                return Err(Diagnostic::new(
                    Code::GenericArity,
                    reader.span(item),
                    format!(
                        "expected a const argument for `{}`, found a type",
                        param.name.text
                    ),
                ));
            }
            (GenericParamKind::Const, ConstWord) => {
                if !bound_underscore && single_ident(item, &reader).is_some_and(|n| n.text == "_") {
                    out.push(GenericArg::Hole);
                } else if let Some(id) =
                    single_ident(item, &reader).filter(|n| const_params.contains(&n.text))
                {
                    out.push(GenericArg::Const(ConstArgExpr::Param(id.text)));
                } else if let Ok(v) = crate::const_generics_infer::word(item, tokens, layout) {
                    out.push(GenericArg::Const(ConstArgExpr::Value(v)));
                } else if contains_any_ident(item, &reader, const_params) {
                    out.push(GenericArg::Const(ConstArgExpr::Raw(
                        crate::const_word::text(item, tokens),
                    )));
                } else {
                    let v = crate::const_generics_infer::word(item, tokens, layout)?;
                    out.push(GenericArg::Const(ConstArgExpr::Value(v)));
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

pub(crate) fn parse_type_expr(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    type_params: &HashSet<String>,
    const_params: &HashSet<String>,
) -> Result<TypeExpr, Diagnostic> {
    let reader = Reader::new(tokens);
    let has_secret = !kids(node, SecretQualifier).is_empty();
    let mut ty = match node.rule {
        ModernType | ModernScalarType => {
            let inner = node
                .kids
                .iter()
                .rev()
                .find(|k| k.rule != SecretQualifier)
                .ok_or_else(|| reader.odd(node))?;
            parse_type_expr(inner, tokens, layout, type_params, const_params)?
        }
        ScalarType => TypeExpr {
            secret: false,
            kind: TypeKind::Scalar(node.kids[0].rule),
        },
        ModernTupleType => {
            let elems = kids(node, ModernType)
                .into_iter()
                .map(|m| parse_type_expr(m, tokens, layout, type_params, const_params))
                .collect::<Result<Vec<_>, _>>()?;
            TypeExpr {
                secret: false,
                kind: TypeKind::Tuple(elems),
            }
        }
        ModernSimdType => {
            let elem_node = node
                .kids
                .iter()
                .find(|k| {
                    matches!(
                        k.rule,
                        ModernType | ScalarType | ModernScalarType | ModernNamedType
                    )
                })
                .ok_or_else(|| reader.odd(node))?;
            let elem = parse_type_expr(elem_node, tokens, layout, type_params, const_params)?;
            let dim = parse_const_dim(kids(node, ConstWord)[0], tokens, layout, const_params)?;
            TypeExpr {
                secret: false,
                kind: TypeKind::Simd(Box::new(elem), dim),
            }
        }
        ModernArrayType | ArrayDeclaration => {
            let elem_node = node
                .kids
                .iter()
                .find(|k| {
                    matches!(
                        k.rule,
                        ModernSimdType
                            | ModernTupleType
                            | ModernArrayType
                            | ModernScalarType
                            | ScalarType
                    )
                })
                .ok_or_else(|| reader.odd(node))?;
            let elem = parse_type_expr(elem_node, tokens, layout, type_params, const_params)?;
            let dim = parse_const_dim(kids(node, ConstWord)[0], tokens, layout, const_params)?;
            let kind = if crate::ed2027_simd::is_simd_node(node) {
                TypeKind::Simd(Box::new(elem), dim)
            } else {
                TypeKind::Array(Box::new(elem), dim)
            };
            TypeExpr {
                secret: false,
                kind,
            }
        }
        ModernSliceType | SliceDeclaration => {
            let elem_node = node
                .kids
                .iter()
                .find(|k| matches!(k.rule, ModernScalarType | ScalarType))
                .ok_or_else(|| reader.odd(node))?;
            let elem = parse_type_expr(elem_node, tokens, layout, type_params, const_params)?;
            TypeExpr {
                secret: false,
                kind: TypeKind::Slice(Box::new(elem)),
            }
        }
        ModernNamedType | StructDeclaration | EnumDeclaration => {
            let name = reader.name(kids(node, Identifier)[0])?.text;
            let explicit_kind = match node.rule {
                ModernNamedType => match tokens.get(node.start).map(|t| t.text.as_str()) {
                    Some("struct") => Some(NamedKind::Struct),
                    Some("enum") => Some(NamedKind::Enum),
                    _ => None,
                },
                EnumDeclaration => Some(NamedKind::Enum),
                _ if !crate::read_decl::infer_enum(node) => Some(NamedKind::Struct),
                _ => None,
            };
            let ta_kids = kids(node, TypeConstArguments);
            let args = if let Some(ta) = ta_kids.first() {
                parse_raw_args(ta, tokens, layout, type_params, const_params)?
            } else {
                Vec::new()
            };
            named_or_param(name, args, explicit_kind, type_params)
        }
        VariableDeclaration => {
            if let Some(st) = kids(node, ScalarType).first() {
                parse_type_expr(st, tokens, layout, type_params, const_params)?
            } else if let Some(tu) = kids(node, ModernTupleType).first() {
                parse_type_expr(tu, tokens, layout, type_params, const_params)?
            } else {
                TypeExpr {
                    secret: false,
                    kind: TypeKind::Scalar(TypeU32),
                }
            }
        }
        _ => return Err(reader.odd(node)),
    };
    ty.secret |= has_secret;
    Ok(ty)
}

fn named_or_param(
    name: String,
    args: Vec<GenericArg>,
    explicit_kind: Option<NamedKind>,
    type_params: &HashSet<String>,
) -> TypeExpr {
    if args.is_empty() && explicit_kind.is_none() {
        if name == "Self" {
            return TypeExpr {
                secret: false,
                kind: TypeKind::SelfType,
            };
        }
        if type_params.contains(&name) {
            return TypeExpr {
                secret: false,
                kind: TypeKind::Param(name),
            };
        }
    }
    TypeExpr {
        secret: false,
        kind: TypeKind::Named {
            name,
            args,
            explicit_kind,
        },
    }
}

fn parse_const_dim(
    word: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    const_params: &HashSet<String>,
) -> Result<ConstArgExpr, Diagnostic> {
    let reader = Reader::new(tokens);
    if let Some(id) = single_ident(word, &reader)
        && const_params.contains(&id.text)
    {
        return Ok(ConstArgExpr::Param(id.text));
    }
    if let Ok(v) = crate::const_generics_infer::word(word, tokens, layout) {
        return Ok(ConstArgExpr::Value(v));
    }
    Ok(ConstArgExpr::Raw(crate::const_word::text(word, tokens)))
}

fn single_ident(node: &Cst, reader: &Reader<'_>) -> Option<Name> {
    let leaf = leaf(node);
    if leaf.rule == Identifier && leaf.start == node.start && leaf.end == node.end {
        reader.name(leaf).ok()
    } else {
        None
    }
}

fn contains_any_ident(node: &Cst, reader: &Reader<'_>, names: &HashSet<String>) -> bool {
    if node.rule == Identifier && reader.name(node).is_ok_and(|n| names.contains(&n.text)) {
        return true;
    }
    node.kids
        .iter()
        .any(|k| contains_any_ident(k, reader, names))
}
