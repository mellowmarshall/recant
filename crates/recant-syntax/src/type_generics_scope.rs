#![doc = "Variable type scope tracking and trait receiver parameter lowering."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::{Kind, Token};
use crate::mono_build::rewrite_decl_node;
use crate::mono_parse::parse_type_expr;
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParamKind, TypeExpr, TypeKind, subst_type,
};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::scoped_map::ScopedMap;
use crate::traits_sig::param_sets;
use crate::type_alias::token_node;
use crate::type_generics::{Failure, MonoEnv};
use crate::type_generics_patterns::find_struct_field;
use crate::type_generics_subst::SubstCtx;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

pub(crate) type TypeScope = ScopedMap<(TypeExpr, Option<String>)>;

pub(crate) fn global_scope(env: &MonoEnv, unit: usize) -> Result<TypeScope, Failure> {
    let mut scope = TypeScope::new();
    let empty = HashSet::new();
    for &u in &env.units[unit].visible {
        for decl in header_kids(&env.units[u].tree, Declaration) {
            if let Some(d) = decl.kids.first() {
                bind_decl_node(env, u, d, &SubstCtx::empty(), &empty, &empty, &mut scope);
            }
        }
    }
    Ok(scope)
}

pub(crate) fn bind_decl_node(
    env: &MonoEnv,
    unit: usize,
    node: &Cst,
    ctx: &SubstCtx,
    tparams: &HashSet<String>,
    cparams: &HashSet<String>,
    scope: &mut TypeScope,
) {
    let tokens = &env.units[unit].tokens;
    let layout = &env.units[unit].layout;
    let reader = Reader::new(tokens);
    let ids = kids(node, Identifier);
    let var_id = match node.rule {
        StructDeclaration | EnumDeclaration if ids.len() >= 2 => ids[1],
        VariableDeclaration | ArrayDeclaration | SliceDeclaration | LocalStatement
        | LetStatement | ForStatement
            if !ids.is_empty() =>
        {
            ids[0]
        }
        _ => return,
    };
    let Ok(var_name) = reader.name(var_id) else {
        return;
    };
    if node.rule == ForStatement {
        scope.insert(
            var_name.text,
            (
                TypeExpr {
                    secret: false,
                    kind: TypeKind::Scalar(TypeU32),
                },
                None,
            ),
        );
        return;
    }
    let parsed = if matches!(node.rule, LocalStatement | LetStatement) {
        node.kids
            .iter()
            .find(|k| {
                matches!(
                    k.rule,
                    ModernType
                        | ModernScalarType
                        | ScalarType
                        | ModernArrayType
                        | ModernSimdType
                        | ModernTupleType
                        | ModernNamedType
                )
            })
            .and_then(|t| parse_type_expr(t, tokens, layout, tparams, cparams).ok())
    } else {
        parse_type_expr(node, tokens, layout, tparams, cparams).ok()
    };
    let Some(raw_ty) = parsed else {
        return;
    };
    let origin = match &raw_ty.kind {
        TypeKind::Param(p) => Some(p.clone()),
        TypeKind::SelfType => Some("Self".to_owned()),
        _ => None,
    };
    let subst = subst_type(&raw_ty, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
    let resolved = env.resolve_type_aliases(unit, &subst, 0).unwrap_or(subst);
    let stored = resolve_instantiated_name(env, &resolved);
    scope.insert(var_name.text, (stored, origin));
}

pub(crate) fn resolve_instantiated_name(env: &MonoEnv, ty: &TypeExpr) -> TypeExpr {
    match &ty.kind {
        TypeKind::Named {
            name,
            args,
            explicit_kind,
        } if !args.is_empty() => {
            let norm_args: Vec<GenericArg> = args
                .iter()
                .map(|a| match a {
                    GenericArg::Type(t) => GenericArg::Type(resolve_instantiated_name(env, t)),
                    other => other.clone(),
                })
                .collect();
            if let Some(concrete) = env
                .type_instances
                .get(&(name.clone(), norm_args.clone()))
                .or_else(|| env.type_instances.get(&(name.clone(), args.clone())))
            {
                return TypeExpr {
                    secret: ty.secret,
                    kind: TypeKind::Named {
                        name: concrete.clone(),
                        args: Vec::new(),
                        explicit_kind: None,
                    },
                };
            }
            TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Named {
                    name: name.clone(),
                    args: norm_args,
                    explicit_kind: *explicit_kind,
                },
            }
        }
        TypeKind::Array(e, d) => TypeExpr {
            secret: ty.secret,
            kind: TypeKind::Array(Box::new(resolve_instantiated_name(env, e)), d.clone()),
        },
        TypeKind::Simd(e, d) => TypeExpr {
            secret: ty.secret,
            kind: TypeKind::Simd(Box::new(resolve_instantiated_name(env, e)), d.clone()),
        },
        TypeKind::Slice(e) => TypeExpr {
            secret: ty.secret,
            kind: TypeKind::Slice(Box::new(resolve_instantiated_name(env, e))),
        },
        TypeKind::Tuple(es) => TypeExpr {
            secret: ty.secret,
            kind: TypeKind::Tuple(
                es.iter()
                    .map(|e| resolve_instantiated_name(env, e))
                    .collect(),
            ),
        },
        _ => ty.clone(),
    }
}

pub(crate) fn bind_params(
    env: &MonoEnv,
    unit: usize,
    proc: &Cst,
    ctx: &SubstCtx,
    scope: &mut TypeScope,
) {
    let tparams: HashSet<String> = ctx.type_map.keys().cloned().collect();
    let cparams: HashSet<String> = ctx.const_map.keys().cloned().collect();
    for list in kids(proc, ParameterList) {
        for p in &list.kids {
            if p.rule == ReceiverParameter {
                if let Some(self_ty) = &ctx.self_ty {
                    scope.insert(
                        "self".to_owned(),
                        (self_ty.clone(), Some("Self".to_owned())),
                    );
                }
            } else if p.rule == Parameter {
                let pdecls = kids(p, ParameterDeclaration);
                if let Some(decl) = pdecls.first().and_then(|d| d.kids.first()) {
                    bind_decl_node(env, unit, decl, ctx, &tparams, &cparams, scope);
                }
            }
        }
    }
}

pub(crate) fn place_type(
    env: &MonoEnv,
    unit: usize,
    place: &Cst,
    scope: &TypeScope,
) -> Option<(TypeExpr, Option<String>)> {
    let reader = Reader::new(&env.units[unit].tokens);
    let ids = kids(place, Identifier);
    let head = reader.name(ids.first()?).ok()?;
    let (mut ty, mut origin) = scope.get(&head.text)?.clone();
    ty = resolve_instantiated_name(env, &ty);
    for id in &ids[1..] {
        let fname = reader.name(id).ok()?.text;
        ty = field_type(env, unit, &ty, &fname)?;
        ty = resolve_instantiated_name(env, &ty);
        origin = None;
    }
    Some((ty, origin))
}

pub(crate) fn field_type(
    env: &MonoEnv,
    unit: usize,
    ty: &TypeExpr,
    field: &str,
) -> Option<TypeExpr> {
    let resolved = env.resolve_type_aliases(unit, ty, 0).ok()?;
    match &resolved.kind {
        TypeKind::Tuple(elems) => {
            let idx = field.parse::<usize>().ok()?;
            elems.get(idx).cloned()
        }
        TypeKind::Named { name, args, .. } => {
            if !args.is_empty()
                && let Some(tpl) = env.type_templates.get(name)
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
                if let Some(raw) = find_struct_field(
                    &tpl.tree,
                    &env.units[tpl.unit].tokens,
                    &env.units[tpl.unit].layout,
                    field,
                    &tset,
                    &cset,
                ) {
                    return Some(resolve_instantiated_name(
                        env,
                        &subst_type(&raw, &tmap, &cmap, None),
                    ));
                }
            }
            for &u in &env.units[unit].visible {
                for decl in header_kids(&env.units[u].tree, Declaration) {
                    let Some(sd) = decl.kids.first().filter(|k| k.rule == StructDefinition) else {
                        continue;
                    };
                    if Reader::new(&env.units[u].tokens)
                        .name(kids(sd, Identifier)[0])
                        .is_ok_and(|n| n.text == *name)
                    {
                        return find_struct_field(
                            sd,
                            &env.units[u].tokens,
                            &env.units[u].layout,
                            field,
                            &HashSet::new(),
                            &HashSet::new(),
                        );
                    }
                }
            }
            None
        }
        _ => None,
    }
}

pub(crate) fn arg_type(
    env: &MonoEnv,
    unit: usize,
    arg: &Cst,
    scope: &TypeScope,
) -> Option<TypeExpr> {
    let els = kids(arg, ArrayElement);
    if let Some(el) = els.first() {
        let places = kids(el, Place);
        let base = places.first()?;
        let (mut ty, _) = place_type(env, unit, base, scope)?;
        let idx_count = kids(el, Expression).len();
        for _ in 0..idx_count {
            let outer_secret = ty.secret;
            ty = match ty.kind {
                TypeKind::Array(mut elem, _)
                | TypeKind::Simd(mut elem, _)
                | TypeKind::Slice(mut elem) => {
                    elem.secret |= outer_secret;
                    *elem
                }
                _ => return None,
            };
        }
        let reader = Reader::new(&env.units[unit].tokens);
        for id in kids(el, Identifier) {
            let fname = reader.name(id).ok()?.text;
            ty = field_type(env, unit, &ty, &fname)?;
        }
        return Some(ty);
    }
    let slices = kids(arg, SliceArgument);
    if let Some(sa) = slices.first() {
        let places = kids(sa, Place);
        let base = places.first()?;
        let (ty, _) = place_type(env, unit, base, scope)?;
        return match ty.kind {
            TypeKind::Array(mut elem, _)
            | TypeKind::Simd(mut elem, _)
            | TypeKind::Slice(mut elem) => {
                elem.secret |= ty.secret;
                Some(TypeExpr {
                    secret: false,
                    kind: TypeKind::Slice(elem),
                })
            }
            _ => None,
        };
    }
    let places = kids(arg, Place);
    let place = places.first()?;
    place_type(env, unit, place, scope).map(|(t, _)| t)
}

pub(crate) fn lower_trait_receiver(
    proc: &mut Cst,
    tokens: &mut Vec<Token>,
    target: &TypeExpr,
    is_enum: bool,
) -> Result<(), Diagnostic> {
    let Some(list) = proc.kids.iter_mut().find(|k| k.rule == ParameterList) else {
        return Ok(());
    };
    for (idx, param) in list
        .kids
        .iter_mut()
        .filter(|p| matches!(p.rule, Parameter | ReceiverParameter))
        .enumerate()
    {
        if param.rule != ReceiverParameter {
            continue;
        }
        let span = Reader::new(tokens).span(param);
        if idx != 0 {
            return Err(Diagnostic::new(
                Code::Syntax,
                span,
                "`self` receiver must be the first parameter of a trait method",
            ));
        }
        if kids(param, SecretQualifier).len() > 1 {
            return Err(Diagnostic::new(
                Code::Syntax,
                span,
                "duplicate secret qualifier on receiver",
            ));
        }
        let self_span = tokens[param.end - 1].span;
        let self_id = token_node(
            tokens,
            Identifier,
            "self".into(),
            Kind::Identifier,
            self_span,
        );
        let mut decl = Cst {
            rule: StructDeclaration,
            start: param.start,
            end: param.end,
            kids: Vec::new(),
        };
        let mut ty = target.clone();
        if !kids(param, SecretQualifier).is_empty() {
            ty.secret = false;
        }
        rewrite_decl_node(&mut decl, self_id, &ty, tokens, self_span, is_enum);
        param.rule = Parameter;
        param
            .kids
            .retain(|k| matches!(k.rule, And | MutableQualifier | SecretQualifier));
        param.kids.push(Cst {
            rule: ParameterDeclaration,
            start: param.start,
            end: param.end,
            kids: vec![decl],
        });
    }
    Ok(())
}
