#![doc = "Compile-time monomorphization of Edition 2027 generic types, functions, and traits."]

use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::imports_load::LoadedModule;
use crate::lexer::{Kind, Token};
use crate::mono_parse::parse_type_expr;
use crate::mono_types::{GenericArg, GenericParam, TypeExpr};
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::structs::StructLayout;
use crate::trait_check::validate_all_trait_impls;
use crate::traits::{TraitDef, TraitImplDef, collect_traits_and_impls};
use crate::type_generics_subst::SubstCtx;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[doc = "Deterministic cap on nested generic monomorphization and trait-bound depth."]
pub(crate) const MAX_MONO_DEPTH: usize = 32;

#[doc = "Deterministic cap on total generated monomorphic instances."]
pub(crate) const MAX_MONO_INSTANCES: usize = 512;

#[doc = "Deterministic cap on total generated CST nodes during monomorphization."]
pub(crate) const MAX_MONO_NODES: usize = 500_000;

pub(crate) type Failure = (usize, Diagnostic);

pub(crate) struct MonoUnit {
    pub(crate) tree: Cst,
    pub(crate) tokens: Vec<Token>,
    pub(crate) layout: StructLayout,
    pub(crate) visible: HashSet<usize>,
    pub(crate) aliases: HashMap<String, TypeExpr>,
}

#[derive(Clone)]
pub(crate) struct TypeTemplate {
    pub(crate) unit: usize,
    pub(crate) tree: Cst,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) is_enum: bool,
}

#[derive(Clone)]
pub(crate) struct InherentImplTemplate {
    pub(crate) unit: usize,
    pub(crate) tree: Cst,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) target_args: Vec<GenericArg>,
}

#[derive(Clone)]
pub(crate) struct FnTemplate {
    pub(crate) unit: usize,
    pub(crate) tree: Cst,
    pub(crate) params: Vec<GenericParam>,
    pub(crate) outer_ctx: SubstCtx,
}

#[derive(Clone)]
pub(crate) struct InstantiatedTraitImpl {
    pub(crate) trait_name: String,
    pub(crate) trait_args: Vec<GenericArg>,
    pub(crate) concrete_ty: TypeExpr,
    pub(crate) emit_unit: usize,
}

pub(crate) struct MonoEnv {
    pub(crate) units: Vec<MonoUnit>,
    pub(crate) traits: HashMap<String, TraitDef>,
    pub(crate) trait_impls: Vec<TraitImplDef>,
    pub(crate) type_templates: HashMap<String, TypeTemplate>,
    pub(crate) inherent_impls: HashMap<String, Vec<InherentImplTemplate>>,
    pub(crate) fn_templates: HashMap<String, FnTemplate>,
    pub(crate) const_fn_templates: HashMap<String, FnTemplate>,
    pub(crate) concrete_types: HashMap<String, (String, Vec<GenericArg>)>,
    pub(crate) type_instances: HashMap<(String, Vec<GenericArg>), String>,
    pub(crate) fn_instances: HashMap<(String, Vec<GenericArg>), String>,
    pub(crate) const_fn_instances: HashMap<(String, Vec<GenericArg>), String>,
    pub(crate) trait_impl_instances: HashMap<(usize, Vec<GenericArg>), InstantiatedTraitImpl>,
    pub(crate) inherent_instances: HashSet<(String, usize, Vec<GenericArg>)>,
    pub(crate) enum_types: HashSet<String>,
    pub(crate) type_units: HashMap<String, usize>,
    pub(crate) inherent_methods: HashMap<(String, String), bool>,
    pub(crate) active_types: HashSet<String>,
    pub(crate) taken: HashSet<String>,
    pub(crate) instances: usize,
    pub(crate) nodes: usize,
}

pub(crate) fn prepare(
    tree: &mut Cst,
    tokens: &mut Vec<Token>,
    modules: &mut [LoadedModule],
    laws: &mut crate::ed2027_law::LawRegistry,
) -> Result<(), Vec<Diagnostic>> {
    if !has_work(tree) && !modules.iter().any(|m| has_work(&m.cst)) {
        return Ok(());
    }
    let mut units: Vec<MonoUnit> = Vec::with_capacity(modules.len() + 1);
    for (i, m) in modules.iter().enumerate() {
        let mut visible = HashSet::from([i]);
        for &dep in &m.deps {
            visible.extend(units[dep].visible.iter().copied());
        }
        units.push(MonoUnit {
            layout: crate::specialize_holes::unit_layout(&m.cst, &m.tokens, &visible, modules, i),
            tree: m.cst.clone(),
            tokens: m.tokens.clone(),
            visible,
            aliases: HashMap::new(),
        });
    }
    let root_idx = modules.len();
    let root_vis: HashSet<usize> = (0..=root_idx).collect();
    units.push(MonoUnit {
        layout: crate::specialize_holes::unit_layout(tree, tokens, &root_vis, modules, root_idx),
        tree: tree.clone(),
        tokens: tokens.clone(),
        visible: root_vis,
        aliases: HashMap::new(),
    });
    let mut env = MonoEnv {
        units,
        traits: HashMap::new(),
        trait_impls: Vec::new(),
        type_templates: HashMap::new(),
        inherent_impls: HashMap::new(),
        fn_templates: HashMap::new(),
        const_fn_templates: HashMap::new(),
        concrete_types: HashMap::new(),
        type_instances: HashMap::new(),
        fn_instances: HashMap::new(),
        const_fn_instances: HashMap::new(),
        trait_impl_instances: HashMap::new(),
        inherent_instances: HashSet::new(),
        enum_types: HashSet::new(),
        type_units: HashMap::new(),
        inherent_methods: HashMap::new(),
        active_types: HashSet::new(),
        taken: HashSet::new(),
        instances: 0,
        nodes: 0,
    };
    env.run().map_err(|(unit, d)| {
        vec![if let Some(m) = modules.get(unit) {
            crate::imports_span::anchor(d, &m.display, &m.src, m.root_span)
        } else {
            d
        }]
    })?;
    let root = env.units.pop().expect("root unit");
    for ((template, _), concrete) in &env.fn_instances {
        laws.register_instance(template, concrete);
    }
    *tree = root.tree;
    *tokens = root.tokens;
    for (m, u) in modules.iter_mut().zip(env.units) {
        m.cst = u.tree;
        m.tokens = u.tokens;
    }
    Ok(())
}

fn has_work(node: &Cst) -> bool {
    matches!(node.rule, TraitDefinition | ImplTraitHeader | TypeParameter)
        || (matches!(node.rule, TypeConstArguments | ConstArguments)
            && node.kids.iter().any(|k| k.rule == ModernType))
        || node.kids.iter().any(has_work)
}

impl MonoEnv {
    pub(crate) fn trait_visible(&self, unit: usize, tr: &TraitDef) -> bool {
        self.units[unit].visible.contains(&tr.unit)
            && (tr.unit == unit || !tr.name.text.starts_with("$priv"))
    }

    fn run(&mut self) -> Result<(), Failure> {
        self.seed_units()?;
        collect_traits_and_impls(self)?;
        self.collect_generic_items()?;
        validate_all_trait_impls(self)?;
        self.instantiate_concrete_trait_impls()?;
        self.rewrite_all_units()?;
        Ok(())
    }

    fn seed_units(&mut self) -> Result<(), Failure> {
        for i in 0..self.units.len() {
            let mut vis: Vec<usize> = self.units[i]
                .visible
                .iter()
                .copied()
                .filter(|&j| j < i)
                .collect();
            vis.sort_unstable();
            for j in vis {
                let consts = self.units[j].layout.consts.clone();
                let fns = self.units[j].layout.const_fns.clone();
                self.units[i].layout.consts.extend(consts);
                self.units[i].layout.const_fns.extend(fns);
            }
            for t in &self.units[i].tokens {
                if t.kind == Kind::Identifier {
                    self.taken.insert(t.text.clone());
                }
            }
            let decls: Vec<Cst> = header_kids(&self.units[i].tree, Declaration)
                .into_iter()
                .filter_map(|d| d.kids.first().cloned())
                .collect();
            for d in decls {
                let reader = Reader::new(&self.units[i].tokens);
                match d.rule {
                    StructDefinition => {
                        if let Ok(n) = reader.name(kids(&d, Identifier)[0]) {
                            self.type_units.insert(n.text, i);
                        }
                    }
                    EnumDefinition => {
                        if let Ok(n) = reader.name(kids(&d, Identifier)[0]) {
                            self.enum_types.insert(n.text.clone());
                            self.type_units.insert(n.text, i);
                        }
                    }
                    TypeAlias => {
                        let tys = kids(&d, ModernType);
                        if let (Ok(n), Some(ty)) =
                            (reader.name(kids(&d, Identifier)[0]), tys.first())
                            && let Ok(parsed) = parse_type_expr(
                                ty,
                                &self.units[i].tokens,
                                &self.units[i].layout,
                                &HashSet::new(),
                                &HashSet::new(),
                            )
                        {
                            self.units[i].aliases.insert(n.text, parsed);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn rewrite_all_units(&mut self) -> Result<(), Failure> {
        for unit in 0..self.units.len() {
            let header_nodes = take_header_kids(&mut self.units[unit].tree);
            let mut out = Vec::with_capacity(header_nodes.len());
            for mut decl in header_nodes {
                let ctx = SubstCtx::empty();
                let mut scope = crate::scoped_map::ScopedMap::new();
                crate::type_generics_subst::rewrite_node(
                    self, unit, &mut decl, &ctx, &mut scope, 0,
                )?;
                out.extend(take_header_kids(&mut self.units[unit].tree));
                out.push(decl);
            }
            restore_header_kids(&mut self.units[unit].tree, out);
        }
        let mut processed_procs: HashSet<(usize, String)> = HashSet::new();
        let mut processed_impls: HashSet<(usize, usize)> = HashSet::new();
        loop {
            let mut progress = false;
            for unit in 0..self.units.len() {
                let mut idx = 0;
                while idx < self.units[unit].tree.kids.len() {
                    let rule = self.units[unit].tree.kids[idx].rule;
                    if rule == Procedure {
                        let name = Reader::new(&self.units[unit].tokens)
                            .name(kids(&self.units[unit].tree.kids[idx], Identifier)[0])
                            .map_err(|d| (unit, d))?
                            .text;
                        if !processed_procs.insert((unit, name)) {
                            idx += 1;
                            continue;
                        }
                        let mut proc = std::mem::replace(
                            &mut self.units[unit].tree.kids[idx],
                            empty_cst(Procedure),
                        );
                        let mut scope = crate::type_generics_scope::global_scope(self, unit)?;
                        let ctx = SubstCtx::empty();
                        crate::type_generics_subst::rewrite_proc(
                            self, unit, &mut proc, &ctx, &mut scope, 0,
                        )?;
                        self.units[unit].tree.kids[idx] = proc;
                        progress = true;
                    } else if rule == ImplBlock && processed_impls.insert((unit, idx)) {
                        let mut block = std::mem::replace(
                            &mut self.units[unit].tree.kids[idx],
                            empty_cst(ImplBlock),
                        );
                        let mut scope = crate::type_generics_scope::global_scope(self, unit)?;
                        let mut ctx = SubstCtx::empty();
                        if let Some(oid) = kids(&block, Identifier).first()
                            && let Ok(owner) = Reader::new(&self.units[unit].tokens).name(oid)
                        {
                            ctx.self_ty = Some(TypeExpr::named(owner.text, Vec::new()));
                        }
                        crate::type_generics_subst::rewrite_node(
                            self, unit, &mut block, &ctx, &mut scope, 0,
                        )?;
                        self.units[unit].tree.kids[idx] = block;
                        progress = true;
                    }
                    idx += 1;
                }
            }
            if !progress {
                break;
            }
        }
        Ok(())
    }
}

fn take_header_kids(tree: &mut Cst) -> Vec<Cst> {
    if tree.rule == ModuleHeader {
        std::mem::take(&mut tree.kids)
    } else if let Some(h) = tree.kids.iter_mut().find(|k| k.rule == ModuleHeader) {
        std::mem::take(&mut h.kids)
    } else {
        Vec::new()
    }
}

fn restore_header_kids(tree: &mut Cst, mut decls: Vec<Cst>) {
    if tree.rule == ModuleHeader {
        decls.append(&mut tree.kids);
        tree.kids = decls;
    } else if let Some(h) = tree.kids.iter_mut().find(|k| k.rule == ModuleHeader) {
        decls.append(&mut h.kids);
        h.kids = decls;
    }
}

pub(crate) fn push_header_decl(tree: &mut Cst, decl: Cst) {
    if tree.rule == ModuleHeader {
        tree.kids.push(decl);
    } else if let Some(h) = tree.kids.iter_mut().find(|k| k.rule == ModuleHeader) {
        h.kids.push(decl);
    } else {
        tree.kids.insert(
            0,
            Cst {
                rule: ModuleHeader,
                start: decl.start,
                end: decl.end,
                kids: vec![decl],
            },
        );
    }
}

pub(crate) fn empty_cst(rule: Rule) -> Cst {
    Cst {
        rule,
        start: 0,
        end: 0,
        kids: Vec::new(),
    }
}

pub(crate) fn cst_node_count(node: &Cst) -> usize {
    1 + node.kids.iter().map(cst_node_count).sum::<usize>()
}

pub(crate) fn clone_cst_into(
    node: &Cst,
    src_tokens: &[Token],
    dst_tokens: &mut Vec<Token>,
    span_override: Option<Span>,
) -> Cst {
    if node.start >= node.end {
        return Cst {
            rule: node.rule,
            start: dst_tokens.len(),
            end: dst_tokens.len(),
            kids: node
                .kids
                .iter()
                .map(|k| clone_cst_into(k, src_tokens, dst_tokens, span_override))
                .collect(),
        };
    }
    let base = dst_tokens.len();
    let offset = node.start;
    for tok in &src_tokens[node.start..node.end] {
        let mut copy = tok.clone();
        if let Some(sp) = span_override {
            copy.span = sp;
        }
        dst_tokens.push(copy);
    }
    rebase_cst(node, offset, base)
}

fn rebase_cst(node: &Cst, src_base: usize, dst_base: usize) -> Cst {
    Cst {
        rule: node.rule,
        start: node.start.saturating_sub(src_base) + dst_base,
        end: node.end.saturating_sub(src_base) + dst_base,
        kids: node
            .kids
            .iter()
            .map(|k| rebase_cst(k, src_base, dst_base))
            .collect(),
    }
}

#[path = "type_generics_collect.rs"]
pub(crate) mod type_generics_collect;
#[path = "type_generics_inst.rs"]
mod type_generics_inst;
#[path = "type_generics_resolve.rs"]
mod type_generics_resolve;
#[path = "type_generics_trait_inst.rs"]
mod type_generics_trait_inst;
