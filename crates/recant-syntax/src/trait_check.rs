#![doc = "Static signature and effect checking for `impl Trait for Type` blocks."]

use crate::grammar::Rule::*;
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParamKind, TypeExpr, TypeKind, display_type,
    subst_type_with_const_exprs,
};
use crate::trait_solve::{
    check_bound_known, check_const_fn_match, check_effects_compatible, check_overlaps,
    generic_kinds_match,
};
use crate::traits::{TraitDef, TraitImplDef};
use crate::traits_sig::{
    MethodParamSig, TraitMethodSig, param_sets, read_const_fn_sig, read_const_sig, read_method_sig,
};
use crate::type_generics::type_generics_collect::{
    collect_used_params_in_arg, collect_used_params_in_type,
};
use crate::type_generics::{Failure, MonoEnv};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

pub(crate) fn validate_all_trait_impls(env: &mut MonoEnv) -> Result<(), Failure> {
    for idx in 0..env.trait_impls.len() {
        let unit = env.trait_impls[idx].unit;
        let normalized_target = env.resolve_type_aliases(unit, &env.trait_impls[idx].target, 0)?;
        let normalized_targs = env.trait_impls[idx]
            .trait_args
            .clone()
            .into_iter()
            .map(|a| env.resolve_arg_aliases(unit, &a, 0))
            .collect::<Result<Vec<_>, _>>()?;
        env.trait_impls[idx].target = normalized_target;
        env.trait_impls[idx].trait_args = normalized_targs;
    }
    let impls = env.trait_impls.clone();
    for impl_def in &impls {
        validate_one_impl(env, impl_def)?;
    }
    check_overlaps(env)?;
    Ok(())
}

fn validate_one_impl(env: &MonoEnv, impl_def: &TraitImplDef) -> Result<(), Failure> {
    let unit = impl_def.unit;
    let Some(trait_def) = env
        .traits
        .get(&impl_def.trait_name.text)
        .filter(|t| env.trait_visible(unit, t))
    else {
        return Err((
            unit,
            Diagnostic::new(
                Code::UnknownTrait,
                impl_def.trait_name.span,
                format!(
                    "unknown trait `{}`",
                    crate::imports_span::strip_private_scope(&impl_def.trait_name.text)
                ),
            ),
        ));
    };
    if impl_def.trait_args.len() != trait_def.params.len() {
        return Err((
            unit,
            Diagnostic::new(
                Code::GenericArity,
                impl_def.trait_name.span,
                format!(
                    "trait `{}` expects {} generic argument(s), found {}",
                    crate::imports_span::strip_private_scope(&trait_def.name.text),
                    trait_def.params.len(),
                    impl_def.trait_args.len()
                ),
            ),
        ));
    }
    let mut used = HashSet::new();
    collect_used_params_in_type(&impl_def.target, &mut used);
    for a in &impl_def.trait_args {
        collect_used_params_in_arg(a, &mut used);
    }
    for param in &impl_def.params {
        if !used.contains(&param.name.text) {
            return Err((
                unit,
                Diagnostic::new(
                    Code::GenericArity,
                    param.name.span,
                    format!(
                        "unconstrained generic parameter `{}` in trait `impl` header",
                        param.name.text
                    ),
                ),
            ));
        }
        if let GenericParamKind::Type { bounds } = &param.kind {
            for b in bounds {
                check_bound_known(env, unit, b)?;
            }
        }
    }
    let (mut tmap, mut cmap): (HashMap<String, TypeExpr>, HashMap<String, ConstArgExpr>) =
        (HashMap::new(), HashMap::new());
    for (tp, arg) in trait_def.params.iter().zip(&impl_def.trait_args) {
        match (&tp.kind, arg) {
            (GenericParamKind::Type { .. }, GenericArg::Type(t)) => {
                tmap.insert(tp.name.text.clone(), t.clone());
            }
            (GenericParamKind::Const, GenericArg::Const(expr)) => {
                cmap.insert(tp.name.text.clone(), expr.clone());
            }
            _ => {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::GenericArity,
                        impl_def.trait_name.span,
                        format!(
                            "generic argument kind mismatch for trait `{}` parameter `{}`",
                            trait_def.name.text, tp.name.text
                        ),
                    ),
                ));
            }
        }
    }
    let tokens = &env.units[unit].tokens;
    let layout = &env.units[unit].layout;
    let (tset, cset) = param_sets(&impl_def.params);
    let mut provided = HashSet::new();
    for item in &impl_def.block.kids {
        match item.rule {
            Procedure => {
                let sig =
                    read_method_sig(item, tokens, layout, &tset, &cset).map_err(|d| (unit, d))?;
                if !provided.insert(sig.name.text.clone()) {
                    return Err(dup_impl_item(unit, &sig.name));
                }
                let Some(expected) = trait_def.method(&sig.name.text) else {
                    return Err(unexpected_item(unit, trait_def, &sig.name, "method"));
                };
                check_method_match(
                    env,
                    unit,
                    trait_def,
                    expected,
                    &sig,
                    &tmap,
                    &cmap,
                    &impl_def.target,
                )?;
            }
            ConstDeclaration => {
                let sig = read_const_sig(item, tokens, layout, &tset, &cset, false)
                    .map_err(|d| (unit, d))?;
                if !provided.insert(sig.name.text.clone()) {
                    return Err(dup_impl_item(unit, &sig.name));
                }
                let Some(expected) = trait_def.assoc_const(&sig.name.text) else {
                    return Err(unexpected_item(unit, trait_def, &sig.name, "constant"));
                };
                if !sig.has_default {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::TraitMismatch,
                            sig.name.span,
                            format!(
                                "associated constant `{}` in impl of `{}` must have a value",
                                sig.name.text, trait_def.name.text
                            ),
                        ),
                    ));
                }
                if let (Some(exp_ty), Some(act_ty)) = (&expected.ty, &sig.ty) {
                    let exp = env.resolve_type_aliases(
                        trait_def.unit,
                        &subst_type_with_const_exprs(exp_ty, &tmap, &cmap, Some(&impl_def.target)),
                        0,
                    )?;
                    let act = env.resolve_type_aliases(
                        unit,
                        &subst_type_with_const_exprs(
                            act_ty,
                            &HashMap::new(),
                            &HashMap::new(),
                            Some(&impl_def.target),
                        ),
                        0,
                    )?;
                    if exp != act {
                        return Err((
                            unit,
                            Diagnostic::new(
                                Code::TraitMismatch,
                                sig.name.span,
                                format!(
                                    "associated constant `{}` has type `{}`, expected `{}` for trait `{}`",
                                    sig.name.text,
                                    display_type(&act),
                                    display_type(&exp),
                                    trait_def.name.text
                                ),
                            ),
                        ));
                    }
                }
            }
            ConstFunction => {
                let sig =
                    read_const_fn_sig(item, tokens, layout, &tset, &cset).map_err(|d| (unit, d))?;
                if !provided.insert(sig.name.text.clone()) {
                    return Err(dup_impl_item(unit, &sig.name));
                }
                let Some(expected) = trait_def.const_fn(&sig.name.text) else {
                    return Err(unexpected_item(unit, trait_def, &sig.name, "const fn"));
                };
                check_const_fn_match(
                    env,
                    unit,
                    trait_def,
                    expected,
                    &sig,
                    &tmap,
                    &cmap,
                    &impl_def.target,
                )?;
            }
            _ => {}
        }
    }
    check_required_items(unit, trait_def, impl_def, &provided)
}

fn check_required_items(
    unit: usize,
    trait_def: &TraitDef,
    impl_def: &TraitImplDef,
    provided: &HashSet<String>,
) -> Result<(), Failure> {
    let tr_shown = crate::imports_span::strip_private_scope(&trait_def.name.text);
    let ty_shown = display_type(&impl_def.target);
    for m in &trait_def.methods {
        if !provided.contains(&m.name.text) && m.default_body.is_none() {
            return Err((
                unit,
                Diagnostic::new(
                    Code::MissingTraitItem,
                    impl_def.span,
                    format!(
                        "missing required method `{}` in impl of trait `{tr_shown}` for `{ty_shown}`",
                        m.name.text
                    ),
                ),
            ));
        }
    }
    for c in &trait_def.consts {
        if !provided.contains(&c.name.text) && !c.has_default {
            return Err((
                unit,
                Diagnostic::new(
                    Code::MissingTraitItem,
                    impl_def.span,
                    format!(
                        "missing required associated constant `{}` in impl of trait `{tr_shown}` for `{ty_shown}`",
                        c.name.text
                    ),
                ),
            ));
        }
    }
    for f in &trait_def.const_fns {
        if !provided.contains(&f.name.text) && f.default_body.is_none() {
            return Err((
                unit,
                Diagnostic::new(
                    Code::MissingTraitItem,
                    impl_def.span,
                    format!(
                        "missing required const fn `{}` in impl of trait `{tr_shown}` for `{ty_shown}`",
                        f.name.text
                    ),
                ),
            ));
        }
    }
    Ok(())
}

fn dup_impl_item(unit: usize, name: &recant_ast::ast::Name) -> Failure {
    (
        unit,
        Diagnostic::new(
            Code::Duplicate,
            name.span,
            format!("duplicate trait impl item `{}`", name.text),
        ),
    )
}

fn unexpected_item(
    unit: usize,
    trait_def: &TraitDef,
    name: &recant_ast::ast::Name,
    kind: &str,
) -> Failure {
    let shown = crate::imports_span::strip_private_scope(&trait_def.name.text);
    if trait_def.has_item(&name.text) {
        (
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                name.span,
                format!(
                    "`{}` in impl of trait `{shown}` has the wrong item kind (found {kind})",
                    name.text
                ),
            ),
        )
    } else {
        (
            unit,
            Diagnostic::new(
                Code::MissingTraitItem,
                name.span,
                format!("{kind} `{}` is not a member of trait `{shown}`", name.text),
            ),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn check_method_match(
    env: &MonoEnv,
    unit: usize,
    trait_def: &TraitDef,
    expected: &TraitMethodSig,
    actual: &TraitMethodSig,
    tmap: &HashMap<String, TypeExpr>,
    cmap: &HashMap<String, ConstArgExpr>,
    target: &TypeExpr,
) -> Result<(), Failure> {
    if !generic_kinds_match(&expected.params, &actual.params) {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                actual.name.span,
                format!(
                    "method `{}` generic parameters do not match trait `{}`",
                    actual.name.text, trait_def.name.text
                ),
            ),
        ));
    }
    if expected.args.len() != actual.args.len() {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                actual.name.span,
                format!(
                    "method `{}` expects {} parameter(s) from trait `{}`, found {}",
                    actual.name.text,
                    expected.args.len(),
                    trait_def.name.text,
                    actual.args.len()
                ),
            ),
        ));
    }
    let mut method_tmap = tmap.clone();
    let mut method_cmap = cmap.clone();
    for (ep, ap) in expected.params.iter().zip(&actual.params) {
        match ep.kind {
            GenericParamKind::Type { .. } => {
                method_tmap.insert(
                    ep.name.text.clone(),
                    TypeExpr {
                        secret: false,
                        kind: TypeKind::Param(ap.name.text.clone()),
                    },
                );
            }
            GenericParamKind::Const => {
                method_cmap.insert(
                    ep.name.text.clone(),
                    ConstArgExpr::Param(ap.name.text.clone()),
                );
            }
        }
    }
    for (exp, act) in expected.args.iter().zip(&actual.args) {
        check_param_match(
            env,
            unit,
            trait_def.unit,
            &actual.name.text,
            exp,
            act,
            &method_tmap,
            &method_cmap,
            target,
        )?;
    }
    check_effects_compatible(
        unit,
        &actual.name,
        &trait_def.name.text,
        &expected.effects,
        &actual.effects,
    )
}

#[allow(clippy::too_many_arguments)]
fn check_param_match(
    env: &MonoEnv,
    unit: usize,
    trait_unit: usize,
    method: &str,
    exp: &MethodParamSig,
    act: &MethodParamSig,
    tmap: &HashMap<String, TypeExpr>,
    cmap: &HashMap<String, ConstArgExpr>,
    target: &TypeExpr,
) -> Result<(), Failure> {
    if exp.is_receiver != act.is_receiver || exp.borrow != act.borrow || exp.secret != act.secret {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                act.span,
                format!("parameter receiver/borrow/secrecy mismatch in trait method `{method}`"),
            ),
        ));
    }
    let exp_ty = env.resolve_type_aliases(
        trait_unit,
        &subst_type_with_const_exprs(&exp.ty, tmap, cmap, Some(target)),
        0,
    )?;
    let act_ty = env.resolve_type_aliases(
        unit,
        &subst_type_with_const_exprs(&act.ty, &HashMap::new(), &HashMap::new(), Some(target)),
        0,
    )?;
    if exp_ty != act_ty {
        return Err((
            unit,
            Diagnostic::new(
                Code::TraitMismatch,
                act.span,
                format!(
                    "parameter type mismatch in trait method `{method}`: expected `{}`, found `{}`",
                    display_type(&exp_ty),
                    display_type(&act_ty)
                ),
            ),
        ));
    }
    Ok(())
}
