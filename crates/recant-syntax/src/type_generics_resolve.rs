#![doc = "Alias resolution, type materialization, cap checks, and trait-bound solving helpers."]

use super::{Failure, MAX_MONO_DEPTH, MAX_MONO_INSTANCES, MAX_MONO_NODES, MonoEnv};
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParam, GenericParamKind, NamedKind, TraitBoundSpec, TypeExpr,
    TypeKind, subst_arg,
};
use crate::trait_solve::solve_trait_bound;
use crate::type_generics_subst::BoundTarget;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

impl MonoEnv {
    pub(crate) fn resolve_type_aliases(
        &self,
        unit: usize,
        ty: &TypeExpr,
        depth: usize,
    ) -> Result<TypeExpr, Failure> {
        if depth >= MAX_MONO_DEPTH {
            return Err((
                unit,
                Diagnostic::new(Code::GenericRecursion, Span::default(), "cyclic type alias"),
            ));
        }
        match &ty.kind {
            TypeKind::Named {
                name,
                args,
                explicit_kind,
            } => {
                if args.is_empty() && explicit_kind.is_none() {
                    for &u in &self.units[unit].visible {
                        if let Some(target) = self.units[u].aliases.get(name) {
                            let mut resolved = self.resolve_type_aliases(u, target, depth + 1)?;
                            resolved.secret |= ty.secret;
                            return Ok(resolved);
                        }
                    }
                }
                let args = args
                    .iter()
                    .map(|a| self.resolve_arg_aliases(unit, a, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(TypeExpr {
                    secret: ty.secret,
                    kind: TypeKind::Named {
                        name: name.clone(),
                        args,
                        explicit_kind: *explicit_kind,
                    },
                })
            }
            TypeKind::Array(elem, dim) => Ok(TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Array(
                    Box::new(self.resolve_type_aliases(unit, elem, depth + 1)?),
                    dim.clone(),
                ),
            }),
            TypeKind::Simd(elem, dim) => Ok(TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Simd(
                    Box::new(self.resolve_type_aliases(unit, elem, depth + 1)?),
                    dim.clone(),
                ),
            }),
            TypeKind::Tuple(elems) => {
                let elems = elems
                    .iter()
                    .map(|e| self.resolve_type_aliases(unit, e, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(TypeExpr {
                    secret: ty.secret,
                    kind: TypeKind::Tuple(elems),
                })
            }
            TypeKind::Slice(elem) => Ok(TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Slice(Box::new(self.resolve_type_aliases(
                    unit,
                    elem,
                    depth + 1,
                )?)),
            }),
            _ => Ok(ty.clone()),
        }
    }

    pub(crate) fn resolve_arg_aliases(
        &self,
        unit: usize,
        arg: &GenericArg,
        depth: usize,
    ) -> Result<GenericArg, Failure> {
        match arg {
            GenericArg::Type(t) => Ok(GenericArg::Type(self.resolve_type_aliases(unit, t, depth)?)),
            other => Ok(other.clone()),
        }
    }

    pub(crate) fn structured_type(&self, ty: &TypeExpr) -> TypeExpr {
        match &ty.kind {
            TypeKind::Named {
                name,
                args,
                explicit_kind,
            } if args.is_empty() => {
                if let Some((base, base_args)) = self.concrete_types.get(name) {
                    return TypeExpr {
                        secret: ty.secret,
                        kind: TypeKind::Named {
                            name: base.clone(),
                            args: base_args
                                .iter()
                                .map(|a| match a {
                                    GenericArg::Type(t) => {
                                        GenericArg::Type(self.structured_type(t))
                                    }
                                    other => other.clone(),
                                })
                                .collect(),
                            explicit_kind: *explicit_kind,
                        },
                    };
                }
                ty.clone()
            }
            TypeKind::Named {
                name,
                args,
                explicit_kind,
            } => TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Named {
                    name: name.clone(),
                    args: args
                        .iter()
                        .map(|a| match a {
                            GenericArg::Type(t) => GenericArg::Type(self.structured_type(t)),
                            other => other.clone(),
                        })
                        .collect(),
                    explicit_kind: *explicit_kind,
                },
            },
            TypeKind::Array(elem, dim) => TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Array(Box::new(self.structured_type(elem)), dim.clone()),
            },
            TypeKind::Simd(elem, dim) => TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Simd(Box::new(self.structured_type(elem)), dim.clone()),
            },
            TypeKind::Tuple(elems) => TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Tuple(elems.iter().map(|e| self.structured_type(e)).collect()),
            },
            TypeKind::Slice(elem) => TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Slice(Box::new(self.structured_type(elem))),
            },
            _ => ty.clone(),
        }
    }

    pub(crate) fn materialize_type(
        &mut self,
        unit: usize,
        ty: &TypeExpr,
        span: Span,
        depth: usize,
    ) -> Result<TypeExpr, Failure> {
        let ty = self.resolve_type_aliases(unit, ty, 0)?;
        match &ty.kind {
            TypeKind::Named {
                name,
                args,
                explicit_kind,
            } => {
                if let Some(tpl) = self
                    .type_templates
                    .get(name)
                    .cloned()
                    .filter(|t| self.units[unit].visible.contains(&t.unit))
                {
                    if args.len() != tpl.params.len() {
                        return Err((
                            unit,
                            Diagnostic::new(
                                Code::GenericArity,
                                span,
                                format!(
                                    "type `{}` expects {} generic argument(s), found {}",
                                    crate::imports_span::strip_private_scope(name),
                                    tpl.params.len(),
                                    args.len()
                                ),
                            ),
                        ));
                    }
                    let mut mat_args = Vec::with_capacity(args.len());
                    for (arg, param) in args.iter().zip(&tpl.params) {
                        match (&param.kind, arg) {
                            (GenericParamKind::Type { .. }, GenericArg::Type(t)) => {
                                mat_args.push(GenericArg::Type(self.materialize_type(
                                    unit,
                                    t,
                                    span,
                                    depth + 1,
                                )?));
                            }
                            (
                                GenericParamKind::Const,
                                GenericArg::Const(ConstArgExpr::Value(v)),
                            ) => {
                                mat_args.push(GenericArg::Const(ConstArgExpr::Value(*v)));
                            }
                            _ => {
                                return Err((
                                    unit,
                                    Diagnostic::new(
                                        Code::GenericArity,
                                        span,
                                        format!(
                                            "generic argument mismatch for `{}` parameter `{}`",
                                            crate::imports_span::strip_private_scope(name),
                                            param.name.text
                                        ),
                                    ),
                                ));
                            }
                        }
                    }
                    let concrete = self.instantiate_type(name, mat_args, unit, span, depth)?;
                    return Ok(TypeExpr {
                        secret: ty.secret,
                        kind: TypeKind::Named {
                            name: concrete,
                            args: Vec::new(),
                            explicit_kind: if tpl.is_enum {
                                Some(NamedKind::Enum)
                            } else {
                                *explicit_kind
                            },
                        },
                    });
                }
                if !args.is_empty() && args.iter().any(|a| matches!(a, GenericArg::Type(_))) {
                    return Err((
                        unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            span,
                            format!(
                                "type `{}` does not accept generic type arguments",
                                crate::imports_span::strip_private_scope(name)
                            ),
                        ),
                    ));
                }
                Ok(ty)
            }
            TypeKind::Array(elem, dim) => Ok(TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Array(
                    Box::new(self.materialize_type(unit, elem, span, depth + 1)?),
                    dim.clone(),
                ),
            }),
            TypeKind::Simd(elem, dim) => Ok(TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Simd(
                    Box::new(self.materialize_type(unit, elem, span, depth + 1)?),
                    dim.clone(),
                ),
            }),
            TypeKind::Tuple(elems) => {
                let elems = elems
                    .iter()
                    .map(|e| self.materialize_type(unit, e, span, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(TypeExpr {
                    secret: ty.secret,
                    kind: TypeKind::Tuple(elems),
                })
            }
            TypeKind::Slice(elem) => Ok(TypeExpr {
                secret: ty.secret,
                kind: TypeKind::Slice(Box::new(self.materialize_type(
                    unit,
                    elem,
                    span,
                    depth + 1,
                )?)),
            }),
            _ => Ok(ty),
        }
    }

    pub(crate) fn check_caps(
        &mut self,
        unit: usize,
        span: Span,
        depth: usize,
        node_add: usize,
    ) -> Result<(), Failure> {
        if depth >= MAX_MONO_DEPTH {
            return Err((
                unit,
                Diagnostic::new(
                    Code::GenericRecursion,
                    span,
                    format!("monomorphization depth exceeded MAX_MONO_DEPTH ({MAX_MONO_DEPTH})"),
                ),
            ));
        }
        self.instances += 1;
        self.nodes += node_add;
        if self.instances > MAX_MONO_INSTANCES || self.nodes > MAX_MONO_NODES {
            return Err((
                unit,
                Diagnostic::new(
                    Code::GenericRecursion,
                    span,
                    format!(
                        "monomorphization instance limit exceeded MAX_MONO_INSTANCES ({MAX_MONO_INSTANCES})"
                    ),
                ),
            ));
        }
        Ok(())
    }

    pub(crate) fn choose_emit_unit(
        &self,
        template_unit: usize,
        caller_unit: usize,
        args: &[GenericArg],
        extra_units: &[usize],
    ) -> usize {
        let mut needed = extra_units.to_vec();
        for arg in args {
            if let GenericArg::Type(t) = arg {
                self.collect_type_units(t, &mut needed);
            }
        }
        if needed
            .iter()
            .all(|u| self.units[template_unit].visible.contains(u))
        {
            template_unit
        } else {
            caller_unit
        }
    }

    pub(crate) fn collect_type_units(&self, ty: &TypeExpr, out: &mut Vec<usize>) {
        match &ty.kind {
            TypeKind::Named { name, args, .. } => {
                if let Some(&u) = self.type_units.get(name) {
                    out.push(u);
                }
                for a in args {
                    if let GenericArg::Type(t) = a {
                        self.collect_type_units(t, out);
                    }
                }
            }
            TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => {
                self.collect_type_units(e, out)
            }
            TypeKind::Tuple(es) => {
                for e in es {
                    self.collect_type_units(e, out);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn fresh_name(&mut self, stem: String) -> String {
        if self.taken.insert(stem.clone()) {
            return stem;
        }
        let mut n = 1usize;
        loop {
            let cand = format!("{stem}_{n}");
            if self.taken.insert(cand.clone()) {
                return cand;
            }
            n += 1;
        }
    }

    pub(crate) fn solve_param_bounds(
        &mut self,
        caller_unit: usize,
        params: &[GenericParam],
        tmap: &HashMap<String, TypeExpr>,
        cmap: &HashMap<String, u32>,
        span: Span,
        depth: usize,
    ) -> Result<HashMap<String, Vec<BoundTarget>>, Failure> {
        let mut out: HashMap<String, Vec<BoundTarget>> = HashMap::new();
        let mut active = HashSet::new();
        for p in params {
            if let GenericParamKind::Type { bounds } = &p.kind {
                let Some(concrete_ty) = tmap.get(&p.name.text).cloned() else {
                    return Err((
                        caller_unit,
                        Diagnostic::new(
                            Code::GenericArity,
                            span,
                            format!("unbound generic type parameter `{}`", p.name.text),
                        ),
                    ));
                };
                for b in bounds {
                    let subst_b = TraitBoundSpec {
                        trait_name: b.trait_name.clone(),
                        args: b
                            .args
                            .iter()
                            .map(|a| subst_arg(a, tmap, cmap, None))
                            .collect(),
                        span,
                    };
                    let inst = solve_trait_bound(
                        self,
                        caller_unit,
                        &subst_b,
                        &concrete_ty,
                        depth + 1,
                        &mut active,
                        span,
                    )?;
                    out.entry(p.name.text.clone())
                        .or_default()
                        .push(BoundTarget {
                            trait_name: inst.trait_name,
                            trait_args: inst.trait_args,
                            concrete_ty: inst.concrete_ty,
                            emit_unit: inst.emit_unit,
                        });
                }
            }
        }
        Ok(out)
    }
}
