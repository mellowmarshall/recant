#![doc = "Generic enum pattern payload binding, struct field lookup, and local/let rewriting."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::mono_build::{build_array_elem, build_const_word, build_modern_type, build_type_inner};
use crate::mono_parse::parse_type_expr;
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParamKind, TypeExpr, TypeKind, needs_outer_secret, subst_type,
};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::traits_sig::param_sets;
use crate::type_alias::{scalar, token_node};
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_scope::{TypeScope, bind_decl_node};
use crate::type_generics_subst::{SubstCtx, parse_and_materialize, rewrite_node};
use std::collections::{HashMap, HashSet};

pub(crate) fn find_struct_field(
    sd: &Cst,
    tokens: &[Token],
    layout: &crate::structs::StructLayout,
    field: &str,
    tset: &HashSet<String>,
    cset: &HashSet<String>,
) -> Option<TypeExpr> {
    let reader = Reader::new(tokens);
    for fl in kids(sd, FieldList) {
        for fd in kids(fl, FieldDeclaration) {
            let Some(inner) = fd.kids.first() else {
                continue;
            };
            let ids = kids(inner, Identifier);
            let fid = match inner.rule {
                StructDeclaration | EnumDeclaration if ids.len() >= 2 => Some(ids[1]),
                VariableDeclaration | ArrayDeclaration => ids.first().copied(),
                _ => None,
            };
            if fid
                .and_then(|id| reader.name(id).ok())
                .is_some_and(|n| n.text == field)
            {
                return parse_type_expr(inner, tokens, layout, tset, cset).ok();
            }
        }
    }
    None
}

pub(crate) fn bind_pattern_payloads(
    env: &MonoEnv,
    unit: usize,
    pattern: &Cst,
    subject_ty: &TypeExpr,
    scope: &mut TypeScope,
) {
    let Ok(resolved) = env.resolve_type_aliases(unit, subject_ty, 0) else {
        return;
    };
    let TypeKind::Named { name, args, .. } = &resolved.kind else {
        return;
    };
    let mut stack = vec![pattern];
    while let Some(node) = stack.pop() {
        if let Some(vt) = kids(node, VariantTag).first() {
            let v_ids = kids(vt, Identifier);
            if let Some(v_id) = v_ids.last()
                && let Ok(vname) = Reader::new(&env.units[unit].tokens).name(v_id)
                && let Some(fields) = enum_variant_fields(env, unit, name, args, &vname.text)
            {
                for tp in kids(node, TuplePattern) {
                    for (id, (_, fty)) in kids(tp, Identifier).into_iter().zip(&fields) {
                        if let Ok(bname) = Reader::new(&env.units[unit].tokens).name(id)
                            && bname.text != "_"
                        {
                            scope.insert(bname.text, (fty.clone(), None));
                        }
                    }
                }
                for rp in kids(node, RecordPattern)
                    .into_iter()
                    .chain(kids(node, ModernRecordPattern))
                {
                    for id in kids(rp, Identifier) {
                        if let Ok(bname) = Reader::new(&env.units[unit].tokens).name(id)
                            && bname.text != "_"
                            && let Some((_, fty)) =
                                fields.iter().find(|(fnm, _)| fnm == &bname.text)
                        {
                            scope.insert(bname.text, (fty.clone(), None));
                        }
                    }
                }
            }
            continue;
        }
        stack.extend(&node.kids);
    }
}

fn enum_variant_fields(
    env: &MonoEnv,
    unit: usize,
    enum_name: &str,
    args: &[GenericArg],
    variant: &str,
) -> Option<Vec<(String, TypeExpr)>> {
    if !args.is_empty()
        && let Some(tpl) = env.type_templates.get(enum_name)
    {
        let (tset, cset) = param_sets(&tpl.params);
        let (mut tmap, mut cmap) = (HashMap::new(), HashMap::new());
        for (p, a) in tpl.params.iter().zip(args) {
            match (&p.kind, a) {
                (GenericParamKind::Type { .. }, GenericArg::Type(t)) => {
                    tmap.insert(p.name.text.clone(), t.clone());
                }
                (GenericParamKind::Const, GenericArg::Const(ConstArgExpr::Value(v))) => {
                    cmap.insert(p.name.text.clone(), *v);
                }
                _ => {}
            }
        }
        return extract_variant_fields(
            &tpl.tree,
            &env.units[tpl.unit].tokens,
            &env.units[tpl.unit].layout,
            variant,
            &tset,
            &cset,
            &tmap,
            &cmap,
        );
    }
    for &u in &env.units[unit].visible {
        for decl in header_kids(&env.units[u].tree, Declaration) {
            let Some(ed) = decl.kids.first().filter(|k| k.rule == EnumDefinition) else {
                continue;
            };
            if Reader::new(&env.units[u].tokens)
                .name(kids(ed, Identifier)[0])
                .is_ok_and(|n| n.text == enum_name)
            {
                return extract_variant_fields(
                    ed,
                    &env.units[u].tokens,
                    &env.units[u].layout,
                    variant,
                    &HashSet::new(),
                    &HashSet::new(),
                    &HashMap::new(),
                    &HashMap::new(),
                );
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn extract_variant_fields(
    ed: &Cst,
    tokens: &[Token],
    layout: &crate::structs::StructLayout,
    variant: &str,
    tset: &HashSet<String>,
    cset: &HashSet<String>,
    tmap: &HashMap<String, TypeExpr>,
    cmap: &HashMap<String, u32>,
) -> Option<Vec<(String, TypeExpr)>> {
    let reader = Reader::new(tokens);
    for ev in kids(ed, EnumVariant) {
        if !kids(ev, Identifier)
            .first()
            .and_then(|id| reader.name(id).ok())
            .is_some_and(|n| n.text == variant)
        {
            continue;
        }
        let mut out = Vec::new();
        for tv in kids(ev, TupleVariant) {
            for (idx, ty_node) in tv
                .kids
                .iter()
                .filter(|k| {
                    matches!(
                        k.rule,
                        ModernScalarType
                            | ScalarType
                            | ModernType
                            | ModernArrayType
                            | ModernTupleType
                            | ModernNamedType
                    )
                })
                .enumerate()
            {
                if let Ok(ty) = parse_type_expr(ty_node, tokens, layout, tset, cset) {
                    out.push((idx.to_string(), subst_type(&ty, tmap, cmap, None)));
                }
            }
        }
        for rv in kids(ev, RecordVariant) {
            for vf in kids(rv, VariantField) {
                let ty_node = vf.kids.iter().find(|k| {
                    matches!(
                        k.rule,
                        ModernScalarType
                            | ScalarType
                            | ModernType
                            | ModernArrayType
                            | ModernTupleType
                            | ModernNamedType
                    )
                });
                if let (Some(fid), Some(ty_node)) = (kids(vf, Identifier).first(), ty_node)
                    && let (Ok(fname), Ok(ty)) = (
                        reader.name(fid),
                        parse_type_expr(ty_node, tokens, layout, tset, cset),
                    )
                {
                    out.push((fname.text, subst_type(&ty, tmap, cmap, None)));
                }
            }
        }
        return Some(out);
    }
    None
}

pub(crate) fn rewrite_local_or_let(
    env: &mut MonoEnv,
    unit: usize,
    node: &mut Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
    depth: usize,
) -> Result<(), Failure> {
    let is_local = node.rule == LocalStatement;
    let mark = is_local.then(|| scope.mark());
    let tparams: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let cparams: HashSet<String> = ctx.const_map.keys().cloned().collect();
    bind_decl_node(env, unit, node, ctx, &tparams, &cparams, scope);
    let already_secret = !kids(node, SecretQualifier).is_empty();
    let mut attach_secret = None;
    let mut res = Ok(());
    for child in &mut node.kids {
        if matches!(
            child.rule,
            ModernScalarType
                | ModernArrayType
                | ModernSimdType
                | ModernTupleType
                | ModernNamedType
                | ModernType
        ) {
            match parse_and_materialize(env, unit, child, ctx, depth) {
                Ok(Some(mat)) => {
                    let span = Reader::new(&env.units[unit].tokens).span(child);
                    if needs_outer_secret(&mat) && !already_secret {
                        attach_secret = Some(span);
                    }
                    *child = match &mat.kind {
                        TypeKind::Scalar(r) => scalar(&mut env.units[unit].tokens, *r, span),
                        TypeKind::Array(e, d) => Cst {
                            rule: ModernArrayType,
                            start: child.start,
                            end: child.end,
                            kids: vec![
                                build_array_elem(e, &mut env.units[unit].tokens, span),
                                build_const_word(d, &mut env.units[unit].tokens, span),
                            ],
                        },
                        TypeKind::Simd(e, d) => Cst {
                            rule: ModernSimdType,
                            start: child.start,
                            end: child.end,
                            kids: vec![
                                build_modern_type(e, &mut env.units[unit].tokens, span),
                                build_const_word(d, &mut env.units[unit].tokens, span),
                            ],
                        },
                        TypeKind::Tuple(_) => {
                            build_type_inner(&mat.kind, &mut env.units[unit].tokens, span)
                        }
                        _ => Cst {
                            rule: ModernScalarType,
                            start: child.start,
                            end: child.end,
                            kids: vec![build_type_inner(
                                &mat.kind,
                                &mut env.units[unit].tokens,
                                span,
                            )],
                        },
                    };
                    continue;
                }
                Ok(None) => {}
                Err(e) => {
                    res = Err(e);
                    break;
                }
            }
        }
        if let Err(e) = rewrite_node(env, unit, child, ctx, scope, depth) {
            res = Err(e);
            break;
        }
    }
    if let Some(m) = mark {
        scope.rollback(m);
    }
    res?;
    if let Some(span) = attach_secret {
        node.kids.push(token_node(
            &mut env.units[unit].tokens,
            SecretQualifier,
            "secret".into(),
            Kind::Terminal,
            span,
        ));
    }
    Ok(())
}
