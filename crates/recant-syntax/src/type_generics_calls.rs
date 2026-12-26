#![doc = "Rewriting generic function calls, trait method calls, const calls, and associated targets."]

use crate::borrow::Borrow;
use crate::const_generics_check::replace;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::mono_types::{TraitBoundSpec, TypeExpr, TypeKind, mangle_trait_item};
use crate::read::{Reader, kids};
use crate::trait_solve::solve_trait_bound;
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_const_calls::rewrite_associated_target;
use crate::type_generics_infer::{infer_call_args, resolve_concrete_trait_method};
use crate::type_generics_scope::{
    TypeScope, arg_type, field_type, place_type, resolve_instantiated_name,
};
use crate::type_generics_subst::{SubstCtx, rewrite_node};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

pub(crate) fn rewrite_call(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
    depth: usize,
) -> Result<(), Failure> {
    for child in &mut node.kids {
        if child.rule == ArgumentList {
            rewrite_node(env, unit, child, ctx, scope, depth)?;
        }
    }
    if let Some(at) = node.kids.iter().position(|k| k.rule == MethodTarget) {
        rewrite_method_call(env, unit, node, at, ctx, scope, depth)?;
        return Ok(());
    }
    if let Some(at) = node.kids.iter().position(|k| k.rule == AssociatedTarget) {
        rewrite_associated_target(env, unit, &mut node.kids[at], ctx, depth)?;
    }
    let Some(id_pos) = node.kids.iter().position(|k| k.rule == Identifier) else {
        return Ok(());
    };
    let callee = Reader::new(&env.units[unit].tokens)
        .name(&node.kids[id_pos])
        .map_err(|d| (unit, d))?;
    if let Some((head, member)) = callee.text.rsplit_once("::")
        && let Some(lowered) = resolve_qualified_fn(
            env,
            unit,
            head,
            member,
            node,
            ctx,
            scope,
            callee.span,
            depth,
        )?
    {
        replace(
            &mut node.kids[id_pos],
            &mut env.units[unit].tokens,
            lowered.clone(),
            None,
        );
        if let Some(tpl) = env
            .fn_templates
            .get(&lowered)
            .cloned()
            .filter(|t| env.units[unit].visible.contains(&t.unit))
        {
            let span = Reader::new(&env.units[unit].tokens).span(node);
            let args = infer_call_args(
                env,
                unit,
                node,
                tpl.unit,
                &tpl.tree,
                &tpl.params,
                &tpl.outer_ctx,
                ctx,
                scope,
                span,
                depth,
            )?;
            let concrete = env.instantiate_fn(&lowered, args, unit, span, depth + 1)?;
            replace(
                &mut node.kids[id_pos],
                &mut env.units[unit].tokens,
                concrete,
                None,
            );
            node.kids.retain(|k| k.rule != ConstArguments);
        }
        return Ok(());
    }
    if let Some(tpl) = env
        .fn_templates
        .get(&callee.text)
        .cloned()
        .filter(|t| env.units[unit].visible.contains(&t.unit))
    {
        let span = Reader::new(&env.units[unit].tokens).span(node);
        let args = infer_call_args(
            env,
            unit,
            node,
            tpl.unit,
            &tpl.tree,
            &tpl.params,
            &tpl.outer_ctx,
            ctx,
            scope,
            span,
            depth,
        )?;
        let concrete = env.instantiate_fn(&callee.text, args, unit, span, depth + 1)?;
        replace(
            &mut node.kids[id_pos],
            &mut env.units[unit].tokens,
            concrete,
            None,
        );
        node.kids.retain(|k| k.rule != ConstArguments);
        return Ok(());
    }
    let ca_kids = kids(node, ConstArguments);
    if let Some(ca) = ca_kids.first()
        && ca.kids.iter().any(|k| k.rule == ModernType)
    {
        return Err((
            unit,
            Diagnostic::new(
                Code::GenericArity,
                Reader::new(&env.units[unit].tokens).span(ca),
                format!(
                    "procedure `{}` does not accept generic type arguments",
                    crate::imports_span::strip_private_scope(&callee.text)
                ),
            ),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn resolve_qualified_fn(
    env: &mut MonoEnv,
    unit: usize,
    head: &str,
    member: &str,
    call: &Cst,
    ctx: &SubstCtx,
    scope: &TypeScope,
    span: Span,
    depth: usize,
) -> Result<Option<String>, Failure> {
    if head == "Self"
        && let Some(tc) = &ctx.trait_ctx
    {
        if env.traits[&tc.trait_name].method(member).is_some() {
            return Ok(Some(mangle_trait_item(
                &tc.concrete_ty,
                &tc.trait_name,
                &tc.trait_args,
                member,
            )));
        }
        if let TypeKind::Named { name, .. } = &tc.concrete_ty.kind {
            return Ok(Some(format!("{name}::{member}")));
        }
    }
    if let Some(bounds) = ctx.param_bounds.get(head) {
        let mut hits = Vec::new();
        for b in bounds {
            if env.traits[&b.trait_name].method(member).is_some() {
                hits.push(mangle_trait_item(
                    &b.concrete_ty,
                    &b.trait_name,
                    &b.trait_args,
                    member,
                ));
            }
        }
        return match hits.as_slice() {
            [one] => Ok(Some(one.clone())),
            [] => Ok(None),
            _ => Err((
                unit,
                Diagnostic::new(
                    Code::GenericArity,
                    span,
                    format!("ambiguous trait method `{head}::{member}`"),
                ),
            )),
        };
    }
    if let Some(tr) = env
        .traits
        .get(head)
        .cloned()
        .filter(|t| env.trait_visible(unit, t) && t.params.is_empty())
        && tr.method(member).is_some()
        && let Some(first_arg) = kids(call, ArgumentList)
            .first()
            .and_then(|l| kids(l, Argument).first().copied())
        && let Some(recv_ty) = arg_type(env, unit, first_arg, scope)
    {
        let bound = TraitBoundSpec {
            trait_name: tr.name.text.clone(),
            args: Vec::new(),
            span,
        };
        let mut active = HashSet::new();
        let inst = solve_trait_bound(env, unit, &bound, &recv_ty, depth + 1, &mut active, span)?;
        return Ok(Some(mangle_trait_item(
            &inst.concrete_ty,
            &inst.trait_name,
            &inst.trait_args,
            member,
        )));
    }
    if let Some((orig, repl)) = &ctx.owner_rename
        && head == orig
    {
        return Ok(Some(format!("{repl}::{member}")));
    }
    let concrete_ty = TypeExpr::named(head, Vec::new());
    if let Some((lowered, _)) =
        resolve_concrete_trait_method(env, unit, &concrete_ty, member, span, depth)?
    {
        return Ok(Some(lowered));
    }
    Ok(None)
}

fn rewrite_method_call(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    at: usize,
    ctx: &SubstCtx,
    scope: &TypeScope,
    depth: usize,
) -> Result<(), Failure> {
    let target = node.kids[at].clone();
    let reader = Reader::new(&env.units[unit].tokens);
    let ids = kids(&target, Identifier);
    let (method_node, receiver_ids) = ids.split_last().expect("method target");
    let method_name = reader.name(method_node).map_err(|d| (unit, d))?;
    let places = kids(&target, Place);
    let indexed = places.first().copied();
    let (recv_ty, recv_origin) = if let Some(place) = indexed {
        let Some((mut ty, _)) = place_type(env, unit, place, scope) else {
            return Ok(());
        };
        ty = match ty.kind {
            TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => *e,
            _ => return Ok(()),
        };
        for id in receiver_ids {
            let fname = reader.name(id).map_err(|d| (unit, d))?.text;
            let Some(next) = field_type(env, unit, &ty, &fname) else {
                return Ok(());
            };
            ty = resolve_instantiated_name(env, &next);
        }
        (ty, None)
    } else {
        let head = reader.name(receiver_ids[0]).map_err(|d| (unit, d))?;
        let Some((mut ty, mut origin)) = scope.get(&head.text).cloned() else {
            return Ok(());
        };
        ty = resolve_instantiated_name(env, &ty);
        for id in &receiver_ids[1..] {
            let fname = reader.name(id).map_err(|d| (unit, d))?.text;
            let Some(next) = field_type(env, unit, &ty, &fname) else {
                return Ok(());
            };
            ty = resolve_instantiated_name(env, &next);
            origin = None;
        }
        (ty, origin)
    };
    let resolved = resolve_param_method(env, unit, recv_origin.as_deref(), &method_name, ctx)?;
    let hit = match resolved {
        Some(h) => Some(h),
        None => {
            if let TypeKind::Named { name, .. } = &recv_ty.kind
                && let Some(tpl) = env
                    .fn_templates
                    .get(&format!("{name}::{}", method_name.text))
                    .cloned()
                    .filter(|t| env.units[unit].visible.contains(&t.unit))
            {
                let borrow = template_first_borrow(&tpl.tree);
                Some((format!("{name}::{}", method_name.text), borrow))
            } else {
                resolve_concrete_trait_method(
                    env,
                    unit,
                    &recv_ty,
                    &method_name.text,
                    method_name.span,
                    depth,
                )?
            }
        }
    };
    let Some((lowered_fn, borrow)) = hit else {
        return Ok(());
    };
    let mut place = if let Some(idx_place) = indexed {
        let mut el = target.clone();
        el.rule = ArrayElement;
        el.kids.pop();
        el.kids.pop();
        el.end = el.kids.last().map_or(idx_place.end, |k| k.end);
        el
    } else {
        Cst {
            rule: Place,
            start: receiver_ids[0].start,
            end: receiver_ids.last().expect("recv").end,
            kids: receiver_ids.iter().map(|n| (*n).clone()).collect(),
        }
    };
    let pspan = Reader::new(&env.units[unit].tokens).span(&place);
    place.end = place.kids.last().map_or(place.end, |k| k.end);
    let mut arg = Cst {
        rule: Argument,
        start: place.start,
        end: place.end,
        kids: vec![place],
    };
    if borrow != Borrow::Bare {
        arg.kids.push(crate::impl_methods::token(
            &mut env.units[unit].tokens,
            And,
            "&",
            pspan,
        ));
    }
    if borrow == Borrow::Exclusive {
        arg.kids.push(crate::impl_methods::token(
            &mut env.units[unit].tokens,
            MutableQualifier,
            "mut",
            pspan,
        ));
    }
    node.kids[at] = crate::impl_methods::token(
        &mut env.units[unit].tokens,
        Identifier,
        &lowered_fn,
        method_name.span,
    );
    let args = node
        .kids
        .iter_mut()
        .find(|k| k.rule == ArgumentList)
        .expect("argument list");
    args.kids.insert(0, arg);
    if let Some(tpl) = env
        .fn_templates
        .get(&lowered_fn)
        .cloned()
        .filter(|t| env.units[unit].visible.contains(&t.unit))
    {
        let span = Reader::new(&env.units[unit].tokens).span(node);
        let inferred = infer_call_args(
            env,
            unit,
            node,
            tpl.unit,
            &tpl.tree,
            &tpl.params,
            &tpl.outer_ctx,
            ctx,
            scope,
            span,
            depth,
        )?;
        let concrete = env.instantiate_fn(&lowered_fn, inferred, unit, span, depth + 1)?;
        replace(
            &mut node.kids[at],
            &mut env.units[unit].tokens,
            concrete,
            None,
        );
        node.kids.retain(|k| k.rule != ConstArguments);
    }
    Ok(())
}

fn template_first_borrow(proc: &Cst) -> Borrow {
    let Some(param) = kids(proc, ParameterList)
        .into_iter()
        .flat_map(|l| kids(l, Parameter))
        .next()
    else {
        return Borrow::Exclusive;
    };
    if !kids(param, MutableQualifier).is_empty() {
        Borrow::Exclusive
    } else if !kids(param, And).is_empty() {
        Borrow::Shared
    } else {
        Borrow::Bare
    }
}

fn resolve_param_method(
    env: &MonoEnv,
    unit: usize,
    origin: Option<&str>,
    method_name: &recant_ast::ast::Name,
    ctx: &SubstCtx,
) -> Result<Option<(String, Borrow)>, Failure> {
    let Some(origin) = origin else {
        return Ok(None);
    };
    if origin == "Self"
        && let Some(tc) = &ctx.trait_ctx
        && let Some(msig) = env.traits[&tc.trait_name].method(&method_name.text)
        && let Some(r) = msig.args.first().filter(|p| p.is_receiver)
    {
        return Ok(Some((
            mangle_trait_item(
                &tc.concrete_ty,
                &tc.trait_name,
                &tc.trait_args,
                &method_name.text,
            ),
            r.borrow,
        )));
    }
    let Some(bounds) = ctx.param_bounds.get(origin) else {
        return Ok(None);
    };
    let mut hits = Vec::new();
    for b in bounds {
        if let Some(msig) = env.traits[&b.trait_name].method(&method_name.text)
            && let Some(r) = msig.args.first().filter(|p| p.is_receiver)
        {
            hits.push((
                mangle_trait_item(
                    &b.concrete_ty,
                    &b.trait_name,
                    &b.trait_args,
                    &method_name.text,
                ),
                r.borrow,
            ));
        }
    }
    match hits.as_slice() {
        [one] => Ok(Some(one.clone())),
        [] => Ok(None),
        _ => Err((
            unit,
            Diagnostic::new(
                Code::GenericArity,
                method_name.span,
                format!(
                    "ambiguous trait method `{}` on `{origin}`",
                    method_name.text
                ),
            ),
        )),
    }
}
