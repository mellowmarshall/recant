use crate::engine::Cst;
use crate::grammar::Rule::{self, *};
use crate::imports_load::LoadedModule;
use crate::imports_span::anchor;
use crate::lexer::Token;
use crate::read::{Reader, kids};
use crate::read_decl::header_kids;
use crate::visibility_check::{OwnDecls, check_post_lower, check_refs};
use crate::visibility_isolate::isolate_private;
use recant_ast::check::MAIN;
use recant_ast::diag::Diagnostic;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

thread_local! {
    static PUB_MODULES: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

#[derive(Default)]
struct ModuleVis {
    has_pub: bool,
    public_items: HashSet<String>,
    private_top: HashMap<String, &'static str>,
    private_impl: HashMap<String, &'static str>,
}

#[derive(Default)]
pub(crate) struct VisibilityTable {
    modules: Vec<ModuleVis>,
    closures: Vec<HashSet<usize>>,
}

pub(crate) fn is_pub_module(mod_idx: usize) -> bool {
    PUB_MODULES.with(|set| set.borrow().contains(&mod_idx))
}

pub(crate) fn check_and_isolate(
    root_tree: &Cst,
    root_tokens: &[Token],
    modules: &mut [LoadedModule],
    errors: &mut Vec<Diagnostic>,
) -> VisibilityTable {
    let closures = compute_closures(modules);
    let vis: Vec<ModuleVis> = modules
        .iter()
        .map(|m| collect_module(&m.cst, &m.tokens))
        .collect();
    if !vis.iter().any(|v| v.has_pub) {
        return VisibilityTable::default();
    }
    let before = errors.len();
    for u in 0..modules.len() {
        let own = collect_own_decls(&modules[u].cst, &modules[u].tokens);
        let inaccessible = build_inaccessible(&closures[u], &vis, modules);
        if inaccessible.is_empty() {
            continue;
        }
        let mut mod_errs = Vec::new();
        check_refs(
            &modules[u].cst,
            &modules[u].tokens,
            &inaccessible,
            &own,
            &HashSet::new(),
            &HashSet::new(),
            &mut mod_errs,
        );
        for d in mod_errs {
            errors.push(anchor(
                d,
                &modules[u].display,
                &modules[u].src,
                modules[u].root_span,
            ));
        }
    }
    let all_deps: HashSet<usize> = (0..modules.len()).collect();
    let root_own = collect_own_decls(root_tree, root_tokens);
    let root_inaccessible = build_inaccessible(&all_deps, &vis, modules);
    if !root_inaccessible.is_empty() {
        check_refs(
            root_tree,
            root_tokens,
            &root_inaccessible,
            &root_own,
            &HashSet::new(),
            &HashSet::new(),
            errors,
        );
    }
    if errors.len() == before {
        for (idx, m) in modules.iter_mut().enumerate() {
            if vis[idx].has_pub && !vis[idx].private_top.is_empty() {
                let prefix = format!("$priv{idx}::");
                let names: HashSet<String> = vis[idx].private_top.keys().cloned().collect();
                isolate_private(
                    &mut m.cst,
                    &mut m.tokens,
                    &prefix,
                    &names,
                    &HashSet::new(),
                    &HashSet::new(),
                );
            }
        }
    }
    VisibilityTable {
        modules: vis,
        closures,
    }
}

impl VisibilityTable {
    pub(crate) fn around<T>(&self, run: impl FnOnce() -> T) -> T {
        let active: HashSet<usize> = self
            .modules
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.has_pub.then_some(i))
            .collect();
        let prev = PUB_MODULES.with(|set| set.replace(active));
        let result = run();
        PUB_MODULES.with(|set| set.replace(prev));
        result
    }

    pub(crate) fn check_methods(
        &self,
        root_tree: &Cst,
        root_tokens: &[Token],
        modules: &[LoadedModule],
        errors: &mut Vec<Diagnostic>,
    ) {
        if self.modules.is_empty() {
            return;
        }
        for u in 0..modules.len() {
            let blocked = build_impl_inaccessible(&self.closures[u], &self.modules, modules);
            if blocked.is_empty() {
                continue;
            }
            let mut mod_errs = Vec::new();
            check_post_lower(&modules[u].cst, &modules[u].tokens, &blocked, &mut mod_errs);
            for d in mod_errs {
                errors.push(anchor(
                    d,
                    &modules[u].display,
                    &modules[u].src,
                    modules[u].root_span,
                ));
            }
        }
        let all_deps: HashSet<usize> = (0..modules.len()).collect();
        let blocked = build_impl_inaccessible(&all_deps, &self.modules, modules);
        if !blocked.is_empty() {
            check_post_lower(root_tree, root_tokens, &blocked, errors);
        }
    }
}

fn compute_closures(modules: &[LoadedModule]) -> Vec<HashSet<usize>> {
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

fn is_pub(node: &Cst) -> bool {
    !kids(node, Visibility).is_empty()
}

fn top_kind(rule: Rule) -> Option<&'static str> {
    match rule {
        Procedure => Some("function"),
        ConstFunction => Some("const function"),
        ConstDeclaration => Some("constant"),
        TypeAlias => Some("type alias"),
        StructDefinition => Some("struct"),
        EnumDefinition => Some("enum"),
        TraitDefinition => Some("trait"),
        LawDefinition => Some("law"),
        ProofDefinition => Some("proof"),
        _ => None,
    }
}

fn collect_module(tree: &Cst, tokens: &[Token]) -> ModuleVis {
    let reader = Reader::new(tokens);
    let mut has_pub = false;
    let mut all_top: Vec<(String, &'static str, bool)> = Vec::new();
    let mut all_impl: Vec<(String, &'static str, bool)> = Vec::new();
    for decl in header_kids(tree, Declaration) {
        let Some(node) = decl.kids.first() else {
            continue;
        };
        let Some(kind) = top_kind(node.rule) else {
            continue;
        };
        let Some(id) = kids(node, Identifier).first().copied() else {
            continue;
        };
        let Ok(name) = reader.name(id) else {
            continue;
        };
        let pub_flag = is_pub(node);
        has_pub |= pub_flag;
        all_top.push((name.text, kind, pub_flag));
    }
    for tr in kids(tree, TraitDefinition) {
        let Some(id) = kids(tr, Identifier).first().copied() else {
            continue;
        };
        let Ok(name) = reader.name(id) else {
            continue;
        };
        let pub_flag = is_pub(tr);
        has_pub |= pub_flag;
        all_top.push((name.text, "trait", pub_flag));
    }
    for proc in tree
        .kids
        .iter()
        .filter(|n| matches!(n.rule, Procedure | LawDefinition | ProofDefinition))
    {
        let Some(id) = kids(proc, Identifier).first().copied() else {
            continue;
        };
        let Ok(name) = reader.name(id) else {
            continue;
        };
        let pub_flag = is_pub(proc);
        has_pub |= pub_flag;
        if name.text != MAIN {
            let kind = top_kind(proc.rule).unwrap_or("function");
            all_top.push((name.text, kind, pub_flag));
        }
    }
    for block in kids(tree, ImplBlock) {
        if !kids(block, ImplTraitHeader).is_empty() {
            continue;
        }
        let Some(owner_id) = kids(block, Identifier).first().copied() else {
            continue;
        };
        let Ok(owner) = reader.name(owner_id) else {
            continue;
        };
        for item in block
            .kids
            .iter()
            .filter(|n| matches!(n.rule, Procedure | ConstDeclaration | ConstFunction))
        {
            let Some(id) = kids(item, Identifier).first().copied() else {
                continue;
            };
            let Ok(name) = reader.name(id) else {
                continue;
            };
            let pub_flag = is_pub(item);
            has_pub |= pub_flag;
            let kind = match item.rule {
                Procedure => "method",
                ConstDeclaration => "associated constant",
                _ => "associated const function",
            };
            all_impl.push((format!("{}::{}", owner.text, name.text), kind, pub_flag));
        }
    }
    let mut vis = ModuleVis {
        has_pub,
        ..ModuleVis::default()
    };
    for (name, kind, pub_flag) in all_top {
        if !has_pub || pub_flag {
            vis.public_items.insert(name);
        } else {
            vis.private_top.insert(name, kind);
        }
    }
    for (name, kind, pub_flag) in all_impl {
        if !has_pub || pub_flag {
            vis.public_items.insert(name);
        } else {
            vis.private_impl.insert(name, kind);
        }
    }
    vis
}

fn collect_own_decls(tree: &Cst, tokens: &[Token]) -> OwnDecls {
    let reader = Reader::new(tokens);
    let mut own = OwnDecls::default();
    for decl in header_kids(tree, Declaration) {
        let Some(node) = decl.kids.first() else {
            continue;
        };
        let ids = kids(node, Identifier);
        let id = if matches!(node.rule, StructDeclaration | EnumDeclaration) {
            ids.last()
        } else {
            ids.first()
        };
        if let Some(id) = id
            && let Ok(name) = reader.name(id)
        {
            if matches!(
                node.rule,
                StructDefinition | EnumDefinition | TypeAlias | TraitDefinition
            ) {
                own.types.insert(name.text);
            } else {
                own.values.insert(name.text);
            }
        }
    }
    for tr in kids(tree, TraitDefinition) {
        if let Some(id) = kids(tr, Identifier).first()
            && let Ok(name) = reader.name(id)
        {
            own.types.insert(name.text);
        }
    }
    for proc in tree
        .kids
        .iter()
        .filter(|n| matches!(n.rule, Procedure | LawDefinition | ProofDefinition))
    {
        if let Some(id) = kids(proc, Identifier).first()
            && let Ok(name) = reader.name(id)
        {
            own.values.insert(name.text);
        }
    }
    for block in kids(tree, ImplBlock) {
        if !kids(block, ImplTraitHeader).is_empty() {
            continue;
        }
        let Ok(owner) = kids(block, Identifier)
            .first()
            .ok_or(())
            .and_then(|id| reader.name(id).map_err(|_| ()))
        else {
            continue;
        };
        for item in block
            .kids
            .iter()
            .filter(|n| matches!(n.rule, Procedure | ConstDeclaration | ConstFunction))
        {
            if let Some(id) = kids(item, Identifier).first()
                && let Ok(name) = reader.name(id)
            {
                own.values.insert(format!("{}::{}", owner.text, name.text));
            }
        }
    }
    own
}

fn build_inaccessible<'a>(
    deps: &HashSet<usize>,
    vis: &'a [ModuleVis],
    modules: &'a [LoadedModule],
) -> HashMap<&'a str, (&'static str, &'a str)> {
    let mut public_visible: HashSet<&str> = HashSet::new();
    for &d in deps {
        public_visible.extend(vis[d].public_items.iter().map(String::as_str));
    }
    let mut out = HashMap::new();
    let mut ordered: Vec<usize> = deps.iter().copied().collect();
    ordered.sort_unstable();
    for d in ordered {
        if !vis[d].has_pub {
            continue;
        }
        let display = modules[d].display.as_str();
        for (name, &kind) in vis[d].private_top.iter().chain(vis[d].private_impl.iter()) {
            if !public_visible.contains(name.as_str()) {
                out.entry(name.as_str()).or_insert((kind, display));
            }
        }
    }
    out
}

fn build_impl_inaccessible<'a>(
    deps: &HashSet<usize>,
    vis: &'a [ModuleVis],
    modules: &'a [LoadedModule],
) -> HashMap<&'a str, (&'static str, &'a str)> {
    let mut out = HashMap::new();
    let mut ordered: Vec<usize> = deps.iter().copied().collect();
    ordered.sort_unstable();
    for d in ordered {
        if !vis[d].has_pub {
            continue;
        }
        let display = modules[d].display.as_str();
        for (name, &kind) in &vis[d].private_impl {
            out.entry(name.as_str()).or_insert((kind, display));
        }
    }
    out
}
