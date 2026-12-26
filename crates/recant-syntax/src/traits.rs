#![doc = "Static trait definitions, trait impl headers, and CST collection."]

use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::mono_parse::{parse_generic_params, parse_raw_args, parse_type_expr};
use crate::mono_types::{GenericArg, GenericParam, TypeExpr};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::traits_sig::{
    TraitConstFnSig, TraitConstSig, TraitMethodSig, param_sets, read_const_fn_sig, read_const_sig,
    read_method_sig,
};
use crate::type_generics::{Failure, MonoEnv};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

#[derive(Clone, Debug)]
#[doc = "A declared static `trait Name { ... }` definition."]
pub(crate) struct TraitDef {
    pub(crate) unit: usize,
    pub(crate) name: Name,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) methods: Vec<TraitMethodSig>,
    pub(crate) consts: Vec<TraitConstSig>,
    pub(crate) const_fns: Vec<TraitConstFnSig>,
}

#[derive(Clone, Debug)]
#[doc = "A declared `impl Trait for Type { ... }` block."]
pub(crate) struct TraitImplDef {
    pub(crate) unit: usize,
    pub(crate) span: Span,
    pub(crate) trait_name: Name,
    pub(crate) trait_args: Vec<GenericArg>,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) target: TypeExpr,
    pub(crate) block: Cst,
}

impl TraitDef {
    pub(crate) fn method(&self, name: &str) -> Option<&TraitMethodSig> {
        self.methods.iter().find(|m| m.name.text == name)
    }

    pub(crate) fn assoc_const(&self, name: &str) -> Option<&TraitConstSig> {
        self.consts.iter().find(|c| c.name.text == name)
    }

    pub(crate) fn const_fn(&self, name: &str) -> Option<&TraitConstFnSig> {
        self.const_fns.iter().find(|f| f.name.text == name)
    }

    pub(crate) fn has_item(&self, name: &str) -> bool {
        self.method(name).is_some()
            || self.assoc_const(name).is_some()
            || self.const_fn(name).is_some()
    }
}

pub(crate) fn collect_traits_and_impls(env: &mut MonoEnv) -> Result<(), Failure> {
    for unit in 0..env.units.len() {
        let mut trait_nodes: Vec<Cst> = header_kids(&env.units[unit].tree, Declaration)
            .into_iter()
            .filter_map(|d| {
                d.kids
                    .first()
                    .filter(|k| k.rule == TraitDefinition)
                    .cloned()
            })
            .collect();
        trait_nodes.extend(
            kids(&env.units[unit].tree, TraitDefinition)
                .into_iter()
                .cloned(),
        );
        for node in trait_nodes {
            let def = parse_trait_def(unit, &node, env)?;
            if env.traits.contains_key(&def.name.text) {
                return Err((
                    unit,
                    Diagnostic::new(
                        Code::Duplicate,
                        def.name.span,
                        format!("trait `{}` is declared twice", def.name.text),
                    ),
                ));
            }
            env.traits.insert(def.name.text.clone(), def);
        }
        strip_traits(&mut env.units[unit].tree);
    }
    for unit in 0..env.units.len() {
        let nodes = std::mem::take(&mut env.units[unit].tree.kids);
        for node in nodes {
            if node.rule == ImplBlock && !kids(&node, ImplTraitHeader).is_empty() {
                let impl_def = parse_trait_impl(unit, node, env)?;
                env.trait_impls.push(impl_def);
            } else {
                env.units[unit].tree.kids.push(node);
            }
        }
    }
    Ok(())
}

fn parse_trait_def(unit: usize, node: &Cst, env: &MonoEnv) -> Result<TraitDef, Failure> {
    let tokens = &env.units[unit].tokens;
    let layout = &env.units[unit].layout;
    let reader = Reader::new(tokens);
    let name = reader
        .name(kids(node, Identifier)[0])
        .map_err(|d| (unit, d))?;
    let params = parse_generic_params(node, tokens, layout, &HashSet::new(), &HashSet::new())
        .map_err(|d| (unit, d))?;
    let mut seen_params = HashSet::new();
    for p in &params {
        if !seen_params.insert(&p.name.text) {
            return Err((
                unit,
                Diagnostic::new(
                    Code::Duplicate,
                    p.name.span,
                    format!(
                        "duplicate generic parameter `{}` on trait `{}`",
                        p.name.text, name.text
                    ),
                ),
            ));
        }
    }
    let (tset, cset) = param_sets(&params);
    let mut methods = Vec::new();
    let mut consts = Vec::new();
    let mut const_fns = Vec::new();
    let mut seen_items = HashSet::new();
    for child in &node.kids {
        match child.rule {
            TraitMethodItem => {
                let sig =
                    read_method_sig(child, tokens, layout, &tset, &cset).map_err(|d| (unit, d))?;
                if !seen_items.insert(sig.name.text.clone()) {
                    return Err(dup_trait_item(unit, &name.text, &sig.name));
                }
                methods.push(sig);
            }
            TraitConstItem => {
                let sig = read_const_sig(child, tokens, layout, &tset, &cset, true)
                    .map_err(|d| (unit, d))?;
                if !seen_items.insert(sig.name.text.clone()) {
                    return Err(dup_trait_item(unit, &name.text, &sig.name));
                }
                consts.push(sig);
            }
            TraitConstFnItem => {
                let sig = read_const_fn_sig(child, tokens, layout, &tset, &cset)
                    .map_err(|d| (unit, d))?;
                if !seen_items.insert(sig.name.text.clone()) {
                    return Err(dup_trait_item(unit, &name.text, &sig.name));
                }
                const_fns.push(sig);
            }
            _ => {}
        }
    }
    Ok(TraitDef {
        unit,
        name,
        params,
        methods,
        consts,
        const_fns,
    })
}

fn dup_trait_item(unit: usize, trait_name: &str, item: &Name) -> Failure {
    (
        unit,
        Diagnostic::new(
            Code::Duplicate,
            item.span,
            format!("trait item `{trait_name}::{}` is declared twice", item.text),
        ),
    )
}

fn parse_trait_impl(unit: usize, block: Cst, env: &MonoEnv) -> Result<TraitImplDef, Failure> {
    let tokens = &env.units[unit].tokens;
    let layout = &env.units[unit].layout;
    let reader = Reader::new(tokens);
    let span = reader.span(&block);
    let params = parse_generic_params(&block, tokens, layout, &HashSet::new(), &HashSet::new())
        .map_err(|d| (unit, d))?;
    let mut seen = HashSet::new();
    for p in &params {
        if !seen.insert(&p.name.text) {
            return Err((
                unit,
                Diagnostic::new(
                    Code::Duplicate,
                    p.name.span,
                    format!("duplicate generic parameter `{}` on impl", p.name.text),
                ),
            ));
        }
    }
    let (tset, cset) = param_sets(&params);
    let heads = kids(&block, ImplTraitHeader);
    let head = heads[0];
    let trait_name = reader
        .name(kids(head, Identifier)[0])
        .map_err(|d| (unit, d))?;
    let ta_kids = kids(head, TypeConstArguments);
    let trait_args = if let Some(ta) = ta_kids.first() {
        parse_raw_args(ta, tokens, layout, &tset, &cset).map_err(|d| (unit, d))?
    } else {
        Vec::new()
    };
    let ty_kids = kids(&block, ModernType);
    let ty_node = ty_kids
        .first()
        .copied()
        .ok_or_else(|| (unit, reader.odd(&block)))?;
    let target = parse_type_expr(ty_node, tokens, layout, &tset, &cset).map_err(|d| (unit, d))?;
    Ok(TraitImplDef {
        unit,
        span,
        trait_name,
        trait_args,
        params,
        target,
        block,
    })
}

fn strip_traits(node: &mut Cst) {
    node.kids.retain(|k| {
        k.rule != TraitDefinition
            && !(k.rule == Declaration && k.kids.first().is_some_and(|c| c.rule == TraitDefinition))
    });
    for child in &mut node.kids {
        if child.rule == ModuleHeader {
            strip_traits(child);
        }
    }
}
