#![doc = "Trait overlap detection and recursive compile-time trait bound resolution."]

use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParam, GenericParamKind, TraitBoundSpec, TypeExpr, TypeKind,
    display_type, subst_arg, subst_type_with_const_exprs,
};
use crate::mono_unify::{impls_overlap, unify_arg, unify_type};
use crate::traits::TraitDef;
use crate::traits_sig::{EffectSpec, TraitConstFnSig, param_sets};
use crate::type_generics::{Failure, InstantiatedTraitImpl, MAX_MONO_DEPTH, MonoEnv};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

pub(crate) fn check_overlaps(env: &MonoEnv) -> Result<(), Failure> {
    let n = env.trait_impls.len();
    for i in 0..n {
        for j in (i + 1)..n {
            let a = &env.trait_impls[i];
            let b = &env.trait_impls[j];
            if a.trait_name.text != b.trait_name.text {
                continue;
            }
            if impls_overlap(
                &a.params,
                &a.trait_args,
                &a.target,
                &b.params,
                &b.trait_args,
                &b.target,
            ) {
                return Err((
                    b.unit,
                    Diagnostic::new(
                        Code::DuplicateTraitImpl,
                        b.span,
                        format!(
                            "duplicate or overlapping `impl {} for {}`",
                            crate::imports_span::strip_private_scope(&b.trait_name.text),
                            display_type(&b.target)
                        ),
                    ),
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn check_bound_known(
    env: &MonoEnv,
    unit: usize,
    bound: &TraitBoundSpec,
) -> Result<(), Failure> {
    let Some(tr) = env
        .traits
        .get(&bound.trait_name)
        .filter(|t| env.trait_visible(unit, t))
    else {
        return Err((
            unit,
            Diagnostic::new(
                Code::UnknownTrait,
                bound.span,
                format!(
                    "unknown trait `{}` in trait bound",
                    crate::imports_span::strip_private_scope(&bound.trait_name)
                ),
            ),
        ));
    };
    if bound.args.len() != tr.params.len() {
        return Err((
            unit,
            Diagnostic::new(
                Code::GenericArity,
                bound.span,
                format!(
                    "trait `{}` expects {} generic argument(s), found {}",
                    crate::imports_span::strip_private_scope(&tr.name.text),
                    tr.params.len(),
                    bound.args.len()
                ),
            ),
        ));
    }
    Ok(())
}

pub(crate) fn solve_trait_bound(
    env: &mut MonoEnv,
    caller_unit: usize,
    bound: &TraitBoundSpec,
    concrete_ty: &TypeExpr,
    depth: usize,
    active: &mut HashSet<(String, Vec<GenericArg>, TypeExpr)>,
    span: Span,
) -> Result<InstantiatedTraitImpl, Failure> {
    if depth >= MAX_MONO_DEPTH {
        return Err((
            caller_unit,
            Diagnostic::new(
                Code::GenericRecursion,
                span,
                format!("trait bound resolution depth exceeded MAX_MONO_DEPTH ({MAX_MONO_DEPTH})"),
            ),
        ));
    }
    let resolved_ty = env.resolve_type_aliases(caller_unit, concrete_ty, 0)?;
    let structured_ty = env.structured_type(&resolved_ty);
    let resolved_args = bound
        .args
        .iter()
        .map(|a| {
            let ra = env.resolve_arg_aliases(caller_unit, a, 0)?;
            Ok(match ra {
                GenericArg::Type(t) => GenericArg::Type(env.structured_type(&t)),
                other => other,
            })
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    let Some(trait_def) = env
        .traits
        .get(&bound.trait_name)
        .cloned()
        .filter(|t| env.trait_visible(caller_unit, t))
    else {
        return Err((
            caller_unit,
            Diagnostic::new(
                Code::UnknownTrait,
                span,
                format!(
                    "unknown trait `{}`",
                    crate::imports_span::strip_private_scope(&bound.trait_name)
                ),
            ),
        ));
    };
    let key = (
        trait_def.name.text.clone(),
        resolved_args.clone(),
        structured_ty.clone(),
    );
    if !active.insert(key.clone()) {
        return Err((
            caller_unit,
            Diagnostic::new(
                Code::GenericRecursion,
                span,
                format!(
                    "cyclic trait bound obligation `{}` for `{}`",
                    crate::imports_span::strip_private_scope(&trait_def.name.text),
                    display_type(&structured_ty)
                ),
            ),
        ));
    }
    let impl_count = env.trait_impls.len();
    for impl_idx in 0..impl_count {
        let candidate = env.trait_impls[impl_idx].clone();
        if candidate.trait_name.text != trait_def.name.text
            || !env.units[caller_unit].visible.contains(&candidate.unit)
            || candidate.trait_args.len() != resolved_args.len()
        {
            continue;
        }
        let (tvars, cvars) = param_sets(&candidate.params);
        let mut tmap = HashMap::new();
        let mut cmap = HashMap::new();
        let matched_target = unify_type(
            &candidate.target,
            &structured_ty,
            &tvars,
            &cvars,
            &mut tmap,
            &mut cmap,
        ) || unify_type(
            &candidate.target,
            &resolved_ty,
            &tvars,
            &cvars,
            &mut tmap,
            &mut cmap,
        );
        if !matched_target {
            continue;
        }
        let matched_args = candidate
            .trait_args
            .iter()
            .zip(&resolved_args)
            .all(|(p, a)| unify_arg(p, a, &tvars, &cvars, &mut tmap, &mut cmap));
        if !matched_args {
            continue;
        }
        let all_bound = candidate.params.iter().all(|p| match p.kind {
            GenericParamKind::Type { .. } => tmap.contains_key(&p.name.text),
            GenericParamKind::Const => cmap.contains_key(&p.name.text),
        });
        if !all_bound {
            continue;
        }
        let mut nested_bounds = Vec::new();
        let mut bounds_ok = true;
        for param in &candidate.params {
            if let GenericParamKind::Type { bounds } = &param.kind {
                let pty = tmap[&param.name.text].clone();
                for nb in bounds {
                    let subst_nb = TraitBoundSpec {
                        trait_name: nb.trait_name.clone(),
                        args: nb
                            .args
                            .iter()
                            .map(|a| subst_arg(a, &tmap, &cmap, None))
                            .collect(),
                        span,
                    };
                    match solve_trait_bound(
                        env,
                        caller_unit,
                        &subst_nb,
                        &pty,
                        depth + 1,
                        active,
                        span,
                    ) {
                        Ok(inst) => nested_bounds.push((param.name.text.clone(), inst)),
                        Err((_, d)) if d.code == Code::GenericBound => {
                            bounds_ok = false;
                            break;
                        }
                        Err(e) => {
                            active.remove(&key);
                            return Err(e);
                        }
                    }
                }
            }
            if !bounds_ok {
                break;
            }
        }
        if !bounds_ok {
            continue;
        }
        let inst = env.instantiate_trait_impl(
            impl_idx,
            &tmap,
            &cmap,
            nested_bounds,
            caller_unit,
            span,
            depth + 1,
        )?;
        active.remove(&key);
        return Ok(inst);
    }
    active.remove(&key);
    Err((
        caller_unit,
        Diagnostic::new(
            Code::GenericBound,
            span,
            format!(
                "type `{}` does not implement trait `{}`",
                display_type(&structured_ty),
                crate::imports_span::strip_private_scope(&trait_def.name.text)
            ),
        ),
    ))
}

pub(crate) fn check_effects_compatible(
    unit: usize,
    name: &recant_ast::ast::Name,
    trait_name: &str,
    expected: &EffectSpec,
    actual: &EffectSpec,
) -> Result<(), Failure> {
    let shown = crate::imports_span::strip_private_scope(trait_name);
    if let (Some(allowed), Some(used)) = (expected.needs, actual.needs)
        && (used & !allowed) != 0
    {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                name.span,
                format!(
                    "method `{}` declares `needs` capabilities not permitted by trait `{shown}`",
                    name.text
                ),
            ),
        ));
    }
    if let (Some(allowed), Some(used)) = (expected.fails, actual.fails)
        && (used & !allowed) != 0
    {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                name.span,
                format!(
                    "method `{}` declares `fails` trap domains not permitted by trait `{shown}`",
                    name.text
                ),
            ),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_const_fn_match(
    env: &MonoEnv,
    unit: usize,
    trait_def: &TraitDef,
    expected: &TraitConstFnSig,
    actual: &TraitConstFnSig,
    tmap: &HashMap<String, TypeExpr>,
    cmap: &HashMap<String, ConstArgExpr>,
    target: &TypeExpr,
) -> Result<(), Failure> {
    if !generic_kinds_match(&expected.params, &actual.params)
        || expected.receiver != actual.receiver
        || expected.args.len() != actual.args.len()
    {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                actual.name.span,
                format!(
                    "const fn `{}` signature does not match trait `{}`",
                    actual.name.text, trait_def.name.text
                ),
            ),
        ));
    }
    let mut fm_tmap = tmap.clone();
    let mut fm_cmap = cmap.clone();
    for (ep, ap) in expected.params.iter().zip(&actual.params) {
        match ep.kind {
            GenericParamKind::Type { .. } => {
                fm_tmap.insert(
                    ep.name.text.clone(),
                    TypeExpr {
                        secret: false,
                        kind: TypeKind::Param(ap.name.text.clone()),
                    },
                );
            }
            GenericParamKind::Const => {
                fm_cmap.insert(
                    ep.name.text.clone(),
                    ConstArgExpr::Param(ap.name.text.clone()),
                );
            }
        }
    }
    for (ea, aa) in expected.args.iter().zip(&actual.args) {
        let e = env.resolve_type_aliases(
            trait_def.unit,
            &subst_type_with_const_exprs(ea, &fm_tmap, &fm_cmap, Some(target)),
            0,
        )?;
        let a = env.resolve_type_aliases(
            unit,
            &subst_type_with_const_exprs(aa, &HashMap::new(), &HashMap::new(), Some(target)),
            0,
        )?;
        if e != a {
            return Err((
                unit,
                Diagnostic::new(
                    Code::TraitMismatch,
                    actual.name.span,
                    format!(
                        "const fn `{}` parameter mismatch: expected `{}`, found `{}`",
                        actual.name.text,
                        display_type(&e),
                        display_type(&a)
                    ),
                ),
            ));
        }
    }
    let er = env.resolve_type_aliases(
        trait_def.unit,
        &subst_type_with_const_exprs(&expected.ret, &fm_tmap, &fm_cmap, Some(target)),
        0,
    )?;
    let ar = env.resolve_type_aliases(
        unit,
        &subst_type_with_const_exprs(&actual.ret, &HashMap::new(), &HashMap::new(), Some(target)),
        0,
    )?;
    if er != ar {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                actual.name.span,
                format!(
                    "const fn `{}` return type mismatch: expected `{}`, found `{}`",
                    actual.name.text,
                    display_type(&er),
                    display_type(&ar)
                ),
            ),
        ));
    }
    Ok(())
}

pub(crate) fn generic_kinds_match(a: &[GenericParam], b: &[GenericParam]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            matches!(x.kind, GenericParamKind::Const) == matches!(y.kind, GenericParamKind::Const)
        })
}
