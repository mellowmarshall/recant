#![doc = "Monomorphic instantiation of generic types, inherent impls, functions, and const fns."]

use super::{Failure, FnTemplate, MonoEnv, clone_cst_into, cst_node_count, push_header_decl};
use crate::const_generics_check::replace;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::mono_parse::parse_generic_params;
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParam, GenericParamKind, TypeExpr, mangle_args,
};
use crate::mono_unify::unify_arg;
use crate::read::{Reader, kids};
use crate::scoped_map::ScopedMap;
use crate::traits_sig::param_sets;
use crate::type_generics_scope::lower_trait_receiver;
use crate::type_generics_subst::{SubstCtx, rewrite_node, rewrite_proc};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

impl MonoEnv {
    pub(crate) fn instantiate_type(
        &mut self,
        name: &str,
        args: Vec<GenericArg>,
        caller_unit: usize,
        span: Span,
        depth: usize,
    ) -> Result<String, Failure> {
        let key = (name.to_owned(), args.clone());
        if let Some(found) = self.type_instances.get(&key) {
            return Ok(found.clone());
        }
        if self.active_types.contains(name) {
            return Err((
                caller_unit,
                Diagnostic::new(
                    Code::GenericRecursion,
                    span,
                    format!(
                        "cyclic generic type definition `{}`",
                        crate::imports_span::strip_private_scope(name)
                    ),
                ),
            ));
        }
        let tpl = self.type_templates[name].clone();
        self.check_caps(caller_unit, span, depth, cst_node_count(&tpl.tree))?;
        let (tmap, cmap) = bind_params(&tpl.params, &args);
        let param_bounds =
            self.solve_param_bounds(caller_unit, &tpl.params, &tmap, &cmap, span, depth)?;
        let extra_units: Vec<usize> = param_bounds
            .values()
            .flatten()
            .map(|b| b.emit_unit)
            .collect();
        let emit_unit = self.choose_emit_unit(tpl.unit, caller_unit, &args, &extra_units);
        let concrete = self.fresh_name(format!("{name}__gen_{}", mangle_args(&args)));
        self.active_types.insert(name.to_owned());
        let span_override = (emit_unit != tpl.unit).then_some(span);
        let mut def = if emit_unit == tpl.unit {
            tpl.tree.clone()
        } else {
            let src = self.units[tpl.unit].tokens.clone();
            clone_cst_into(
                &tpl.tree,
                &src,
                &mut self.units[emit_unit].tokens,
                span_override,
            )
        };
        def.kids.retain(|k| k.rule != ConstParameters);
        let id = def
            .kids
            .iter_mut()
            .find(|k| k.rule == Identifier)
            .expect("type name");
        replace(
            id,
            &mut self.units[emit_unit].tokens,
            concrete.clone(),
            None,
        );
        let ctx = SubstCtx {
            type_map: tmap,
            const_map: cmap,
            self_ty: Some(TypeExpr::named(concrete.clone(), Vec::new())),
            trait_ctx: None,
            param_bounds,
            owner_rename: Some((name.to_owned(), concrete.clone())),
        };
        let mut scope = ScopedMap::new();
        let res = rewrite_node(self, emit_unit, &mut def, &ctx, &mut scope, depth + 1);
        self.active_types.remove(name);
        res?;
        let wrapper = Cst {
            rule: Declaration,
            start: def.start,
            end: def.end,
            kids: vec![def],
        };
        push_header_decl(&mut self.units[emit_unit].tree, wrapper);
        self.type_instances.insert(key, concrete.clone());
        self.concrete_types
            .insert(concrete.clone(), (name.to_owned(), args.clone()));
        self.type_units.insert(concrete.clone(), emit_unit);
        if tpl.is_enum {
            self.enum_types.insert(concrete.clone());
        }
        self.instantiate_inherent_impls(name, &concrete, &args, caller_unit, span, depth + 1)?;
        Ok(concrete)
    }

    pub(crate) fn instantiate_inherent_impls(
        &mut self,
        base_name: &str,
        concrete: &str,
        args: &[GenericArg],
        caller_unit: usize,
        span: Span,
        depth: usize,
    ) -> Result<(), Failure> {
        let Some(impls) = self.inherent_impls.get(base_name).cloned() else {
            return Ok(());
        };
        for (idx, tpl) in impls.into_iter().enumerate() {
            if tpl.target_args.len() != args.len() {
                continue;
            }
            let (tvars, cvars) = param_sets(&tpl.params);
            let mut tmap = HashMap::new();
            let mut cmap = HashMap::new();
            let ok = tpl
                .target_args
                .iter()
                .zip(args)
                .all(|(p, a)| unify_arg(p, a, &tvars, &cvars, &mut tmap, &mut cmap));
            if !ok {
                continue;
            }
            let all_bound = tpl.params.iter().all(|p| match p.kind {
                GenericParamKind::Type { .. } => tmap.contains_key(&p.name.text),
                GenericParamKind::Const => cmap.contains_key(&p.name.text),
            });
            if !all_bound {
                continue;
            }
            let has_bounds = tpl.params.iter().any(|p| match &p.kind {
                GenericParamKind::Type { bounds } => !bounds.is_empty(),
                GenericParamKind::Const => false,
            });
            let param_bounds = match self.solve_param_bounds(
                caller_unit,
                &tpl.params,
                &tmap,
                &cmap,
                span,
                depth,
            ) {
                Ok(b) => b,
                Err((_, d)) if has_bounds && d.code == Code::GenericBound => continue,
                Err(e) => return Err(e),
            };
            let inst_key = (base_name.to_owned(), idx, args.to_vec());
            if !self.inherent_instances.insert(inst_key) {
                continue;
            }
            let extra_units: Vec<usize> = param_bounds
                .values()
                .flatten()
                .map(|b| b.emit_unit)
                .collect();
            let emit_unit = self.choose_emit_unit(tpl.unit, caller_unit, args, &extra_units);
            let span_override = (emit_unit != tpl.unit).then_some(span);
            let mut block = if emit_unit == tpl.unit {
                tpl.tree.clone()
            } else {
                let src = self.units[tpl.unit].tokens.clone();
                clone_cst_into(
                    &tpl.tree,
                    &src,
                    &mut self.units[emit_unit].tokens,
                    span_override,
                )
            };
            block
                .kids
                .retain(|k| !matches!(k.rule, ConstParameters | TypeConstArguments));
            let id = block
                .kids
                .iter_mut()
                .find(|k| k.rule == Identifier)
                .expect("impl owner");
            replace(
                id,
                &mut self.units[emit_unit].tokens,
                concrete.to_owned(),
                None,
            );
            let ctx = SubstCtx {
                type_map: tmap,
                const_map: cmap,
                self_ty: Some(TypeExpr::named(concrete.to_owned(), Vec::new())),
                trait_ctx: None,
                param_bounds,
                owner_rename: Some((base_name.to_owned(), concrete.to_owned())),
            };
            let is_enum = self.enum_types.contains(concrete);
            let mut kept_kids = Vec::with_capacity(block.kids.len());
            for mut item in std::mem::take(&mut block.kids) {
                if matches!(item.rule, Procedure | ConstDeclaration | ConstFunction)
                    && let Some(mid) = kids(&item, Identifier).first()
                    && let Ok(mname) = Reader::new(&self.units[emit_unit].tokens).name(mid)
                {
                    self.inherent_methods
                        .insert((concrete.to_owned(), mname.text.clone()), true);
                    if matches!(item.rule, Procedure | ConstFunction)
                        && crate::const_generics_check::has_type_params(&item)
                    {
                        let inner_params = parse_generic_params(
                            &item,
                            &self.units[emit_unit].tokens,
                            &self.units[emit_unit].layout,
                            &HashSet::new(),
                            &HashSet::new(),
                        )
                        .map_err(|d| (emit_unit, d))?;
                        let full = format!("{concrete}::{}", mname.text);
                        if item.rule == Procedure {
                            lower_trait_receiver(
                                &mut item,
                                &mut self.units[emit_unit].tokens,
                                &TypeExpr::named(concrete.to_owned(), Vec::new()),
                                is_enum,
                            )
                            .map_err(|d| (emit_unit, d))?;
                            self.fn_templates.insert(
                                full,
                                FnTemplate {
                                    unit: emit_unit,
                                    tree: item,
                                    params: inner_params,
                                    outer_ctx: ctx.clone(),
                                },
                            );
                        } else {
                            self.const_fn_templates.insert(
                                full,
                                FnTemplate {
                                    unit: emit_unit,
                                    tree: item,
                                    params: inner_params,
                                    outer_ctx: ctx.clone(),
                                },
                            );
                        }
                        continue;
                    }
                }
                kept_kids.push(item);
            }
            block.kids = kept_kids;
            let mut scope = crate::type_generics_scope::global_scope(self, emit_unit)?;
            rewrite_node(self, emit_unit, &mut block, &ctx, &mut scope, depth + 1)?;
            self.units[emit_unit].tree.kids.push(block);
        }
        Ok(())
    }

    pub(crate) fn instantiate_fn(
        &mut self,
        name: &str,
        args: Vec<GenericArg>,
        caller_unit: usize,
        span: Span,
        depth: usize,
    ) -> Result<String, Failure> {
        let key = (name.to_owned(), args.clone());
        if let Some(found) = self.fn_instances.get(&key) {
            return Ok(found.clone());
        }
        let tpl = self.fn_templates[name].clone();
        self.check_caps(caller_unit, span, depth, cst_node_count(&tpl.tree))?;
        let (tmap, cmap) = bind_params(&tpl.params, &args);
        let param_bounds =
            self.solve_param_bounds(caller_unit, &tpl.params, &tmap, &cmap, span, depth)?;
        let extra_units: Vec<usize> = param_bounds
            .values()
            .flatten()
            .map(|b| b.emit_unit)
            .collect();
        let emit_unit = self.choose_emit_unit(tpl.unit, caller_unit, &args, &extra_units);
        let concrete = self.fresh_name(format!("{name}__gen_{}", mangle_args(&args)));
        self.fn_instances.insert(key, concrete.clone());
        let span_override = (emit_unit != tpl.unit).then_some(span);
        let mut proc = if emit_unit == tpl.unit {
            tpl.tree.clone()
        } else {
            let src = self.units[tpl.unit].tokens.clone();
            clone_cst_into(
                &tpl.tree,
                &src,
                &mut self.units[emit_unit].tokens,
                span_override,
            )
        };
        proc.kids.retain(|k| k.rule != ConstParameters);
        let id = proc
            .kids
            .iter_mut()
            .find(|k| k.rule == Identifier)
            .expect("proc name");
        replace(
            id,
            &mut self.units[emit_unit].tokens,
            concrete.clone(),
            None,
        );
        let mut ctx = tpl.outer_ctx.clone();
        ctx.type_map.extend(tmap);
        ctx.const_map.extend(cmap);
        ctx.param_bounds.extend(param_bounds);
        let mut scope = crate::type_generics_scope::global_scope(self, emit_unit)?;
        rewrite_proc(self, emit_unit, &mut proc, &ctx, &mut scope, depth + 1)?;
        self.units[emit_unit].tree.kids.push(proc);
        Ok(concrete)
    }

    pub(crate) fn instantiate_const_fn(
        &mut self,
        name: &str,
        args: Vec<GenericArg>,
        caller_unit: usize,
        span: Span,
        depth: usize,
    ) -> Result<String, Failure> {
        let key = (name.to_owned(), args.clone());
        if let Some(found) = self.const_fn_instances.get(&key) {
            return Ok(found.clone());
        }
        let tpl = self.const_fn_templates[name].clone();
        self.check_caps(caller_unit, span, depth, cst_node_count(&tpl.tree))?;
        let (tmap, cmap) = bind_params(&tpl.params, &args);
        let param_bounds =
            self.solve_param_bounds(caller_unit, &tpl.params, &tmap, &cmap, span, depth)?;
        let extra_units: Vec<usize> = param_bounds
            .values()
            .flatten()
            .map(|b| b.emit_unit)
            .collect();
        let emit_unit = self.choose_emit_unit(tpl.unit, caller_unit, &args, &extra_units);
        let concrete = self.fresh_name(format!("{name}__gen_{}", mangle_args(&args)));
        self.const_fn_instances.insert(key, concrete.clone());
        let span_override = (emit_unit != tpl.unit).then_some(span);
        let mut func = if emit_unit == tpl.unit {
            tpl.tree.clone()
        } else {
            let src = self.units[tpl.unit].tokens.clone();
            clone_cst_into(
                &tpl.tree,
                &src,
                &mut self.units[emit_unit].tokens,
                span_override,
            )
        };
        func.kids.retain(|k| k.rule != ConstParameters);
        let id = func
            .kids
            .iter_mut()
            .find(|k| k.rule == Identifier)
            .expect("const fn name");
        replace(
            id,
            &mut self.units[emit_unit].tokens,
            concrete.clone(),
            None,
        );
        let mut ctx = tpl.outer_ctx.clone();
        ctx.type_map.extend(tmap);
        ctx.const_map.extend(cmap);
        ctx.param_bounds.extend(param_bounds);
        let mut scope = ScopedMap::new();
        rewrite_node(self, emit_unit, &mut func, &ctx, &mut scope, depth + 1)?;
        let decl = Cst {
            rule: Declaration,
            start: func.start,
            end: func.end,
            kids: vec![func],
        };
        push_header_decl(&mut self.units[emit_unit].tree, decl);
        Ok(concrete)
    }
}

fn bind_params(
    params: &[GenericParam],
    args: &[GenericArg],
) -> (HashMap<String, TypeExpr>, HashMap<String, u32>) {
    let mut tmap = HashMap::new();
    let mut cmap = HashMap::new();
    for (p, a) in params.iter().zip(args) {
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
    (tmap, cmap)
}
