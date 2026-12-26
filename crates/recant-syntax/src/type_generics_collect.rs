#![doc = "Collection of generic type, impl, procedure, and const fn templates."]

use super::{Failure, FnTemplate, InherentImplTemplate, MonoEnv, TypeTemplate};
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::lexer::Token;
use crate::mono_parse::{parse_generic_params, parse_raw_args};
use crate::mono_types::{GenericArg, GenericParam, GenericParamKind, TypeExpr, TypeKind};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::trait_solve::check_bound_known;
use crate::traits_sig::param_sets;
use crate::type_generics_subst::SubstCtx;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

impl MonoEnv {
    pub(super) fn collect_generic_items(&mut self) -> Result<(), Failure> {
        let mut trait_targeted: HashSet<String> = HashSet::new();
        for ti in &self.trait_impls {
            collect_named_targets(&ti.target, &mut trait_targeted);
        }
        loop {
            let before = trait_targeted.len();
            for u in &self.units {
                for decl in header_kids(&u.tree, Declaration) {
                    let Some(node) = decl.kids.first() else {
                        continue;
                    };
                    if matches!(node.rule, StructDefinition | EnumDefinition)
                        && !kids(node, ConstParameters).is_empty()
                        && cst_mentions_any(node, &u.tokens, &trait_targeted)
                        && let Some(id) = kids(node, Identifier).first()
                        && let Ok(n) = Reader::new(&u.tokens).name(id)
                    {
                        trait_targeted.insert(n.text);
                    }
                }
            }
            if trait_targeted.len() == before {
                break;
            }
        }
        for unit in 0..self.units.len() {
            let decls: Vec<Cst> = header_kids(&self.units[unit].tree, Declaration)
                .into_iter()
                .filter_map(|d| d.kids.first().cloned())
                .collect();
            let mut stripped_types = HashSet::new();
            let mut stripped_const_fns = HashSet::new();
            for node in decls {
                match node.rule {
                    StructDefinition | EnumDefinition => {
                        let params = parse_generic_params(
                            &node,
                            &self.units[unit].tokens,
                            &self.units[unit].layout,
                            &HashSet::new(),
                            &HashSet::new(),
                        )
                        .map_err(|d| (unit, d))?;
                        if params.is_empty() {
                            continue;
                        }
                        let name = Reader::new(&self.units[unit].tokens)
                            .name(kids(&node, Identifier)[0])
                            .map_err(|d| (unit, d))?;
                        let has_tp = params
                            .iter()
                            .any(|p| matches!(p.kind, GenericParamKind::Type { .. }));
                        if !has_tp && !trait_targeted.contains(&name.text) {
                            continue;
                        }
                        self.validate_generic_params(unit, &params)?;
                        if self.type_templates.contains_key(&name.text) {
                            return Err((
                                unit,
                                Diagnostic::new(
                                    Code::Duplicate,
                                    name.span,
                                    format!("type `{}` is declared twice", name.text),
                                ),
                            ));
                        }
                        self.type_templates.insert(
                            name.text.clone(),
                            TypeTemplate {
                                unit,
                                tree: node.clone(),
                                params,
                                is_enum: node.rule == EnumDefinition,
                            },
                        );
                        stripped_types.insert(name.text);
                    }
                    ConstFunction => {
                        let params = parse_generic_params(
                            &node,
                            &self.units[unit].tokens,
                            &self.units[unit].layout,
                            &HashSet::new(),
                            &HashSet::new(),
                        )
                        .map_err(|d| (unit, d))?;
                        let has_tp = params
                            .iter()
                            .any(|p| matches!(p.kind, GenericParamKind::Type { .. }));
                        let uses_target = !params.is_empty()
                            && cst_mentions_any(&node, &self.units[unit].tokens, &trait_targeted);
                        if !has_tp && !uses_target {
                            continue;
                        }
                        self.validate_generic_params(unit, &params)?;
                        let name = Reader::new(&self.units[unit].tokens)
                            .name(kids(&node, Identifier)[0])
                            .map_err(|d| (unit, d))?;
                        self.const_fn_templates.insert(
                            name.text.clone(),
                            FnTemplate {
                                unit,
                                tree: node,
                                params,
                                outer_ctx: SubstCtx::empty(),
                            },
                        );
                        stripped_const_fns.insert(name.text);
                    }
                    _ => {}
                }
            }
            let u = &mut self.units[unit];
            strip_header_decls(&mut u.tree, &u.tokens, &stripped_types, &stripped_const_fns);
        }
        self.collect_unit_items(&trait_targeted)
    }

    fn collect_unit_items(&mut self, trait_targeted: &HashSet<String>) -> Result<(), Failure> {
        for unit in 0..self.units.len() {
            let nodes = std::mem::take(&mut self.units[unit].tree.kids);
            for node in nodes {
                if node.rule == Procedure {
                    let params = parse_generic_params(
                        &node,
                        &self.units[unit].tokens,
                        &self.units[unit].layout,
                        &HashSet::new(),
                        &HashSet::new(),
                    )
                    .map_err(|d| (unit, d))?;
                    let has_tp = params
                        .iter()
                        .any(|p| matches!(p.kind, GenericParamKind::Type { .. }));
                    let uses_target = !params.is_empty()
                        && cst_mentions_any(&node, &self.units[unit].tokens, trait_targeted);
                    if has_tp || uses_target {
                        self.validate_generic_params(unit, &params)?;
                        let (_, cset) = param_sets(&params);
                        crate::const_generics_check::check_proc_const_params(
                            &node,
                            &self.units[unit].tokens,
                            &cset,
                        )
                        .map_err(|d| (unit, d))?;
                        let name = Reader::new(&self.units[unit].tokens)
                            .name(kids(&node, Identifier)[0])
                            .map_err(|d| (unit, d))?;
                        if name.text == "main" {
                            return Err((
                                unit,
                                Diagnostic::new(
                                    Code::GenericArity,
                                    name.span,
                                    "`main` cannot have generic type parameters",
                                ),
                            ));
                        }
                        if self.fn_templates.contains_key(&name.text) {
                            return Err((
                                unit,
                                Diagnostic::new(
                                    Code::Duplicate,
                                    name.span,
                                    format!("procedure `{}` is declared twice", name.text),
                                ),
                            ));
                        }
                        self.fn_templates.insert(
                            name.text,
                            FnTemplate {
                                unit,
                                tree: node,
                                params,
                                outer_ctx: SubstCtx::empty(),
                            },
                        );
                        continue;
                    }
                } else if node.rule == ImplBlock {
                    let Some(owner_id) = kids(&node, Identifier).first().copied() else {
                        return Err((
                            unit,
                            Diagnostic::new(
                                Code::UnknownStruct,
                                Reader::new(&self.units[unit].tokens).span(&node),
                                "impl requires a struct or enum name",
                            ),
                        ));
                    };
                    let owner = Reader::new(&self.units[unit].tokens)
                        .name(owner_id)
                        .map_err(|d| (unit, d))?;
                    let params = parse_generic_params(
                        &node,
                        &self.units[unit].tokens,
                        &self.units[unit].layout,
                        &HashSet::new(),
                        &HashSet::new(),
                    )
                    .map_err(|d| (unit, d))?;
                    let has_tp = params
                        .iter()
                        .any(|p| matches!(p.kind, GenericParamKind::Type { .. }));
                    if has_tp || self.type_templates.contains_key(&owner.text) {
                        self.validate_generic_params(unit, &params)?;
                        let (tset, cset) = param_sets(&params);
                        for item in kids(&node, Procedure) {
                            crate::const_generics_check::check_proc_const_params(
                                item,
                                &self.units[unit].tokens,
                                &cset,
                            )
                            .map_err(|d| (unit, d))?;
                        }
                        let ta_kids = kids(&node, TypeConstArguments);
                        let target_args = if let Some(ta) = ta_kids.first() {
                            parse_raw_args(
                                ta,
                                &self.units[unit].tokens,
                                &self.units[unit].layout,
                                &tset,
                                &cset,
                            )
                            .map_err(|d| (unit, d))?
                        } else {
                            Vec::new()
                        };
                        check_constrained_impl_params(unit, &params, &target_args)?;
                        self.inherent_impls.entry(owner.text).or_default().push(
                            InherentImplTemplate {
                                unit,
                                tree: node,
                                params,
                                target_args,
                            },
                        );
                        continue;
                    }
                    for item in &node.kids {
                        if matches!(item.rule, Procedure | ConstDeclaration | ConstFunction)
                            && let Some(id) = kids(item, Identifier).first()
                            && let Ok(mname) = Reader::new(&self.units[unit].tokens).name(id)
                        {
                            self.inherent_methods
                                .insert((owner.text.clone(), mname.text), true);
                        }
                    }
                }
                self.units[unit].tree.kids.push(node);
            }
        }
        Ok(())
    }

    fn validate_generic_params(&self, unit: usize, params: &[GenericParam]) -> Result<(), Failure> {
        let mut seen = HashSet::new();
        for p in params {
            if !seen.insert(&p.name.text) {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::Duplicate,
                        p.name.span,
                        format!("generic parameter `{}` is declared twice", p.name.text),
                    ),
                ));
            }
            if let GenericParamKind::Type { bounds } = &p.kind {
                for b in bounds {
                    check_bound_known(self, unit, b)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn instantiate_concrete_trait_impls(&mut self) -> Result<(), Failure> {
        let count = self.trait_impls.len();
        for idx in 0..count {
            if !self.trait_impls[idx].params.is_empty() {
                continue;
            }
            let unit = self.trait_impls[idx].unit;
            let span = self.trait_impls[idx].span;
            self.instantiate_trait_impl(
                idx,
                &HashMap::new(),
                &HashMap::new(),
                Vec::new(),
                unit,
                span,
                0,
            )?;
        }
        Ok(())
    }
}

fn cst_mentions_any(node: &Cst, tokens: &[Token], names: &HashSet<String>) -> bool {
    if names.is_empty() {
        return false;
    }
    if node.rule == Identifier
        && let Ok(n) = Reader::new(tokens).name(node)
        && names.contains(&n.text)
    {
        return true;
    }
    node.kids.iter().any(|k| cst_mentions_any(k, tokens, names))
}

pub(crate) fn check_constrained_impl_params(
    unit: usize,
    params: &[GenericParam],
    args: &[GenericArg],
) -> Result<(), Failure> {
    if params.is_empty() {
        return Ok(());
    }
    let mut used = HashSet::new();
    for a in args {
        collect_used_params_in_arg(a, &mut used);
    }
    for p in params {
        if !used.contains(&p.name.text) {
            return Err((
                unit,
                Diagnostic::new(
                    Code::GenericArity,
                    p.name.span,
                    format!(
                        "unconstrained generic parameter `{}` in `impl` header",
                        p.name.text
                    ),
                ),
            ));
        }
    }
    Ok(())
}

pub(crate) fn collect_used_params_in_arg(arg: &GenericArg, used: &mut HashSet<String>) {
    match arg {
        GenericArg::Type(t) => collect_used_params_in_type(t, used),
        GenericArg::Const(crate::mono_types::ConstArgExpr::Param(n)) => {
            used.insert(n.clone());
        }
        GenericArg::Const(crate::mono_types::ConstArgExpr::Raw(raw)) => {
            for tok in crate::lexer::lex(raw).tokens {
                if tok.kind == crate::lexer::Kind::Identifier {
                    used.insert(tok.text);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn collect_used_params_in_type(ty: &TypeExpr, used: &mut HashSet<String>) {
    match &ty.kind {
        TypeKind::Param(n) => {
            used.insert(n.clone());
        }
        TypeKind::Named { args, .. } => {
            for a in args {
                collect_used_params_in_arg(a, used);
            }
        }
        TypeKind::Array(e, d) | TypeKind::Simd(e, d) => {
            collect_used_params_in_type(e, used);
            collect_used_params_in_arg(&GenericArg::Const(d.clone()), used);
        }
        TypeKind::Slice(e) => collect_used_params_in_type(e, used),
        TypeKind::Tuple(es) => {
            for e in es {
                collect_used_params_in_type(e, used);
            }
        }
        _ => {}
    }
}

fn collect_named_targets(ty: &TypeExpr, out: &mut HashSet<String>) {
    match &ty.kind {
        TypeKind::Named { name, args, .. } => {
            if !args.is_empty() {
                out.insert(name.clone());
            }
            for a in args {
                if let GenericArg::Type(t) = a {
                    collect_named_targets(t, out);
                }
            }
        }
        TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => {
            collect_named_targets(e, out)
        }
        TypeKind::Tuple(es) => {
            for e in es {
                collect_named_targets(e, out);
            }
        }
        _ => {}
    }
}

fn strip_header_decls(
    tree: &mut Cst,
    tokens: &[Token],
    types: &HashSet<String>,
    const_fns: &HashSet<String>,
) {
    let reader = Reader::new(tokens);
    let keep = |node: &Cst| -> bool {
        if node.rule != Declaration {
            return true;
        }
        let Some(d) = node.kids.first() else {
            return true;
        };
        if matches!(d.rule, StructDefinition | EnumDefinition)
            && let Some(id) = kids(d, Identifier).first()
            && let Ok(n) = reader.name(id)
            && types.contains(&n.text)
        {
            return false;
        }
        if d.rule == ConstFunction
            && let Some(id) = kids(d, Identifier).first()
            && let Ok(n) = reader.name(id)
            && const_fns.contains(&n.text)
        {
            return false;
        }
        true
    };
    if tree.rule == ModuleHeader {
        tree.kids.retain(keep);
    } else if let Some(h) = tree.kids.iter_mut().find(|k| k.rule == ModuleHeader) {
        h.kids.retain(keep);
    }
}
