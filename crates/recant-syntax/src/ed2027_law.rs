#![doc = "Edition 2027 source-level `law` and `proof` declaration validation and CST lowering."]

use crate::effects_parse::ProcEffects;
use crate::engine::{self, Cst};
use crate::grammar::Rule::*;
use crate::imports_load::LoadedModule;
use crate::imports_span::{anchor, strip_private_scope};
use crate::lexer::Token;
use crate::parse::Tokens;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use recant_ast::check::MAIN;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

#[doc = "Static metadata recorded for each declared `law` or `proof` block."]
#[derive(Clone, Debug)]
pub(crate) struct LawMeta {
    pub(crate) is_proof: bool,
    pub(crate) target: Option<String>,
    pub(crate) span: Span,
}

#[doc = "Pre-monomorphization CST effect summary for generic templates and uninstantiated proof targets."]
#[derive(Clone, Debug, Default)]
pub(crate) struct TemplateInfo {
    pub(crate) effects: ProcEffects,
    pub(crate) direct_burn: Option<Span>,
    pub(crate) direct_horizon: Option<Span>,
    pub(crate) callees: Vec<(String, Span)>,
}

#[doc = "Registry of lowered `law` and `proof` procedures and monomorphized instance mappings."]
#[derive(Clone, Debug, Default)]
pub(crate) struct LawRegistry {
    pub(crate) items: HashMap<String, LawMeta>,
    pub(crate) target_instances: HashMap<String, Vec<String>>,
    pub(crate) templates: HashMap<String, TemplateInfo>,
}

impl LawRegistry {
    pub(crate) fn get(&self, name: &str) -> Option<&LawMeta> {
        self.items.get(name)
    }

    pub(crate) fn proof_targets(&self) -> impl Iterator<Item = &str> {
        self.items.values().filter_map(|m| m.target.as_deref())
    }

    #[doc = "Propagate `law`/`proof` metadata and target mappings across generic monomorphization."]
    pub(crate) fn register_instance(&mut self, template: &str, concrete: &str) {
        if let Some(meta) = self.items.get(template).cloned() {
            self.items.entry(concrete.to_owned()).or_insert(meta);
        }
        let entry = self
            .target_instances
            .entry(template.to_owned())
            .or_default();
        if !entry.iter().any(|s| s == concrete) {
            entry.push(concrete.to_owned());
        }
    }

    pub(crate) fn instances_of(&self, target: &str) -> &[String] {
        self.target_instances.get(target).map_or(&[], Vec::as_slice)
    }
}

#[doc = "Validate all `law` and `proof` declarations across root and imported modules, then lower them into runnable `Procedure` CST nodes."]
pub(crate) fn prepare(
    root_tree: &mut Cst,
    root_tokens: &[Token],
    modules: &mut [LoadedModule],
) -> Result<LawRegistry, Vec<Diagnostic>> {
    let mut registry = LawRegistry::default();
    let mut errors = Vec::new();
    let closures = module_closures(modules);
    let mut known_procs: Vec<HashSet<String>> = Vec::with_capacity(modules.len() + 1);
    for m in modules.iter() {
        known_procs.push(collect_procs(&m.cst, &m.tokens, &mut registry.templates));
    }
    known_procs.push(collect_procs(
        root_tree,
        root_tokens,
        &mut registry.templates,
    ));

    let mut generic_laws: Vec<(Option<usize>, String, LawMeta)> = Vec::new();
    for (idx, m) in modules.iter_mut().enumerate() {
        let mut visible = known_procs[idx].clone();
        for &dep in &closures[idx] {
            for proc_name in &known_procs[dep] {
                if !proc_name.starts_with("$priv") {
                    visible.insert(proc_name.clone());
                }
            }
        }
        let mut mod_errs = Vec::new();
        lower_unit(
            &mut m.cst,
            &m.tokens,
            &visible,
            Some(idx),
            &mut registry,
            &mut generic_laws,
            &mut mod_errs,
        );
        for d in mod_errs {
            errors.push(anchor(d, &m.display, &m.src, m.root_span));
        }
    }

    let mut root_visible = known_procs[modules.len()].clone();
    for procs in &known_procs[..modules.len()] {
        for proc_name in procs {
            if !proc_name.starts_with("$priv") {
                root_visible.insert(proc_name.clone());
            }
        }
    }
    lower_unit(
        root_tree,
        root_tokens,
        &root_visible,
        None,
        &mut registry,
        &mut generic_laws,
        &mut errors,
    );

    check_proof_cycles(&registry, &mut errors);
    for (mod_idx, name, meta) in generic_laws {
        let mut errs = Vec::new();
        crate::law_check::check_generic_template(&name, &meta, &registry, &mut errs);
        for d in errs {
            if let Some(idx) = mod_idx {
                let m = &modules[idx];
                errors.push(anchor(d, &m.display, &m.src, m.root_span));
            } else {
                errors.push(d);
            }
        }
    }

    if !errors.is_empty() {
        return Err(recant_ast::diag::sorted_unique(errors));
    }
    Ok(registry)
}

fn module_closures(modules: &[LoadedModule]) -> Vec<HashSet<usize>> {
    let mut closures: Vec<HashSet<usize>> = vec![HashSet::new(); modules.len()];
    for i in 0..modules.len() {
        let mut set = HashSet::new();
        for &d in &modules[i].deps {
            if d != i {
                set.insert(d);
                set.extend(closures[d].iter().copied().filter(|&x| x != i));
            }
        }
        closures[i] = set;
    }
    closures
}

fn collect_procs(
    tree: &Cst,
    tokens: &[Token],
    templates: &mut HashMap<String, TemplateInfo>,
) -> HashSet<String> {
    let reader = Reader::new(tokens);
    let mut out = HashSet::new();
    for node in &tree.kids {
        match node.rule {
            Procedure | LawDefinition | ProofDefinition => {
                if let Some(id) = kids(node, Identifier).first()
                    && let Ok(name) = reader.name(id)
                {
                    let info = summarize_cst(node, &reader, &name);
                    templates.entry(name.text.clone()).or_insert(info);
                    out.insert(name.text);
                }
            }
            ImplBlock if kids(node, ImplTraitHeader).is_empty() => {
                if let Some(owner_id) = kids(node, Identifier).first()
                    && let Ok(owner) = reader.name(owner_id)
                {
                    for item in &node.kids {
                        if item.rule == Procedure
                            && let Some(mid) = kids(item, Identifier).first()
                            && let Ok(mname) = reader.name(mid)
                        {
                            out.insert(format!("{}::{}", owner.text, mname.text));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn summarize_cst(node: &Cst, reader: &Reader<'_>, name: &recant_ast::ast::Name) -> TemplateInfo {
    let mut scratch_errs = Vec::new();
    reader.record_proc_effects(node, name, &mut scratch_errs);
    let effects = reader
        .proc_effects
        .borrow_mut()
        .remove(&name.text)
        .unwrap_or_default();
    let mut info = TemplateInfo {
        effects,
        ..TemplateInfo::default()
    };
    scan_cst_body(node, reader, &mut info);
    info
}

fn scan_cst_body(node: &Cst, reader: &Reader<'_>, info: &mut TemplateInfo) {
    match node.rule {
        BurnStatement => {
            info.direct_burn.get_or_insert_with(|| reader.span(node));
        }
        InExchStatement | InEndStatement | OutCommitStatement => {
            info.direct_horizon.get_or_insert_with(|| reader.span(node));
        }
        CallStatement | UncallStatement => {
            if let Some(id) = kids(node, Identifier).first()
                && let Ok(callee) = reader.name(id)
            {
                info.callees.push((callee.text, callee.span));
            }
        }
        _ => {}
    }
    for child in &node.kids {
        scan_cst_body(child, reader, info);
    }
}

fn collect_non_proc_names(tree: &Cst, tokens: &[Token]) -> HashSet<String> {
    let reader = Reader::new(tokens);
    let mut out = HashSet::new();
    for decl in header_kids(tree, Declaration) {
        let Some(inner) = decl.kids.first() else {
            continue;
        };
        let ids = kids(inner, Identifier);
        let id = if matches!(inner.rule, StructDeclaration | EnumDeclaration) {
            ids.last()
        } else {
            ids.first()
        };
        if let Some(id) = id
            && let Ok(name) = reader.name(id)
        {
            out.insert(name.text);
        }
    }
    out
}

fn lower_unit(
    tree: &mut Cst,
    tokens: &[Token],
    visible_procs: &HashSet<String>,
    mod_idx: Option<usize>,
    registry: &mut LawRegistry,
    generic_laws: &mut Vec<(Option<usize>, String, LawMeta)>,
    errors: &mut Vec<Diagnostic>,
) {
    let reader = Reader::new(tokens);
    let non_procs = collect_non_proc_names(tree, tokens);
    let mut seen_items: HashSet<String> = HashSet::new();
    for node in &tree.kids {
        if node.rule == Procedure
            && let Some(id) = kids(node, Identifier).first()
            && let Ok(name) = reader.name(id)
        {
            seen_items.insert(name.text);
        }
    }
    for node in &mut tree.kids {
        if !matches!(node.rule, LawDefinition | ProofDefinition) {
            continue;
        }
        let is_proof = node.rule == ProofDefinition;
        let kind_word = if is_proof { "proof" } else { "law" };
        let ids = kids(node, Identifier);
        let Some(name_cst) = ids.first().copied() else {
            continue;
        };
        let Ok(name) = reader.name(name_cst) else {
            continue;
        };
        let bare = strip_private_scope(&name.text);
        if bare == MAIN {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("`{kind_word}` cannot be named `{MAIN}`"),
            ));
        } else if !seen_items.insert(name.text.clone()) || non_procs.contains(&name.text) {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("`{kind_word}` `{bare}` collides with an existing declaration"),
            ));
        }
        let mut target_name = None;
        if is_proof {
            if let Some(target_cst) = ids.get(1).copied()
                && let Ok(target) = reader.name(target_cst)
            {
                let shown_target = strip_private_scope(&target.text);
                if target.text == name.text {
                    errors.push(Diagnostic::new(
                        Code::UnknownProcedure,
                        target.span,
                        format!("proof `{bare}` cannot target itself"),
                    ));
                } else if shown_target == MAIN {
                    errors.push(Diagnostic::new(
                        Code::UnknownProcedure,
                        target.span,
                        format!(
                            "proof `{bare}` cannot target `{MAIN}`; target a reusable procedure instead"
                        ),
                    ));
                } else if !visible_procs.contains(&target.text) {
                    errors.push(Diagnostic::new(
                        Code::UnknownProcedure,
                        target.span,
                        format!("proof `{bare}` targets unknown procedure `{shown_target}`"),
                    ));
                } else {
                    target_name = Some(target.text);
                }
            }
            let mut id_seen = 0usize;
            node.kids.retain(|k| {
                if k.rule == Identifier {
                    id_seen += 1;
                    id_seen == 1
                } else {
                    true
                }
            });
        }
        let meta = LawMeta {
            is_proof,
            target: target_name,
            span: reader.span(node),
        };
        if !kids(node, ConstParameters).is_empty() {
            generic_laws.push((mod_idx, name.text.clone(), meta.clone()));
        }
        registry.items.insert(name.text.clone(), meta);
        node.rule = Procedure;
    }
}

fn check_proof_cycles(registry: &LawRegistry, errors: &mut Vec<Diagnostic>) {
    let mut keys: Vec<&String> = registry.items.keys().collect();
    keys.sort();
    let mut reported: HashSet<String> = HashSet::new();
    for start in keys {
        let Some(meta) = registry.items.get(start) else {
            continue;
        };
        if !meta.is_proof {
            continue;
        }
        let mut seen: HashSet<&str> = HashSet::from([start.as_str()]);
        let mut cur = meta.target.as_deref();
        while let Some(next) = cur {
            if !seen.insert(next) {
                if reported.insert(start.clone()) {
                    let bare = strip_private_scope(start);
                    let tgt = strip_private_scope(next);
                    errors.push(Diagnostic::new(
                        Code::UnknownProcedure,
                        meta.span,
                        format!("proof `{bare}` forms a cyclic proof target chain through `{tgt}`"),
                    ));
                }
                break;
            }
            cur = registry
                .items
                .get(next)
                .filter(|m| m.is_proof)
                .and_then(|m| m.target.as_deref());
        }
    }
}

#[doc = "Index a complete declaration in an incomplete editor buffer."]
pub(crate) fn index_item(stream: &Tokens<'_>, tokens: &[Token], at: usize) -> Option<Cst> {
    let tok = tokens.get(at)?;
    let is_pub = tok.matches_terminal("pub");
    let kw = if is_pub { tokens.get(at + 1)? } else { tok };
    let rule = if kw.matches_terminal("region") {
        RegionDefinition
    } else if kw.matches_terminal("channel") {
        ChannelDeclaration
    } else if kw.matches_terminal("trait") {
        TraitDefinition
    } else if kw.matches_terminal("law") {
        LawDefinition
    } else if kw.matches_terminal("proof") {
        ProofDefinition
    } else {
        return None;
    };
    engine::run(stream, rule, at).ok()
}
