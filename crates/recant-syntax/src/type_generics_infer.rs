#![doc = "Generic argument inference at call sites and concrete trait method dispatch."]

use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::mono_parse::{parse_expected_args, parse_type_expr};
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParam, GenericParamKind, TraitBoundSpec, TypeExpr, TypeKind,
    display_type, mangle_trait_item, subst_arg, subst_type,
};
use crate::mono_unify::{unify_arg, unify_type};
use crate::read::{Reader, kids};
use crate::trait_solve::solve_trait_bound;
use crate::traits::TraitDef;
use crate::traits_sig::param_sets;
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_scope::{TypeScope, arg_type};
use crate::type_generics_subst::SubstCtx;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[allow(clippy::too_many_arguments)]
pub(crate) fn infer_call_args(
    env: &mut MonoEnv,
    unit: usize,
    call: &Cst,
    tpl_unit: usize,
    tpl_tree: &Cst,
    params: &[GenericParam],
    tpl_outer: &SubstCtx,
    ctx: &SubstCtx,
    scope: &TypeScope,
    span: Span,
    depth: usize,
) -> Result<Vec<GenericArg>, Failure> {
    let mut tmap: HashMap<String, TypeExpr> = HashMap::new();
    let mut cmap: HashMap<String, u32> = HashMap::new();
    let outer_t: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let outer_c: HashSet<String> = ctx.const_map.keys().cloned().collect();
    let explicit_kids = kids(call, ConstArguments);
    if let Some(explicit) = explicit_kids.first() {
        let parsed = parse_expected_args(
            explicit,
            params,
            &env.units[unit].tokens,
            &env.units[unit].layout,
            &outer_t,
            &outer_c,
            false,
        )
        .map_err(|d| (unit, d))?;
        for (p, a) in params.iter().zip(parsed) {
            let sa = subst_arg(&a, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
            match (&p.kind, sa) {
                (GenericParamKind::Type { .. }, GenericArg::Type(t)) => {
                    let mat = env.materialize_type(unit, &t, span, depth + 1)?;
                    tmap.insert(p.name.text.clone(), mat);
                }
                (GenericParamKind::Const, GenericArg::Const(ConstArgExpr::Value(v))) => {
                    cmap.insert(p.name.text.clone(), v);
                }
                (_, GenericArg::Hole) => {}
                _ => {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            span,
                            format!("unresolved generic argument for `{}`", p.name.text),
                        ),
                    ));
                }
            }
        }
    }
    let (tvars, cvars) = param_sets(params);
    let mut all_t = tvars.clone();
    all_t.extend(tpl_outer.type_map.keys().cloned());
    let mut all_c = cvars.clone();
    all_c.extend(tpl_outer.const_map.keys().cloned());
    let formal_decls: Vec<Cst> = kids(tpl_tree, ParameterList)
        .into_iter()
        .flat_map(|l| kids(l, Parameter))
        .filter_map(|p| {
            kids(p, ParameterDeclaration)
                .first()
                .and_then(|d| d.kids.first().cloned())
        })
        .collect();
    let actual_args: Vec<Cst> = kids(call, ArgumentList)
        .into_iter()
        .flat_map(|l| kids(l, Argument).into_iter().cloned())
        .collect();
    for (fdecl, aarg) in formal_decls.iter().zip(&actual_args) {
        let Some(actual_ty) = arg_type(env, unit, aarg, scope) else {
            continue;
        };
        let Ok(raw_formal) = parse_type_expr(
            fdecl,
            &env.units[tpl_unit].tokens,
            &env.units[tpl_unit].layout,
            &all_t,
            &all_c,
        ) else {
            continue;
        };
        let formal_ty = subst_type(
            &raw_formal,
            &tpl_outer.type_map,
            &tpl_outer.const_map,
            tpl_outer.self_ty.as_ref(),
        );
        let formal_resolved = env
            .resolve_type_aliases(tpl_unit, &formal_ty, 0)
            .unwrap_or(formal_ty);
        let actual_struct = env.structured_type(&actual_ty);
        let mut local_t = HashMap::new();
        let mut local_c = HashMap::new();
        let ok = unify_type(
            &formal_resolved,
            &actual_struct,
            &tvars,
            &cvars,
            &mut local_t,
            &mut local_c,
        ) || unify_type(
            &formal_resolved,
            &actual_ty,
            &tvars,
            &cvars,
            &mut local_t,
            &mut local_c,
        );
        if !ok {
            continue;
        }
        for (k, v) in local_t {
            let mat = env.materialize_type(unit, &v, span, depth + 1)?;
            if let Some(prev) = tmap.get(&k)
                && *prev != mat
            {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::GenericArity,
                        span,
                        format!(
                            "conflicting types inferred for `{k}`: `{}` vs `{}`",
                            display_type(prev),
                            display_type(&mat)
                        ),
                    ),
                ));
            }
            tmap.insert(k, mat);
        }
        for (k, v) in local_c {
            if let Some(prev) = cmap.get(&k)
                && *prev != v
            {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::GenericArity,
                        span,
                        format!("conflicting values inferred for `{k}`: {prev} vs {v}"),
                    ),
                ));
            }
            cmap.insert(k, v);
        }
    }
    let mut out = Vec::with_capacity(params.len());
    for p in params {
        match &p.kind {
            GenericParamKind::Type { .. } => {
                let Some(t) = tmap.remove(&p.name.text) else {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            span,
                            format!(
                                "cannot infer type parameter `{}`; supply explicit generic arguments",
                                p.name.text
                            ),
                        ),
                    ));
                };
                out.push(GenericArg::Type(t));
            }
            GenericParamKind::Const => {
                let Some(v) = cmap.remove(&p.name.text) else {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            span,
                            format!(
                                "cannot infer const parameter `{}`; supply explicit generic arguments",
                                p.name.text
                            ),
                        ),
                    ));
                };
                out.push(GenericArg::Const(ConstArgExpr::Value(v)));
            }
        }
    }
    Ok(out)
}

pub(crate) fn resolve_concrete_trait_method(
    env: &mut MonoEnv,
    unit: usize,
    ty: &TypeExpr,
    method: &str,
    span: Span,
    depth: usize,
) -> Result<Option<(String, Borrow)>, Failure> {
    let resolved = env.resolve_type_aliases(unit, ty, 0)?;
    if let TypeKind::Named { name, .. } = &resolved.kind {
        if env
            .inherent_methods
            .contains_key(&(name.clone(), method.to_owned()))
        {
            return Ok(None);
        }
        if let Some((base, args)) = env.concrete_types.get(name).cloned()
            && let Some(impls) = env.inherent_impls.get(&base).cloned()
        {
            for tpl in impls {
                let has_method = tpl.tree.kids.iter().any(|k| {
                    k.rule == Procedure
                        && kids(k, Identifier)
                            .first()
                            .and_then(|id| Reader::new(&env.units[tpl.unit].tokens).name(id).ok())
                            .is_some_and(|n| n.text == method)
                });
                if !has_method || tpl.target_args.len() != args.len() {
                    continue;
                }
                let (tvars, cvars) = param_sets(&tpl.params);
                let mut tmap = HashMap::new();
                let mut cmap = HashMap::new();
                if tpl
                    .target_args
                    .iter()
                    .zip(&args)
                    .all(|(p, a)| unify_arg(p, a, &tvars, &cvars, &mut tmap, &mut cmap))
                    && tpl.params.iter().all(|p| match p.kind {
                        GenericParamKind::Type { .. } => tmap.contains_key(&p.name.text),
                        GenericParamKind::Const => cmap.contains_key(&p.name.text),
                    })
                {
                    env.solve_param_bounds(unit, &tpl.params, &tmap, &cmap, span, depth)?;
                }
            }
        }
    }
    let structured = env.structured_type(&resolved);
    let mut hits: Vec<(String, Borrow)> = Vec::new();
    let mut priv_hit: Option<String> = None;
    let traits: Vec<TraitDef> = env.traits.values().cloned().collect();
    for tr in traits {
        if !env.units[unit].visible.contains(&tr.unit) || !tr.params.is_empty() {
            continue;
        }
        let Some(msig) = tr.method(method) else {
            continue;
        };
        let Some(recv) = msig.args.first().filter(|p| p.is_receiver) else {
            continue;
        };
        if !env.trait_visible(unit, &tr) {
            let bound = TraitBoundSpec {
                trait_name: tr.name.text.clone(),
                args: Vec::new(),
                span,
            };
            let mut active = HashSet::new();
            if solve_trait_bound(
                env,
                tr.unit,
                &bound,
                &structured,
                depth + 1,
                &mut active,
                span,
            )
            .is_ok()
            {
                priv_hit
                    .get_or_insert_with(|| crate::imports_span::strip_private_scope(&tr.name.text));
            }
            continue;
        }
        let bound = TraitBoundSpec {
            trait_name: tr.name.text.clone(),
            args: Vec::new(),
            span,
        };
        let mut active = HashSet::new();
        if let Ok(inst) =
            solve_trait_bound(env, unit, &bound, &structured, depth + 1, &mut active, span)
        {
            let lowered = mangle_trait_item(
                &inst.concrete_ty,
                &inst.trait_name,
                &inst.trait_args,
                method,
            );
            hits.push((lowered, recv.borrow));
        }
    }
    match hits.as_slice() {
        [] => {
            if let Some(tr_shown) = priv_hit {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::PrivateItem,
                        span,
                        format!("cannot call method `{method}` from private trait `{tr_shown}`"),
                    ),
                ));
            }
            Ok(None)
        }
        [one] => Ok(Some(one.clone())),
        _ => Err((
            unit,
            Diagnostic::new(
                Code::GenericArity,
                span,
                format!(
                    "ambiguous trait method `{method}` on `{}`",
                    display_type(&structured)
                ),
            ),
        )),
    }
}
