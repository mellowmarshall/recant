#![doc = "CST type and declaration substitution for monomorphized items."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Kind;
use crate::mono_build::{build_modern_type, build_type_inner, rewrite_decl_node};
use crate::mono_parse::parse_type_expr;
use crate::mono_types::{GenericArg, TypeExpr, TypeKind, subst_type};
use crate::read::{Reader, kids};
use crate::type_alias::{scalar, token_node};
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_calls::rewrite_call;
use crate::type_generics_const_calls::{rewrite_associated_target, rewrite_const_call};
use crate::type_generics_patterns::{bind_pattern_payloads, rewrite_local_or_let};
use crate::type_generics_refs::{
    rewrite_const_value_ref, rewrite_enum_patterns, rewrite_place_ref, rewrite_variant_tag,
};
use crate::type_generics_scope::{TypeScope, bind_decl_node, bind_params};
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub(crate) struct BoundTarget {
    pub(crate) trait_name: String,
    pub(crate) trait_args: Vec<GenericArg>,
    pub(crate) concrete_ty: TypeExpr,
    pub(crate) emit_unit: usize,
}

#[derive(Clone)]
pub(crate) struct TraitCtx {
    pub(crate) trait_name: String,
    pub(crate) trait_args: Vec<GenericArg>,
    pub(crate) concrete_ty: TypeExpr,
}

#[derive(Clone, Default)]
pub(crate) struct SubstCtx {
    pub(crate) type_map: HashMap<String, TypeExpr>,
    pub(crate) const_map: HashMap<String, u32>,
    pub(crate) self_ty: Option<TypeExpr>,
    pub(crate) trait_ctx: Option<TraitCtx>,
    pub(crate) param_bounds: HashMap<String, Vec<BoundTarget>>,
    pub(crate) owner_rename: Option<(String, String)>,
}

impl SubstCtx {
    pub(crate) fn empty() -> Self {
        Self::default()
    }
}

pub(crate) fn rewrite_proc(
    env: &mut MonoEnv,
    unit: usize,
    proc: &mut Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
    depth: usize,
) -> Result<(), Failure> {
    let mark = scope.mark();
    bind_params(env, unit, proc, ctx, scope);
    let res = rewrite_children(env, unit, proc, ctx, scope, depth);
    scope.rollback(mark);
    res
}

pub(crate) fn rewrite_node(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
    depth: usize,
) -> Result<(), Failure> {
    rewrite_node_in(env, unit, node, ctx, scope, depth, false)
}

fn rewrite_node_in(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
    depth: usize,
    in_primary: bool,
) -> Result<(), Failure> {
    match node.rule {
        Procedure => {
            return rewrite_proc(env, unit, node, ctx, scope, depth);
        }
        StructDeclaration | EnumDeclaration => {
            rewrite_named_decl(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        ArrayDeclaration => {
            rewrite_array_decl(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        SliceDeclaration => {
            rewrite_slice_decl(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        ModernType => {
            rewrite_modern_type_node(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        ModernScalarType => {
            rewrite_modern_scalar_node(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        ModernNamedType => {
            rewrite_modern_named_node(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        LocalStatement | LetStatement => {
            rewrite_local_or_let(env, unit, node, ctx, scope, depth)?;
            return Ok(());
        }
        CallStatement | UncallStatement => {
            rewrite_call(env, unit, node, ctx, scope, depth)?;
            return Ok(());
        }
        ConstCall => {
            rewrite_const_call(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        AssociatedTarget => {
            rewrite_associated_target(env, unit, node, ctx, depth)?;
            return Ok(());
        }
        MatchStatement | ModernIfLet | RetagStatement => {
            rewrite_enum_patterns(env, unit, node, ctx, scope)?;
        }
        ConstWord | ConstAtom => {
            if rewrite_const_value_ref(env, unit, node, ctx, depth)? {
                return Ok(());
            }
        }
        Place => {
            if rewrite_place_ref(env, unit, node, ctx, depth, in_primary)? {
                return Ok(());
            }
        }
        VariantTag => {
            rewrite_variant_tag(env, unit, node, ctx, depth)?;
        }
        _ => {}
    }
    let propagate = matches!(node.rule, Statement | LetStatement);
    let mark = scope.mark();
    let res = rewrite_children(env, unit, node, ctx, scope, depth);
    if !propagate || res.is_err() {
        scope.rollback(mark);
    }
    res
}

fn rewrite_children(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
    depth: usize,
) -> Result<(), Failure> {
    let tparams: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let cparams: HashSet<String> = ctx.const_map.keys().cloned().collect();
    if node.rule == ForStatement {
        bind_decl_node(env, unit, node, ctx, &tparams, &cparams, scope);
    }
    let subject_ty = if matches!(node.rule, MatchStatement | ModernIfLet) {
        crate::type_generics_refs::subject_type(env, unit, node, scope)
    } else {
        None
    };
    let if_let_pats: Vec<Cst> = if node.rule == ModernIfLet {
        kids(node, MatchPattern).into_iter().cloned().collect()
    } else {
        Vec::new()
    };
    let child_primary = node.rule == Primary;
    let mut seen_if_let_then = false;
    for child in &mut node.kids {
        let was_assoc = child.rule == AssociatedTarget;
        if node.rule == WithStatement && child.rule == Statements {
            rewrite_children(env, unit, child, ctx, scope, depth)?;
            continue;
        }
        if node.rule == MatchStatement && child.rule == MatchArm {
            let arm_mark = scope.mark();
            if let Some(sty) = &subject_ty {
                for pat in kids(child, MatchPattern) {
                    bind_pattern_payloads(env, unit, pat, sty, scope);
                }
            }
            let res = rewrite_children(env, unit, child, ctx, scope, depth);
            scope.rollback(arm_mark);
            res?;
            continue;
        }
        if node.rule == ModernIfLet && child.rule == Statements && !seen_if_let_then {
            seen_if_let_then = true;
            let arm_mark = scope.mark();
            if let Some(sty) = &subject_ty {
                for pat in &if_let_pats {
                    bind_pattern_payloads(env, unit, pat, sty, scope);
                }
            }
            let res = rewrite_children(env, unit, child, ctx, scope, depth);
            scope.rollback(arm_mark);
            res?;
            continue;
        }
        rewrite_node_in(env, unit, child, ctx, scope, depth, child_primary)?;
        if was_assoc && !matches!(node.rule, CallStatement | UncallStatement | ConstCall) {
            let id = child.clone();
            child.rule = Place;
            child.kids = vec![id];
        }
    }
    Ok(())
}

pub(crate) fn parse_and_materialize(
    env: &mut MonoEnv,
    unit: usize,
    node: &Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<Option<TypeExpr>, Failure> {
    let tparams: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let cparams: HashSet<String> = ctx.const_map.keys().cloned().collect();
    let raw = match parse_type_expr(
        node,
        &env.units[unit].tokens,
        &env.units[unit].layout,
        &tparams,
        &cparams,
    ) {
        Ok(t) => t,
        Err(_) => return Ok(None),
    };
    let subst = subst_type(&raw, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
    if !needs_rewrite(&raw, &subst, env, unit) {
        return Ok(None);
    }
    let span = Reader::new(&env.units[unit].tokens).span(node);
    let mat = env.materialize_type(unit, &subst, span, depth)?;
    Ok(Some(mat))
}

fn needs_rewrite(raw: &TypeExpr, subst: &TypeExpr, env: &MonoEnv, unit: usize) -> bool {
    if raw != subst {
        return true;
    }
    contains_template(subst, env, unit)
}

fn contains_template(ty: &TypeExpr, env: &MonoEnv, unit: usize) -> bool {
    match &ty.kind {
        TypeKind::Named { name, args, .. } => {
            if env
                .type_templates
                .get(name)
                .is_some_and(|t| env.units[unit].visible.contains(&t.unit))
            {
                return true;
            }
            if !args.is_empty() && args.iter().any(|a| matches!(a, GenericArg::Type(_))) {
                return true;
            }
            args.iter().any(|a| match a {
                GenericArg::Type(t) => contains_template(t, env, unit),
                _ => false,
            })
        }
        TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => {
            contains_template(e, env, unit)
        }
        TypeKind::Tuple(es) => es.iter().any(|e| contains_template(e, env, unit)),
        _ => false,
    }
}

fn rewrite_named_decl(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let Some(mat) = parse_and_materialize(env, unit, node, ctx, depth)? else {
        return Ok(());
    };
    let ids = kids(node, Identifier);
    if ids.len() < 2 {
        return Ok(());
    }
    let var_node = ids[1].clone();
    let span = Reader::new(&env.units[unit].tokens).span(node);
    let is_enum =
        matches!(&mat.kind, TypeKind::Named { name, .. } if env.enum_types.contains(name));
    rewrite_decl_node(
        node,
        var_node,
        &mat,
        &mut env.units[unit].tokens,
        span,
        is_enum,
    );
    Ok(())
}

fn rewrite_array_decl(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let tparams: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let cparams: HashSet<String> = ctx.const_map.keys().cloned().collect();
    if let Ok(raw) = parse_type_expr(
        node,
        &env.units[unit].tokens,
        &env.units[unit].layout,
        &tparams,
        &cparams,
    ) {
        let subst = subst_type(&raw, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
        if needs_rewrite(&raw, &subst, env, unit) {
            let span = Reader::new(&env.units[unit].tokens).span(node);
            let mat = env.materialize_type(unit, &subst, span, depth)?;
            let var_node = kids(node, Identifier)[0].clone();
            rewrite_decl_node(
                node,
                var_node,
                &mat,
                &mut env.units[unit].tokens,
                span,
                false,
            );
            return Ok(());
        }
    }
    for child in &mut node.kids {
        if child.rule == ConstWord {
            let _ = rewrite_const_value_ref(env, unit, child, ctx, depth)?;
        }
    }
    Ok(())
}

fn rewrite_slice_decl(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let Some(mat) = parse_and_materialize(env, unit, node, ctx, depth)? else {
        return Ok(());
    };
    let span = Reader::new(&env.units[unit].tokens).span(node);
    let var_node = kids(node, Identifier)[0].clone();
    rewrite_decl_node(
        node,
        var_node,
        &mat,
        &mut env.units[unit].tokens,
        span,
        false,
    );
    Ok(())
}

fn rewrite_modern_type_node(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let Some(mat) = parse_and_materialize(env, unit, node, ctx, depth)? else {
        return Ok(());
    };
    let span = Reader::new(&env.units[unit].tokens).span(node);
    *node = build_modern_type(&mat, &mut env.units[unit].tokens, span);
    Ok(())
}

fn rewrite_modern_scalar_node(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let Some(mat) = parse_and_materialize(env, unit, node, ctx, depth)? else {
        return Ok(());
    };
    let span = Reader::new(&env.units[unit].tokens).span(node);
    let secret = crate::mono_types::needs_outer_secret(&mat);
    match &mat.kind {
        TypeKind::Scalar(r) if !secret => {
            *node = scalar(&mut env.units[unit].tokens, *r, span);
        }
        TypeKind::Array(..) | TypeKind::Simd(..) | TypeKind::Tuple(..) if !secret => {
            *node = build_type_inner(&mat.kind, &mut env.units[unit].tokens, span);
        }
        _ => {
            let inner = build_type_inner(&mat.kind, &mut env.units[unit].tokens, span);
            node.kids = if secret {
                vec![
                    token_node(
                        &mut env.units[unit].tokens,
                        SecretQualifier,
                        "secret".into(),
                        Kind::Terminal,
                        span,
                    ),
                    inner,
                ]
            } else {
                vec![inner]
            };
        }
    }
    Ok(())
}

fn rewrite_modern_named_node(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let Some(mat) = parse_and_materialize(env, unit, node, ctx, depth)? else {
        return Ok(());
    };
    let span = Reader::new(&env.units[unit].tokens).span(node);
    *node = build_type_inner(&mat.kind, &mut env.units[unit].tokens, span);
    Ok(())
}
