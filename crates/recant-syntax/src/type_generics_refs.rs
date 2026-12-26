#![doc = "Rewriting associated constants, const parameters, and generic enum pattern tags."]

use crate::const_generics_check::replace;
use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::mono_types::{TypeExpr, TypeKind, mangle_trait_item};
use crate::read::{Reader, kids, leaf};
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_scope::{TypeScope, place_type};
use crate::type_generics_subst::SubstCtx;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn rewrite_const_value_ref(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<bool, Failure> {
    let ids = kids(node, Identifier);
    if ids.len() == 1 && node.kids.len() == 1 {
        let name = Reader::new(&env.units[unit].tokens)
            .name(ids[0])
            .map_err(|d| (unit, d))?;
        if let Some(&val) = ctx.const_map.get(&name.text) {
            replace(
                &mut node.kids[0],
                &mut env.units[unit].tokens,
                val.to_string(),
                Some(val),
            );
            return Ok(true);
        }
        if let Some(repl) = resolve_assoc_const_name(env, unit, &name.text, name.span, ctx, depth)?
        {
            replace(&mut node.kids[0], &mut env.units[unit].tokens, repl, None);
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn rewrite_place_ref(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
    in_primary: bool,
) -> Result<bool, Failure> {
    let ids = kids(node, Identifier);
    if ids.len() == 1 && node.kids.len() == 1 {
        let name = Reader::new(&env.units[unit].tokens)
            .name(ids[0])
            .map_err(|d| (unit, d))?;
        if in_primary && let Some(&val) = ctx.const_map.get(&name.text) {
            replace(
                node,
                &mut env.units[unit].tokens,
                val.to_string(),
                Some(val),
            );
            return Ok(true);
        }
        if let Some(repl) = resolve_assoc_const_name(env, unit, &name.text, name.span, ctx, depth)?
        {
            replace(&mut node.kids[0], &mut env.units[unit].tokens, repl, None);
            return Ok(true);
        }
    }
    Ok(false)
}

fn resolve_assoc_const_name(
    env: &mut MonoEnv,
    unit: usize,
    text: &str,
    span: Span,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<Option<String>, Failure> {
    let Some((head, member)) = text.rsplit_once("::") else {
        return Ok(None);
    };
    if head == "Self"
        && let Some(tc) = &ctx.trait_ctx
    {
        if env.traits[&tc.trait_name].assoc_const(member).is_some() {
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
            if env.traits[&b.trait_name].assoc_const(member).is_some() {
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
                    format!("ambiguous associated constant `{text}`"),
                ),
            )),
        };
    }
    if let Some((orig, repl)) = &ctx.owner_rename
        && head == orig
    {
        return Ok(Some(format!("{repl}::{member}")));
    }
    if !env
        .inherent_methods
        .contains_key(&(head.to_owned(), member.to_owned()))
    {
        let concrete_ty = TypeExpr::named(head, Vec::new());
        if let Some(lowered) = env.concrete_trait_const(unit, &concrete_ty, member, span, depth)? {
            return Ok(Some(lowered));
        }
    }
    Ok(None)
}

pub(crate) fn rewrite_variant_tag(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    depth: usize,
) -> Result<(), Failure> {
    let ids: Vec<usize> = node
        .kids
        .iter()
        .enumerate()
        .filter_map(|(i, k)| (k.rule == Identifier).then_some(i))
        .collect();
    if ids.len() >= 2 {
        let reader = Reader::new(&env.units[unit].tokens);
        if let (Ok(head), Ok(member)) = (
            reader.name(&node.kids[ids[0]]),
            reader.name(&node.kids[ids[1]]),
        ) {
            let full = format!("{}::{}", head.text, member.text);
            let span = head.span.to(member.span);
            if let Some(repl) = resolve_assoc_const_name(env, unit, &full, span, ctx, depth)? {
                if let Some((owner, mem)) = repl.rsplit_once("::") {
                    replace(
                        &mut node.kids[ids[0]],
                        &mut env.units[unit].tokens,
                        owner.to_owned(),
                        None,
                    );
                    replace(
                        &mut node.kids[ids[1]],
                        &mut env.units[unit].tokens,
                        mem.to_owned(),
                        None,
                    );
                } else {
                    let start = env.units[unit].tokens.len();
                    env.units[unit].tokens.push(crate::lexer::Token {
                        text: repl,
                        span,
                        kind: crate::lexer::Kind::Identifier,
                    });
                    node.rule = Place;
                    node.start = start;
                    node.end = start + 1;
                    node.kids = vec![Cst {
                        rule: Identifier,
                        start,
                        end: start + 1,
                        kids: Vec::new(),
                    }];
                }
                return Ok(());
            }
            let mapped = if head.text == "Self" {
                ctx.self_ty.as_ref()
            } else {
                ctx.type_map.get(&head.text)
            };
            if let Some(ty) = mapped {
                if let TypeKind::Named { name, .. } = &ty.kind {
                    replace(
                        &mut node.kids[ids[0]],
                        &mut env.units[unit].tokens,
                        name.clone(),
                        None,
                    );
                    return Ok(());
                }
                if let TypeKind::Scalar(sc) = ty.kind
                    && matches!(member.text.as_str(), "BITS" | "MIN" | "MAX")
                {
                    node.rule = ScalarLimit;
                    node.kids[ids[0]] =
                        crate::type_alias::scalar(&mut env.units[unit].tokens, sc, head.span);
                    return Ok(());
                }
            }
        }
    }
    if let Some((orig, repl)) = &ctx.owner_rename
        && let Some(id) = node.kids.iter_mut().find(|k| k.rule == Identifier)
        && Reader::new(&env.units[unit].tokens)
            .name(id)
            .is_ok_and(|n| n.text == *orig || n.text == "Self")
    {
        replace(id, &mut env.units[unit].tokens, repl.clone(), None);
    }
    Ok(())
}

pub(crate) fn subject_type(
    env: &MonoEnv,
    unit: usize,
    node: &Cst,
    scope: &TypeScope,
) -> Option<TypeExpr> {
    let (place, is_array_el) = find_subject_place(node)?;
    let (mut ty, _) = place_type(env, unit, &place, scope)?;
    if is_array_el
        && let TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) = ty.kind
    {
        ty = *e;
    }
    Some(ty)
}

pub(crate) fn rewrite_enum_patterns(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    scope: &TypeScope,
) -> Result<(), Failure> {
    let subject = find_subject_place(node);
    let Some((place, is_array_el)) = subject else {
        return Ok(());
    };
    let Some((mut ty, _)) = place_type(env, unit, &place, scope) else {
        return Ok(());
    };
    if is_array_el
        && let TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) = ty.kind
    {
        ty = *e;
    }
    let resolved = env.resolve_type_aliases(unit, &ty, 0)?;
    let TypeKind::Named { name: concrete, .. } = resolved.kind else {
        return Ok(());
    };
    let Some((owner, _)) = env.concrete_types.get(&concrete).cloned() else {
        if let Some((orig, repl)) = &ctx.owner_rename
            && concrete == *repl
        {
            for child in &mut node.kids {
                if matches!(child.rule, MatchArm | MatchPattern | VariantTag) {
                    rename_pattern_owner(env, unit, child, orig, repl);
                }
            }
        }
        return Ok(());
    };
    for child in &mut node.kids {
        if matches!(child.rule, MatchArm | MatchPattern | VariantTag) {
            rename_pattern_owner(env, unit, child, &owner, &concrete);
        }
    }
    Ok(())
}

fn find_subject_place(node: &Cst) -> Option<(Cst, bool)> {
    let els = kids(node, ArrayElement);
    if let Some(el) = els.first() {
        return kids(el, Place).first().map(|p| ((*p).clone(), true));
    }
    let places = kids(node, Place);
    if let Some(p) = places.first() {
        return Some(((*p).clone(), false));
    }
    let exprs = kids(node, Expression);
    if let Some(expr) = exprs.first() {
        let l = leaf(expr);
        if l.rule == Place {
            return Some((l.clone(), false));
        }
        if let Some(el) = find_rule(expr, ArrayElement) {
            return kids(el, Place).first().map(|p| ((*p).clone(), true));
        }
        if let Some(p) = find_rule(expr, Place) {
            return Some((p.clone(), false));
        }
    }
    None
}

fn find_rule(node: &Cst, target: Rule) -> Option<&Cst> {
    if node.rule == target {
        return Some(node);
    }
    node.kids.iter().find_map(|k| find_rule(k, target))
}

fn rename_pattern_owner(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    owner: &str,
    concrete: &str,
) {
    if node.rule == Statements {
        return;
    }
    if node.rule == VariantTag
        && let Some(id) = node.kids.iter_mut().find(|k| k.rule == Identifier)
        && Reader::new(&env.units[unit].tokens)
            .name(id)
            .is_ok_and(|n| n.text == owner || n.text == "Self")
    {
        replace(id, &mut env.units[unit].tokens, concrete.to_owned(), None);
    }
    for child in &mut node.kids {
        rename_pattern_owner(env, unit, child, owner, concrete);
    }
}
