#![doc = "Rewriting generic const calls and generic associated type targets."]

use crate::const_generics_check::replace;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::mono_parse::parse_expected_args;
use crate::mono_types::{GenericArg, TypeExpr, mangle_trait_item, subst_arg};
use crate::read::{Reader, kids};
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_infer::resolve_concrete_trait_method;
use crate::type_generics_scope::TypeScope;
use crate::type_generics_subst::{SubstCtx, rewrite_node};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashSet;

pub(crate) fn rewrite_const_call(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    for child in &mut node.kids {
        if child.rule == Expression {
            let mut scope = TypeScope::new();
            rewrite_node(env, unit, child, ctx, &mut scope, depth)?;
        }
    }
    let Some(id_pos) = node.kids.iter().position(|k| k.rule == Identifier) else {
        return Ok(());
    };
    let callee = Reader::new(&env.units[unit].tokens)
        .name(&node.kids[id_pos])
        .map_err(|d| (unit, d))?;
    let mut callee_name = callee.text.clone();
    if let Some((head, member)) = callee.text.rsplit_once("::") {
        if head == "Self"
            && let Some(tc) = &ctx.trait_ctx
            && env.traits[&tc.trait_name].const_fn(member).is_some()
        {
            callee_name =
                mangle_trait_item(&tc.concrete_ty, &tc.trait_name, &tc.trait_args, member);
            replace(
                &mut node.kids[id_pos],
                &mut env.units[unit].tokens,
                callee_name.clone(),
                None,
            );
        } else if let Some(bounds) = ctx.param_bounds.get(head) {
            let mut hits = Vec::new();
            for b in bounds {
                if env.traits[&b.trait_name].const_fn(member).is_some() {
                    hits.push(mangle_trait_item(
                        &b.concrete_ty,
                        &b.trait_name,
                        &b.trait_args,
                        member,
                    ));
                }
            }
            match hits.as_slice() {
                [one] => {
                    callee_name = one.clone();
                    replace(
                        &mut node.kids[id_pos],
                        &mut env.units[unit].tokens,
                        callee_name.clone(),
                        None,
                    );
                }
                [] => {}
                _ => {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            callee.span,
                            format!("ambiguous trait const fn `{}`", callee.text),
                        ),
                    ));
                }
            }
        } else if !env
            .inherent_methods
            .contains_key(&(head.to_owned(), member.to_owned()))
        {
            let concrete_ty = TypeExpr::named(head, Vec::new());
            if let Some(lowered) =
                env.concrete_trait_const_fn(unit, &concrete_ty, member, callee.span, depth)?
            {
                callee_name = lowered;
                replace(
                    &mut node.kids[id_pos],
                    &mut env.units[unit].tokens,
                    callee_name.clone(),
                    None,
                );
            }
        }
    }
    if let Some(tpl) = env
        .const_fn_templates
        .get(&callee_name)
        .cloned()
        .filter(|t| env.units[unit].visible.contains(&t.unit))
    {
        let span = Reader::new(&env.units[unit].tokens).span(node);
        let explicit_kids = kids(node, ConstArguments);
        let Some(explicit) = explicit_kids.first().copied() else {
            return Err((
                unit,
                Diagnostic::new(
                    Code::GenericArity,
                    span,
                    format!(
                        "generic const fn `{}` requires explicit generic arguments",
                        callee_name
                    ),
                ),
            ));
        };
        let outer_t: HashSet<String> = ctx.type_map.keys().cloned().collect();
        let outer_c: HashSet<String> = ctx.const_map.keys().cloned().collect();
        let parsed = parse_expected_args(
            explicit,
            &tpl.params,
            &env.units[unit].tokens,
            &env.units[unit].layout,
            &outer_t,
            &outer_c,
            false,
        )
        .map_err(|d| (unit, d))?;
        let mut concrete_args = Vec::with_capacity(parsed.len());
        for a in parsed {
            let sa = subst_arg(&a, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
            match sa {
                GenericArg::Type(t) => {
                    concrete_args.push(GenericArg::Type(env.materialize_type(
                        unit,
                        &t,
                        span,
                        depth + 1,
                    )?));
                }
                GenericArg::Const(v) => concrete_args.push(GenericArg::Const(v)),
                GenericArg::Hole => {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            span,
                            "cannot infer `_` generic argument in const fn call",
                        ),
                    ));
                }
            }
        }
        let concrete =
            env.instantiate_const_fn(&callee_name, concrete_args, unit, span, depth + 1)?;
        replace(
            &mut node.kids[id_pos],
            &mut env.units[unit].tokens,
            concrete,
            None,
        );
        node.kids.retain(|k| k.rule != ConstArguments);
    }
    Ok(())
}

pub(crate) fn rewrite_associated_target(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let ids = kids(node, Identifier);
    if ids.len() < 2 {
        return Ok(());
    }
    let owner = Reader::new(&env.units[unit].tokens)
        .name(ids[0])
        .map_err(|d| (unit, d))?;
    let member = Reader::new(&env.units[unit].tokens)
        .name(ids[1])
        .map_err(|d| (unit, d))?;
    let Some(tpl) = env
        .type_templates
        .get(&owner.text)
        .cloned()
        .filter(|t| env.units[unit].visible.contains(&t.unit))
    else {
        return Ok(());
    };
    let ca_kids = kids(node, ConstArguments);
    let Some(ca) = ca_kids.first().copied() else {
        return Ok(());
    };
    let outer_t: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let outer_c: HashSet<String> = ctx.const_map.keys().cloned().collect();
    let parsed = parse_expected_args(
        ca,
        &tpl.params,
        &env.units[unit].tokens,
        &env.units[unit].layout,
        &outer_t,
        &outer_c,
        false,
    )
    .map_err(|d| (unit, d))?;
    let mut concrete_args = Vec::with_capacity(parsed.len());
    for a in parsed {
        let sa = subst_arg(&a, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
        match sa {
            GenericArg::Type(t) => {
                concrete_args.push(GenericArg::Type(env.materialize_type(
                    unit,
                    &t,
                    owner.span,
                    depth + 1,
                )?));
            }
            GenericArg::Const(v) => concrete_args.push(GenericArg::Const(v)),
            GenericArg::Hole => {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::GenericArity,
                        owner.span,
                        "cannot use `_` in associated type target",
                    ),
                ));
            }
        }
    }
    let concrete = env.instantiate_type(&owner.text, concrete_args, unit, owner.span, depth + 1)?;
    let concrete_ty = TypeExpr::named(concrete.clone(), Vec::new());
    let target_name = if let Some(c) =
        env.concrete_trait_const(unit, &concrete_ty, &member.text, member.span, depth)?
    {
        c
    } else if let Some((m, _)) =
        resolve_concrete_trait_method(env, unit, &concrete_ty, &member.text, member.span, depth)?
    {
        m
    } else {
        format!("{concrete}::{}", member.text)
    };
    replace(node, &mut env.units[unit].tokens, target_name, None);
    Ok(())
}
