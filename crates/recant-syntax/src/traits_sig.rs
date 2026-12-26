#![doc = "Trait and impl item signature and effect-clause parsing."]

use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::mono_parse::{parse_generic_params, parse_type_expr};
use crate::mono_types::{GenericParam, GenericParamKind, TypeExpr, TypeKind};
use crate::read::{Reader, kids};
use crate::structs::StructLayout;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

#[derive(Clone, Debug, Default)]
#[doc = "Parsed `needs` / `fails` bitmasks and original CST clauses on a method."]
pub(crate) struct EffectSpec {
    pub(crate) needs: Option<u8>,
    pub(crate) fails: Option<u8>,
    pub(crate) needs_cst: Option<Cst>,
    pub(crate) fails_cst: Option<Cst>,
}

#[derive(Clone, Debug)]
#[doc = "One parameter signature in a trait or impl method."]
pub(crate) struct MethodParamSig {
    pub(crate) is_receiver: bool,
    pub(crate) borrow: Borrow,
    pub(crate) secret: bool,
    pub(crate) ty: TypeExpr,
    pub(crate) span: Span,
}

#[derive(Clone, Debug)]
#[doc = "Signature and optional default body of a trait method."]
pub(crate) struct TraitMethodSig {
    pub(crate) name: Name,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) args: Vec<MethodParamSig>,
    pub(crate) effects: EffectSpec,
    pub(crate) default_body: Option<Cst>,
    pub(crate) cst: Cst,
}

#[derive(Clone, Debug)]
#[doc = "Signature and optional default value of a trait associated constant."]
pub(crate) struct TraitConstSig {
    pub(crate) name: Name,
    pub(crate) ty: Option<TypeExpr>,
    pub(crate) has_default: bool,
    pub(crate) cst: Cst,
}

#[derive(Clone, Debug)]
#[doc = "Signature and optional default body of a trait associated const fn."]
pub(crate) struct TraitConstFnSig {
    pub(crate) name: Name,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) receiver: Option<bool>,
    pub(crate) args: Vec<TypeExpr>,
    pub(crate) ret: TypeExpr,
    pub(crate) default_body: Option<Cst>,
    pub(crate) cst: Cst,
}

pub(crate) fn param_sets(params: &[GenericParam]) -> (HashSet<String>, HashSet<String>) {
    let mut types = HashSet::new();
    let mut consts = HashSet::new();
    for p in params {
        match p.kind {
            GenericParamKind::Type { .. } => {
                types.insert(p.name.text.clone());
            }
            GenericParamKind::Const => {
                consts.insert(p.name.text.clone());
            }
        }
    }
    (types, consts)
}

pub(crate) fn read_effect_spec(node: &Cst, tokens: &[Token]) -> Result<EffectSpec, Diagnostic> {
    let reader = Reader::new(tokens);
    let mut spec = EffectSpec::default();
    for clause in kids(node, EffectClause) {
        let Some(inner) = clause.kids.first() else {
            continue;
        };
        match inner.rule {
            NeedsClause => {
                if spec.needs.is_some() {
                    return Err(Diagnostic::new(
                        Code::UnknownEffect,
                        reader.span(inner),
                        "duplicate `needs` clause",
                    ));
                }
                let mut mask = 0u8;
                for list in kids(inner, EffectList) {
                    for id in kids(list, Identifier) {
                        let tok = reader.name(id)?;
                        let bit = cap_bit(&tok.text).ok_or_else(|| {
                            Diagnostic::new(
                                Code::UnknownEffect,
                                tok.span,
                                format!("unknown capability `{}` in `needs` clause", tok.text),
                            )
                        })?;
                        if (mask & bit) != 0 {
                            return Err(Diagnostic::new(
                                Code::UnknownEffect,
                                tok.span,
                                format!("duplicate capability `{}` in `needs` clause", tok.text),
                            ));
                        }
                        mask |= bit;
                    }
                }
                spec.needs = Some(mask);
                spec.needs_cst = Some(clause.clone());
            }
            FailsClause => {
                if spec.fails.is_some() {
                    return Err(Diagnostic::new(
                        Code::UnknownEffect,
                        reader.span(inner),
                        "duplicate `fails` clause",
                    ));
                }
                let mut mask = 0u8;
                for list in kids(inner, EffectList) {
                    for id in kids(list, Identifier) {
                        let tok = reader.name(id)?;
                        let bit = trap_bit(&tok.text).ok_or_else(|| {
                            Diagnostic::new(
                                Code::UnknownEffect,
                                tok.span,
                                format!("unknown trap domain `{}` in `fails` clause", tok.text),
                            )
                        })?;
                        if (mask & bit) != 0 {
                            return Err(Diagnostic::new(
                                Code::UnknownEffect,
                                tok.span,
                                format!("duplicate trap domain `{}` in `fails` clause", tok.text),
                            ));
                        }
                        mask |= bit;
                    }
                }
                spec.fails = Some(mask);
                spec.fails_cst = Some(clause.clone());
            }
            _ => {}
        }
    }
    Ok(spec)
}

fn cap_bit(name: &str) -> Option<u8> {
    match name {
        "Burn" => Some(1 << 0),
        "Horizon" => Some(1 << 1),
        "Memory" => Some(1 << 2),
        "Park" => Some(1 << 3),
        _ => None,
    }
}

fn trap_bit(name: &str) -> Option<u8> {
    match name {
        "Bounds" => Some(1 << 0),
        "DivZero" => Some(1 << 1),
        "Assert" => Some(1 << 2),
        "Horizon" => Some(1 << 3),
        "Frame" => Some(1 << 4),
        _ => None,
    }
}

pub(crate) fn read_method_sig(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    outer_types: &HashSet<String>,
    outer_consts: &HashSet<String>,
) -> Result<TraitMethodSig, Diagnostic> {
    let reader = Reader::new(tokens);
    let name = reader.name(kids(node, Identifier)[0])?;
    let params = parse_generic_params(node, tokens, layout, outer_types, outer_consts)?;
    let (mut tset, mut cset) = (outer_types.clone(), outer_consts.clone());
    let (mt, mc) = param_sets(&params);
    tset.extend(mt);
    cset.extend(mc);
    let mut args = Vec::new();
    for list in kids(node, ParameterList) {
        for p in &list.kids {
            if p.rule == ReceiverParameter {
                let borrow = Borrow::read(p);
                let secret = !kids(p, SecretQualifier).is_empty();
                args.push(MethodParamSig {
                    is_receiver: true,
                    borrow,
                    secret,
                    ty: TypeExpr {
                        secret,
                        kind: TypeKind::SelfType,
                    },
                    span: reader.span(p),
                });
            } else if p.rule == Parameter {
                let borrow = Borrow::read(p);
                let p_secret = !kids(p, SecretQualifier).is_empty();
                let pdecls = kids(p, ParameterDeclaration);
                let decl = pdecls
                    .first()
                    .and_then(|d| d.kids.first())
                    .ok_or_else(|| reader.odd(p))?;
                let mut ty = parse_type_expr(decl, tokens, layout, &tset, &cset)?;
                let secret = p_secret || ty.secret;
                ty.secret = secret;
                args.push(MethodParamSig {
                    is_receiver: false,
                    borrow,
                    secret,
                    ty,
                    span: reader.span(p),
                });
            }
        }
    }
    let effects = read_effect_spec(node, tokens)?;
    let default_body = kids(node, Statements).first().copied().cloned();
    Ok(TraitMethodSig {
        name,
        params,
        args,
        effects,
        default_body,
        cst: node.clone(),
    })
}

pub(crate) fn read_const_sig(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    outer_types: &HashSet<String>,
    outer_consts: &HashSet<String>,
    require_type: bool,
) -> Result<TraitConstSig, Diagnostic> {
    let reader = Reader::new(tokens);
    let name = reader.name(kids(node, Identifier)[0])?;
    let ty_kids = kids(node, ModernType);
    let ty = ty_kids
        .first()
        .map(|t| parse_type_expr(t, tokens, layout, outer_types, outer_consts))
        .transpose()?;
    if require_type && ty.is_none() {
        return Err(Diagnostic::new(
            Code::TraitMismatch,
            name.span,
            format!(
                "trait associated constant `{}` must declare an explicit type",
                name.text
            ),
        ));
    }
    let has_default = node
        .kids
        .iter()
        .any(|k| matches!(k.rule, ConstArrayValue | Expression));
    Ok(TraitConstSig {
        name,
        ty,
        has_default,
        cst: node.clone(),
    })
}

pub(crate) fn read_const_fn_sig(
    node: &Cst,
    tokens: &[Token],
    layout: &StructLayout,
    outer_types: &HashSet<String>,
    outer_consts: &HashSet<String>,
) -> Result<TraitConstFnSig, Diagnostic> {
    let reader = Reader::new(tokens);
    let name = reader.name(kids(node, Identifier)[0])?;
    let params = parse_generic_params(node, tokens, layout, outer_types, outer_consts)?;
    let (mut tset, mut cset) = (outer_types.clone(), outer_consts.clone());
    let (mt, mc) = param_sets(&params);
    tset.extend(mt);
    cset.extend(mc);
    let mut receiver = None;
    let mut args = Vec::new();
    for list in kids(node, ConstFunctionParameters) {
        for p in kids(list, ConstFunctionParameter) {
            let recvs = kids(p, ConstReceiverParameter);
            if let Some(r) = recvs.first() {
                receiver = Some(!kids(r, MutableQualifier).is_empty());
            } else {
                let tys = kids(p, ModernType);
                if let Some(ty) = tys.first() {
                    args.push(parse_type_expr(ty, tokens, layout, &tset, &cset)?);
                }
            }
        }
    }
    let ret_kids = kids(node, ModernType);
    let ret_node = ret_kids.first().copied().ok_or_else(|| reader.odd(node))?;
    let ret = parse_type_expr(ret_node, tokens, layout, &tset, &cset)?;
    let default_body = kids(node, ConstBlock).first().copied().cloned();
    Ok(TraitConstFnSig {
        name,
        params,
        receiver,
        args,
        ret,
        default_body,
        cst: node.clone(),
    })
}
