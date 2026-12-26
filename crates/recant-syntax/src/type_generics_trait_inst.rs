#![doc = "Monomorphic instantiation and item lowering for `impl Trait for Type` blocks."]

use super::{
    Failure, InstantiatedTraitImpl, MonoEnv, clone_cst_into, cst_node_count, push_header_decl,
};
use crate::const_generics_check::replace;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::mono_build::build_modern_type;
use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParamKind, TraitBoundSpec, TypeExpr, TypeKind, display_type,
    mangle_trait_item, subst_arg, subst_type,
};
use crate::read::{Reader, kids};
use crate::trait_solve::solve_trait_bound;
use crate::traits::TraitDef;
use crate::type_generics_scope::lower_trait_receiver;
use crate::type_generics_subst::{BoundTarget, SubstCtx, TraitCtx, rewrite_node, rewrite_proc};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

impl MonoEnv {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn instantiate_trait_impl(
        &mut self,
        impl_idx: usize,
        tmap: &HashMap<String, TypeExpr>,
        cmap: &HashMap<String, u32>,
        nested_bounds: Vec<(String, InstantiatedTraitImpl)>,
        caller_unit: usize,
        span: Span,
        depth: usize,
    ) -> Result<InstantiatedTraitImpl, Failure> {
        let impl_def = self.trait_impls[impl_idx].clone();
        let concrete_args: Vec<GenericArg> = impl_def
            .params
            .iter()
            .map(|p| match p.kind {
                GenericParamKind::Type { .. } => GenericArg::Type(tmap[&p.name.text].clone()),
                GenericParamKind::Const => {
                    GenericArg::Const(ConstArgExpr::Value(cmap[&p.name.text]))
                }
            })
            .collect();
        let cache_key = (impl_idx, concrete_args.clone());
        if let Some(found) = self.trait_impl_instances.get(&cache_key) {
            return Ok(found.clone());
        }
        self.check_caps(caller_unit, span, depth, cst_node_count(&impl_def.block))?;
        let target_subst = subst_type(&impl_def.target, tmap, cmap, None);
        let concrete_ty = self.materialize_type(caller_unit, &target_subst, span, depth + 1)?;
        let trait_args: Vec<GenericArg> = impl_def
            .trait_args
            .iter()
            .map(|a| {
                let sa = subst_arg(a, tmap, cmap, None);
                match sa {
                    GenericArg::Type(t) => self
                        .materialize_type(caller_unit, &t, span, depth + 1)
                        .map(GenericArg::Type),
                    other => Ok(other),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let trait_def = self.traits[&impl_def.trait_name.text].clone();
        let mut extra_units: Vec<usize> = nested_bounds.iter().map(|(_, b)| b.emit_unit).collect();
        extra_units.push(trait_def.unit);
        self.collect_type_units(&concrete_ty, &mut extra_units);
        let emit_unit =
            self.choose_emit_unit(impl_def.unit, caller_unit, &concrete_args, &extra_units);
        let inst = InstantiatedTraitImpl {
            trait_name: trait_def.name.text.clone(),
            trait_args: trait_args.clone(),
            concrete_ty: concrete_ty.clone(),
            emit_unit,
        };
        self.trait_impl_instances.insert(cache_key, inst.clone());
        let mut param_bounds: HashMap<String, Vec<BoundTarget>> = HashMap::new();
        for (pname, b) in nested_bounds {
            param_bounds.entry(pname).or_default().push(BoundTarget {
                trait_name: b.trait_name,
                trait_args: b.trait_args,
                concrete_ty: b.concrete_ty,
                emit_unit: b.emit_unit,
            });
        }
        let mut trait_tmap = HashMap::new();
        let mut trait_cmap = HashMap::new();
        for (tp, arg) in trait_def.params.iter().zip(&trait_args) {
            match (&tp.kind, arg) {
                (GenericParamKind::Type { .. }, GenericArg::Type(t)) => {
                    trait_tmap.insert(tp.name.text.clone(), t.clone());
                }
                (GenericParamKind::Const, GenericArg::Const(ConstArgExpr::Value(v))) => {
                    trait_cmap.insert(tp.name.text.clone(), *v);
                }
                _ => {}
            }
        }
        let trait_ctx = TraitCtx {
            trait_name: trait_def.name.text.clone(),
            trait_args,
            concrete_ty: concrete_ty.clone(),
        };
        let impl_ctx = SubstCtx {
            type_map: tmap.clone(),
            const_map: cmap.clone(),
            self_ty: Some(concrete_ty.clone()),
            trait_ctx: Some(trait_ctx.clone()),
            param_bounds,
            owner_rename: None,
        };
        let default_ctx = SubstCtx {
            type_map: trait_tmap,
            const_map: trait_cmap,
            self_ty: Some(concrete_ty),
            trait_ctx: Some(trait_ctx),
            param_bounds: HashMap::new(),
            owner_rename: None,
        };
        let span_override = (emit_unit != impl_def.unit).then_some(span);
        let block = if emit_unit == impl_def.unit {
            impl_def.block.clone()
        } else {
            let src = self.units[impl_def.unit].tokens.clone();
            clone_cst_into(
                &impl_def.block,
                &src,
                &mut self.units[emit_unit].tokens,
                span_override,
            )
        };
        let mut implemented = HashSet::new();
        for item in block.kids {
            if matches!(item.rule, ConstDeclaration | Procedure | ConstFunction) {
                let mname = Reader::new(&self.units[emit_unit].tokens)
                    .name(kids(&item, Identifier)[0])
                    .map_err(|d| (emit_unit, d))?
                    .text;
                implemented.insert(mname.clone());
                self.emit_trait_item(emit_unit, item, &mname, &trait_def, &impl_ctx, span, depth)?;
            }
        }
        self.emit_default_items(
            emit_unit,
            &trait_def,
            &implemented,
            &default_ctx,
            span,
            depth,
        )?;
        Ok(inst)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_default_items(
        &mut self,
        emit_unit: usize,
        trait_def: &TraitDef,
        implemented: &HashSet<String>,
        ctx: &SubstCtx,
        span: Span,
        depth: usize,
    ) -> Result<(), Failure> {
        for c in &trait_def.consts {
            if !implemented.contains(&c.name.text) && c.has_default {
                let mut item = self.clone_trait_item(trait_def.unit, emit_unit, &c.cst, span);
                item.rule = ConstDeclaration;
                self.emit_trait_item(emit_unit, item, &c.name.text, trait_def, ctx, span, depth)?;
            }
        }
        for m in &trait_def.methods {
            if !implemented.contains(&m.name.text) && m.default_body.is_some() {
                let mut item = self.clone_trait_item(trait_def.unit, emit_unit, &m.cst, span);
                item.rule = Procedure;
                self.emit_trait_item(emit_unit, item, &m.name.text, trait_def, ctx, span, depth)?;
            }
        }
        for f in &trait_def.const_fns {
            if !implemented.contains(&f.name.text) && f.default_body.is_some() {
                let mut item = self.clone_trait_item(trait_def.unit, emit_unit, &f.cst, span);
                item.rule = ConstFunction;
                self.emit_trait_item(emit_unit, item, &f.name.text, trait_def, ctx, span, depth)?;
            }
        }
        Ok(())
    }

    fn clone_trait_item(
        &mut self,
        src_unit: usize,
        dst_unit: usize,
        node: &Cst,
        span: Span,
    ) -> Cst {
        let src = self.units[src_unit].tokens.clone();
        clone_cst_into(
            node,
            &src,
            &mut self.units[dst_unit].tokens,
            (src_unit != dst_unit).then_some(span),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_trait_item(
        &mut self,
        unit: usize,
        mut item: Cst,
        member: &str,
        trait_def: &TraitDef,
        ctx: &SubstCtx,
        span: Span,
        depth: usize,
    ) -> Result<(), Failure> {
        let tc = ctx.trait_ctx.as_ref().expect("trait context");
        let lowered_name =
            mangle_trait_item(&tc.concrete_ty, &tc.trait_name, &tc.trait_args, member);
        let id = item
            .kids
            .iter_mut()
            .find(|k| k.rule == Identifier)
            .expect("item name");
        replace(id, &mut self.units[unit].tokens, lowered_name.clone(), None);
        let mut scope = crate::type_generics_scope::global_scope(self, unit)?;
        match item.rule {
            ConstDeclaration => {
                if kids(&item, ModernType).is_empty()
                    && let Some(csig) = trait_def.assoc_const(member)
                    && let Some(ty) = &csig.ty
                {
                    let cty = subst_type(ty, &ctx.type_map, &ctx.const_map, ctx.self_ty.as_ref());
                    let node = build_modern_type(&cty, &mut self.units[unit].tokens, span);
                    item.kids.insert(1, node);
                }
                rewrite_node(self, unit, &mut item, ctx, &mut scope, depth + 1)?;
                let decl = Cst {
                    rule: Declaration,
                    start: item.start,
                    end: item.end,
                    kids: vec![item],
                };
                push_header_decl(&mut self.units[unit].tree, decl);
            }
            Procedure => {
                if let Some(msig) = trait_def.method(member) {
                    let has_needs = kids(&item, EffectClause)
                        .iter()
                        .any(|e| e.kids.first().is_some_and(|k| k.rule == NeedsClause));
                    let has_fails = kids(&item, EffectClause)
                        .iter()
                        .any(|e| e.kids.first().is_some_and(|k| k.rule == FailsClause));
                    if !has_needs && let Some(nc) = &msig.effects.needs_cst {
                        let cloned = self.clone_trait_item(trait_def.unit, unit, nc, span);
                        item.kids.push(cloned);
                    }
                    if !has_fails && let Some(fc) = &msig.effects.fails_cst {
                        let cloned = self.clone_trait_item(trait_def.unit, unit, fc, span);
                        item.kids.push(cloned);
                    }
                }
                let is_enum = matches!(&tc.concrete_ty.kind, TypeKind::Named { name, .. } if self.enum_types.contains(name));
                lower_trait_receiver(
                    &mut item,
                    &mut self.units[unit].tokens,
                    &tc.concrete_ty,
                    is_enum,
                )
                .map_err(|d| (unit, d))?;
                if crate::const_generics_check::has_type_params(&item) {
                    let inner_params = crate::mono_parse::parse_generic_params(
                        &item,
                        &self.units[unit].tokens,
                        &self.units[unit].layout,
                        &HashSet::new(),
                        &HashSet::new(),
                    )
                    .map_err(|d| (unit, d))?;
                    self.fn_templates.insert(
                        lowered_name,
                        super::FnTemplate {
                            unit,
                            tree: item,
                            params: inner_params,
                            outer_ctx: ctx.clone(),
                        },
                    );
                } else {
                    rewrite_proc(self, unit, &mut item, ctx, &mut scope, depth + 1)?;
                    self.units[unit].tree.kids.push(item);
                }
            }
            ConstFunction => {
                if let Some(list) = item
                    .kids
                    .iter_mut()
                    .find(|k| k.rule == ConstFunctionParameters)
                {
                    for p in list
                        .kids
                        .iter_mut()
                        .filter(|k| k.rule == ConstFunctionParameter)
                    {
                        if let Some(r) =
                            p.kids.iter_mut().find(|k| k.rule == ConstReceiverParameter)
                        {
                            let rspan = Reader::new(&self.units[unit].tokens).span(r);
                            let ty_node = build_modern_type(
                                &tc.concrete_ty,
                                &mut self.units[unit].tokens,
                                rspan,
                            );
                            r.kids.push(ty_node);
                        }
                    }
                }
                if crate::const_generics_check::has_type_params(&item) {
                    let inner_params = crate::mono_parse::parse_generic_params(
                        &item,
                        &self.units[unit].tokens,
                        &self.units[unit].layout,
                        &HashSet::new(),
                        &HashSet::new(),
                    )
                    .map_err(|d| (unit, d))?;
                    self.const_fn_templates.insert(
                        lowered_name,
                        super::FnTemplate {
                            unit,
                            tree: item,
                            params: inner_params,
                            outer_ctx: ctx.clone(),
                        },
                    );
                } else {
                    rewrite_node(self, unit, &mut item, ctx, &mut scope, depth + 1)?;
                    let decl = Cst {
                        rule: Declaration,
                        start: item.start,
                        end: item.end,
                        kids: vec![item],
                    };
                    push_header_decl(&mut self.units[unit].tree, decl);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn concrete_trait_const(
        &mut self,
        unit: usize,
        ty: &TypeExpr,
        member: &str,
        span: Span,
        depth: usize,
    ) -> Result<Option<String>, Failure> {
        self.concrete_trait_member(unit, ty, member, span, depth, false)
    }

    pub(crate) fn concrete_trait_const_fn(
        &mut self,
        unit: usize,
        ty: &TypeExpr,
        member: &str,
        span: Span,
        depth: usize,
    ) -> Result<Option<String>, Failure> {
        self.concrete_trait_member(unit, ty, member, span, depth, true)
    }

    fn concrete_trait_member(
        &mut self,
        unit: usize,
        ty: &TypeExpr,
        member: &str,
        span: Span,
        depth: usize,
        is_fn: bool,
    ) -> Result<Option<String>, Failure> {
        let resolved = self.resolve_type_aliases(unit, ty, 0)?;
        let structured = self.structured_type(&resolved);
        let mut hits: Vec<(String, Vec<GenericArg>, usize)> = Vec::new();
        let mut priv_hit: Option<String> = None;
        let traits: Vec<TraitDef> = self.traits.values().cloned().collect();
        for tr in traits {
            let has_item = if is_fn {
                tr.const_fn(member).is_some()
            } else {
                tr.assoc_const(member).is_some()
            };
            if !self.units[unit].visible.contains(&tr.unit) || !has_item || !tr.params.is_empty() {
                continue;
            }
            if !self.trait_visible(unit, &tr) {
                let bound = TraitBoundSpec {
                    trait_name: tr.name.text.clone(),
                    args: Vec::new(),
                    span,
                };
                let mut active = HashSet::new();
                if solve_trait_bound(
                    self,
                    tr.unit,
                    &bound,
                    &structured,
                    depth + 1,
                    &mut active,
                    span,
                )
                .is_ok()
                {
                    priv_hit.get_or_insert_with(|| {
                        crate::imports_span::strip_private_scope(&tr.name.text)
                    });
                }
                continue;
            }
            let bound = TraitBoundSpec {
                trait_name: tr.name.text.clone(),
                args: Vec::new(),
                span,
            };
            let mut active = HashSet::new();
            if let Ok(inst) = solve_trait_bound(
                self,
                unit,
                &bound,
                &structured,
                depth + 1,
                &mut active,
                span,
            ) {
                hits.push((inst.trait_name, inst.trait_args, inst.emit_unit));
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
                            format!(
                                "cannot access associated item `{member}` from private trait `{tr_shown}`"
                            ),
                        ),
                    ));
                }
                Ok(None)
            }
            [(tname, targs, _)] => Ok(Some(mangle_trait_item(&resolved, tname, targs, member))),
            _ => Err((
                unit,
                Diagnostic::new(
                    Code::GenericArity,
                    span,
                    format!(
                        "ambiguous trait associated item `{}::{member}`",
                        display_type(&structured)
                    ),
                ),
            )),
        }
    }
}
