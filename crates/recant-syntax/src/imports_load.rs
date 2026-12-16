//! Filesystem import graph loader and topological `const`/`struct` export
//! resolver for [`crate::imports`] (#1023).

use crate::engine::Cst;
use crate::file_context::{FileContext, ManifestState};
use crate::grammar::Rule;
use crate::imports_exports::merge_exports;
use crate::imports_identity::{Identity, Shared, Target, resolve};
use crate::imports_path::{ImportKey, directory, resolve_root_key};
use crate::imports_span::anchor;
use crate::lexer::Token;
use crate::parse::{Parsed, parse_tokens};
use crate::read::Reader;
use crate::read_decl::header_kids;
use crate::structs::{self, StructDef, StructLayout, TopDecl};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Maximum distinct imported modules per compilation unit.
const MAX_MODULES: usize = 256;

/// One loaded imported module in topological post-order (dependencies first).
pub(crate) struct LoadedModule {
    pub(crate) path: PathBuf,
    pub(crate) key: ImportKey,
    pub(crate) manifest: Option<crate::manifest::Manifest>,
    pub(crate) display: String,
    pub(crate) root_span: Span,
    pub(crate) src: String,
    pub(crate) tokens: Vec<Token>,
    pub(crate) cst: Cst,
    pub(crate) deps: Vec<usize>,
    pub(crate) prefix: String,
    pub(crate) exports: HashSet<String>,
    pub(crate) own_aliases: HashMap<String, crate::type_alias::Alias>,
    pub(crate) closure: HashSet<usize>,
    pub(crate) own_const_fns: Vec<String>,
    pub(crate) own_consts: Vec<(String, crate::const_expr::ConstValue, Span)>,
    pub(crate) own_bad_consts: Vec<String>,
    pub(crate) own_types: Vec<(String, StructDef, Span)>,
    pub(crate) own_bad_types: Vec<String>,
    pub(crate) visible_layout: StructLayout,
}

/// Load the transitive import graph starting from `root_path` and
/// `root_imports`, returning loaded modules in topological post-order and any
/// load/parse/cycle errors.
pub(crate) fn load_graph(
    file: &FileContext<'_>,
    root_imports: &[crate::imports_alias::Import],
) -> (Vec<LoadedModule>, Vec<Diagnostic>) {
    let (modules, errors, _) = load_graph_snapshot(file, root_imports);
    (modules, errors)
}

pub(crate) fn load_graph_snapshot(
    file: &FileContext<'_>,
    root_imports: &[crate::imports_alias::Import],
) -> (
    Vec<LoadedModule>,
    Vec<Diagnostic>,
    crate::contracts::ImportSnapshot,
) {
    let from_dir = directory(file.path);
    let mut loader = Loader::new(file, from_dir, root_imports);
    loader.load_many(file, root_imports, None, "", None);
    let snapshot = crate::contracts::ImportSnapshot::from_loaded_with_sources(
        &loader.manifests.known,
        &loader.modules,
        &loader.sources,
    )
    .with_bad_manifests(loader.manifests.bad);
    (loader.modules, loader.errors, snapshot)
}

struct Loader {
    root_dir: PathBuf,
    modules: Vec<LoadedModule>,
    by_key: HashMap<(ImportKey, String), usize>,
    identity: Identity,
    sources: HashMap<ImportKey, Result<String, String>>,
    parsed: HashMap<ImportKey, Result<Parsed, Vec<Diagnostic>>>,
    manifests: ManifestState,
    visiting: Vec<(ImportKey, String)>,
    next_scope: usize,
    errors: Vec<Diagnostic>,
}

impl Loader {
    fn new(
        file: &FileContext<'_>,
        root_dir: &Path,
        root_imports: &[crate::imports_alias::Import],
    ) -> Self {
        let root_key = resolve_root_key(file.path);
        let root_label = file
            .path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| file.path.display().to_string());
        Loader {
            root_dir: root_dir.to_path_buf(),
            modules: Vec::new(),
            by_key: HashMap::new(),
            identity: Identity::new(file, root_dir, root_imports),
            sources: HashMap::new(),
            parsed: HashMap::new(),
            manifests: file.manifest_state(),
            visiting: vec![(root_key, root_label)],
            next_scope: 0,
            errors: Vec::new(),
        }
    }

    fn load_many(
        &mut self,
        file: &FileContext<'_>,
        imports: &[crate::imports_alias::Import],
        anchor_override: Option<Span>,
        prefix: &str,
        scope_id: Option<usize>,
    ) -> (Vec<usize>, Vec<usize>, crate::imports_alias::PrivateAliases) {
        let mut deps = Vec::new();
        let mut flat = Vec::new();
        let mut private_aliases = HashMap::new();
        for (raw, span, alias) in imports {
            let namespace = match (alias, scope_id) {
                (Some(a), Some(sid)) => format!("${sid}::{}::", a.text),
                (Some(a), None) => format!("{prefix}{}::", a.text),
                (None, _) => prefix.to_owned(),
            };
            let root_span = anchor_override.unwrap_or(*span);
            let shared = alias.is_some() && scope_id.is_some();
            if let Some(id) = self.load_one(file, raw, root_span, &namespace, shared) {
                if !deps.contains(&id) {
                    deps.push(id);
                }
                if alias.is_none() && !flat.contains(&id) {
                    flat.push(id);
                }
                if let (Some(a), true) = (alias, shared) {
                    let module = &self.modules[id];
                    private_aliases.insert(
                        a.text.clone(),
                        (module.prefix.clone(), module.exports.clone()),
                    );
                }
            }
        }
        (deps, flat, private_aliases)
    }

    fn load_one(
        &mut self,
        file: &FileContext<'_>,
        raw: &str,
        root_span: Span,
        prefix: &str,
        shared: bool,
    ) -> Option<usize> {
        let Target {
            path: target,
            display,
            key,
        } = match resolve(file, &self.root_dir, raw) {
            Ok(target) => target,
            Err(e) => {
                self.errors
                    .push(Diagnostic::new(Code::Import, root_span, e));
                return None;
            }
        };
        if let Some(pos) = self.visiting.iter().position(|(k, _)| k == &key) {
            let mut chain: Vec<&str> = self.visiting[pos..]
                .iter()
                .map(|(_, l)| l.as_str())
                .collect();
            chain.push(display.as_str());
            self.errors.push(Diagnostic::new(
                Code::Import,
                root_span,
                format!("import cycle: {}", chain.join(" -> ")),
            ));
            return None;
        }
        let namespace = match shared.then(|| self.identity.shared(&key)).flatten() {
            Some(Shared::Module(id)) => return Some(id),
            Some(Shared::Namespace(namespace)) => namespace,
            None => prefix.to_owned(),
        };
        let prefix = namespace.as_str();
        if let Some(&id) = self.by_key.get(&(key.clone(), prefix.to_owned())) {
            return Some(id);
        }
        if self.modules.len() + self.visiting.len() > MAX_MODULES {
            self.errors.push(Diagnostic::new(
                Code::Import,
                root_span,
                format!("program imports more than {MAX_MODULES} modules"),
            ));
            return None;
        }
        let src = match self.sources.get(&key) {
            Some(Ok(cached)) => cached.clone(),
            Some(Err(err)) => {
                self.errors.push(Diagnostic::new(
                    Code::Import,
                    root_span,
                    format!("cannot read imported file `{display}`: {err}"),
                ));
                return None;
            }
            None => match (file.read)(&target) {
                Ok(s) => {
                    self.sources.insert(key.clone(), Ok(s.clone()));
                    s
                }
                Err(e) => {
                    let msg = e.to_string();
                    self.errors.push(Diagnostic::new(
                        Code::Import,
                        root_span,
                        format!("cannot read imported file `{display}`: {msg}"),
                    ));
                    self.sources.insert(key.clone(), Err(msg));
                    return None;
                }
            },
        };
        let parsed = match self.parsed.get(&key) {
            Some(Ok(cached)) => cached.clone(),
            Some(Err(ds)) => {
                for d in ds {
                    self.errors
                        .push(anchor(d.clone(), &display, &src, root_span));
                }
                return None;
            }
            None => {
                recant_meter::charge(recant_meter::Unit::Parse, src.len() as u64);
                match parse_tokens(&src, true) {
                    Ok(parsed) => {
                        self.parsed.insert(key.clone(), Ok(parsed.clone()));
                        parsed
                    }
                    Err(ds) => {
                        for d in &ds {
                            self.errors
                                .push(anchor(d.clone(), &display, &src, root_span));
                        }
                        self.parsed.insert(key.clone(), Err(ds));
                        return None;
                    }
                }
            }
        };
        let child = match file
            .child_reusing(&target, &mut self.manifests)
            .and_then(|child| {
                let manifest = child.manifest.as_ref().filter(|m| {
                    file.manifest
                        .as_ref()
                        .is_none_or(|parent| parent.path() != m.path())
                });
                parsed.project_edition(manifest)?;
                Ok(child)
            }) {
            Ok(child) => child,
            Err(d) => {
                self.errors.push(anchor(d, &display, &src, root_span));
                return None;
            }
        };
        let (mut tokens, mut cst) = (parsed.tokens, parsed.tree);
        let sub_reader = Reader::new(&tokens);
        let sub_imports = match sub_reader.import_decls(&cst) {
            Ok(list) => list,
            Err(d) => {
                self.errors.push(anchor(d, &display, &src, root_span));
                return None;
            }
        };
        if let Err(d) = crate::imports_alias::check(&cst, &tokens, &sub_imports) {
            self.errors.push(anchor(d, &display, &src, root_span));
            return None;
        }
        self.visiting.push((key.clone(), display.clone()));
        let scope_id = self.next_scope;
        self.next_scope += 1;
        let (deps, flat, private_aliases) = self.load_many(
            &child,
            &sub_imports,
            Some(root_span),
            prefix,
            Some(scope_id),
        );
        self.visiting.pop();

        let id = self.modules.len();
        let mut exports = crate::imports_alias::exports(&cst, &tokens);
        for dep in &flat {
            exports.extend(self.modules[*dep].exports.iter().cloned());
        }
        if let Err(d) = crate::const_generics_check::export_collisions(&cst, &tokens, &exports) {
            self.errors.push(anchor(d, &display, &src, root_span));
            return None;
        }
        crate::imports_alias::qualify(&mut cst, &mut tokens, prefix, &exports, &private_aliases);
        let manifest = child.manifest;
        self.by_key.insert((key.clone(), prefix.to_owned()), id);
        if shared {
            self.identity.record(key.clone(), id);
        }
        self.modules.push(LoadedModule {
            path: target,
            key,
            manifest,
            display,
            root_span,
            src,
            tokens,
            cst,
            deps,
            prefix: prefix.to_owned(),
            exports,
            own_aliases: HashMap::new(),
            closure: HashSet::new(),
            own_const_fns: Vec::new(),
            own_consts: Vec::new(),
            own_bad_consts: Vec::new(),
            own_types: Vec::new(),
            own_bad_types: Vec::new(),
            visible_layout: StructLayout::default(),
        });
        Some(id)
    }
}

/// Resolve each imported module's own `const` and `struct` type definitions in
/// topological order and merge all exports into the root's initial layout.
pub(crate) fn resolve_module_decls(
    modules: &mut [LoadedModule],
    errors: &mut Vec<Diagnostic>,
) -> StructLayout {
    let mut reported_dups: HashSet<(usize, String)> = HashSet::new();
    for i in 0..modules.len() {
        let mut closure = HashSet::new();
        closure.insert(i);
        let deps = modules[i].deps.clone();
        for d in &deps {
            closure.extend(modules[*d].closure.iter().copied());
        }
        let mut ordered_deps: Vec<usize> = closure.iter().copied().filter(|&id| id != i).collect();
        ordered_deps.sort_unstable();

        let mut base = StructLayout::default();
        let mut origins: HashMap<String, String> = HashMap::new();
        let mut mod_errors = Vec::new();
        for &dep in &ordered_deps {
            merge_exports(
                dep,
                &modules[dep],
                &mut base,
                &mut origins,
                &mut reported_dups,
                &mut mod_errors,
            );
        }

        let module = &mut modules[i];
        let aliases =
            match crate::type_alias::prepare(&mut module.cst, &mut module.tokens, &mut base) {
                Ok(aliases) => aliases,
                Err(d) => {
                    errors.push(anchor(d, &module.display, &module.src, module.root_span));
                    continue;
                }
            };
        module.own_aliases = aliases
            .iter()
            .filter(|(name, _)| !base.aliases.contains_key(*name))
            .map(|(n, a)| (n.clone(), a.clone()))
            .collect();
        base.aliases = aliases;
        let reader = Reader::new(&modules[i].tokens);
        let mut module_decls = Vec::new();
        for d in header_kids(&modules[i].cst, Rule::Declaration) {
            match reader.top_decl(d) {
                Ok(td) => module_decls.push(td),
                Err(err) => mod_errors.push(err),
            }
        }
        if !module_decls
            .iter()
            .any(|d| matches!(d, TopDecl::ConstAssert(_)))
        {
            module_decls.retain(|d| {
                matches!(
                    d,
                    TopDecl::ConstFunction(_)
                        | TopDecl::Const { .. }
                        | TopDecl::StructDef { .. }
                        | TopDecl::EnumDef { .. }
                )
            });
        }
        let reserved = HashSet::new();
        let pre_consts: HashSet<String> = base.consts.keys().cloned().collect();
        let pre_bad: HashSet<String> = base.bad_consts.iter().cloned().collect();
        let pre_types: HashSet<String> = base.types.keys().cloned().collect();
        let pre_bad_types: HashSet<String> = base.bad_types.iter().cloned().collect();
        let (_, _, mut layout) =
            structs::build_decls(&module_decls, &reserved, base, &mut mod_errors);
        crate::const_word::validate_aliases(&layout, &mut mod_errors);
        crate::record_arrays::prepare_params(
            &modules[i].cst,
            &modules[i].tokens,
            &mut layout,
            &mut mod_errors,
        );

        let mut own_consts = Vec::new();
        let mut own_bad_consts = Vec::new();
        let mut own_types = Vec::new();
        let mut own_bad_types = Vec::new();
        for decl in &module_decls {
            match decl {
                TopDecl::Const { name, .. } => {
                    if !pre_consts.contains(&name.text)
                        && let Some(val) = layout.consts.get(&name.text)
                    {
                        own_consts.push((name.text.clone(), val.clone(), name.span));
                    } else if !pre_bad.contains(&name.text)
                        && layout.bad_consts.contains(&name.text)
                    {
                        own_bad_consts.push(name.text.clone());
                    }
                }
                TopDecl::StructDef { name, .. } | TopDecl::EnumDef { name, .. } => {
                    if !pre_types.contains(&name.text)
                        && let Some(def) = layout.types.get(&name.text)
                    {
                        own_types.push((name.text.clone(), def.clone(), name.span));
                    } else if !pre_bad_types.contains(&name.text)
                        && layout.bad_types.contains(&name.text)
                    {
                        own_bad_types.push(name.text.clone());
                    }
                }
                _ => {}
            }
        }

        let display = modules[i].display.clone();
        let src = modules[i].src.clone();
        let root_span = modules[i].root_span;
        for err in mod_errors {
            if err.span == root_span && err.message.starts_with("in imported file ") {
                errors.push(err);
            } else {
                errors.push(anchor(err, &display, &src, root_span));
            }
        }
        modules[i].closure = closure;
        modules[i].own_const_fns = module_decls
            .iter()
            .filter_map(|d| {
                if let TopDecl::ConstFunction(f) = d {
                    Some(f.name.text.clone())
                } else {
                    None
                }
            })
            .collect();
        modules[i].own_consts = own_consts;
        modules[i].own_bad_consts = own_bad_consts;
        modules[i].own_types = own_types;
        modules[i].own_bad_types = own_bad_types;
        let environment = std::sync::Arc::new(layout.clone());
        for function in layout.const_fns.values_mut() {
            if function.environment.is_none() {
                function.environment = Some(environment.clone());
            }
        }
        modules[i].visible_layout = layout;
    }

    let mut root_initial = StructLayout::default();
    let mut origins = HashMap::new();
    for (idx, m) in modules.iter().enumerate() {
        merge_exports(
            idx,
            m,
            &mut root_initial,
            &mut origins,
            &mut reported_dups,
            errors,
        );
    }
    root_initial
}
