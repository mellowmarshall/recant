#![doc = "Parse and check procedure contracts and attributes."]
use crate::contracts_parse::{
    finish_layout_parse, finish_parsed_file, pack_parsed_file, parse_file_configured_with_maps,
};
use crate::imports_path::{ImportKey, ends_with_dir_marker, resolve_import_key};
use recant_ast::ast::Name;
use recant_ast::check::check;
use recant_ast::contracts::{Contract, Contracted, Loops, ProcBudget, Region};
use recant_ast::diag::Diagnostic;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[doc = "Captured source texts and manifests of imported modules loaded during one parse."]
#[derive(Debug, Default, Clone)]
pub struct ImportSnapshot {
    by_path: HashMap<PathBuf, String>,
    by_key: HashMap<PathBuf, String>,
    read_errors: HashMap<PathBuf, String>,
    existing_errors: HashMap<PathBuf, String>,
    missing_errors: HashMap<PathBuf, String>,
    manifests: Vec<crate::manifest::Manifest>,
    bad_manifests: HashMap<PathBuf, crate::manifest::Error>,
    probed_absent: HashSet<PathBuf>,
    probed_links: Vec<(PathBuf, PathBuf)>,
    untracked_import_error: bool,
}

impl ImportSnapshot {
    pub(crate) fn from_loaded(
        file_known: &[crate::manifest::Manifest],
        modules: &[crate::imports_load::LoadedModule],
    ) -> Self {
        Self::from_loaded_with_sources(file_known, modules, &HashMap::new())
    }

    pub(crate) fn from_loaded_with_sources(
        file_known: &[crate::manifest::Manifest],
        modules: &[crate::imports_load::LoadedModule],
        sources: &HashMap<ImportKey, Result<String, String>>,
    ) -> Self {
        let mut by_path = HashMap::new();
        let mut by_key = HashMap::new();
        let mut read_errors = HashMap::new();
        let mut existing_errors = HashMap::new();
        let mut missing_errors = HashMap::new();
        let mut manifests = file_known.to_vec();
        for (key, res) in sources {
            match (key, res) {
                (ImportKey::Existing(path) | ImportKey::Missing(path), Ok(src)) => {
                    by_key.insert(path.clone(), src.clone());
                }
                (ImportKey::Existing(path), Err(err)) => {
                    read_errors.insert(path.clone(), err.clone());
                    existing_errors.insert(path.clone(), err.clone());
                }
                (ImportKey::Missing(path), Err(err)) if !path.exists() => {
                    read_errors.insert(path.clone(), err.clone());
                    missing_errors.insert(path.clone(), err.clone());
                }
                _ => {}
            }
        }
        for m in modules {
            by_path.insert(m.path.clone(), m.src.clone());
            if let ImportKey::Existing(path) | ImportKey::Missing(path) = &m.key {
                by_key.insert(path.clone(), m.src.clone());
            }
            if let Some(manifest) = &m.manifest
                && !manifests.iter().any(|k| k.path() == manifest.path())
            {
                manifests.push(manifest.clone());
            }
        }
        Self {
            by_path,
            by_key,
            read_errors,
            existing_errors,
            missing_errors,
            manifests,
            bad_manifests: HashMap::new(),
            probed_absent: HashSet::new(),
            probed_links: Vec::new(),
            untracked_import_error: false,
        }
    }

    pub(crate) fn with_bad_manifests(
        mut self,
        bad_manifests: HashMap<PathBuf, crate::manifest::Error>,
    ) -> Self {
        self.bad_manifests = bad_manifests;
        self
    }

    pub(crate) fn with_probes(
        mut self,
        absent: Vec<PathBuf>,
        links: Vec<(PathBuf, PathBuf)>,
        untracked_import_error: bool,
    ) -> Self {
        self.probed_absent.extend(absent);
        self.probed_links = links;
        self.untracked_import_error = untracked_import_error;
        self
    }

    #[doc = "Candidate paths probed during import resolution that were absent on disk."]
    pub fn probed_absent(&self) -> &HashSet<PathBuf> {
        &self.probed_absent
    }

    #[doc = "Logical-to-canonical symlink hops observed during import resolution."]
    pub fn probed_links(&self) -> &[(PathBuf, PathBuf)] {
        &self.probed_links
    }

    #[doc = "Whether an import resolution error occurred without an associated absent-path probe."]
    pub fn has_untracked_import_error(&self) -> bool {
        self.untracked_import_error
    }

    #[doc = "All manifests loaded during this parse, for reuse without re-reading `recant.toml`."]
    pub fn manifests(&self) -> &[crate::manifest::Manifest] {
        &self.manifests
    }

    #[doc = "Manifest discovery failures recorded during this parse, keyed by manifest path."]
    pub fn bad_manifests(&self) -> &HashMap<PathBuf, crate::manifest::Error> {
        &self.bad_manifests
    }

    #[doc = "Imported source texts keyed by resolved path."]
    pub fn by_path(&self) -> &HashMap<PathBuf, String> {
        &self.by_path
    }

    #[doc = "Imported source texts keyed by canonical or virtual path."]
    pub fn by_key(&self) -> &HashMap<PathBuf, String> {
        &self.by_key
    }

    #[doc = "Imported source read errors keyed by canonical or virtual path."]
    pub fn read_errors(&self) -> &HashMap<PathBuf, String> {
        &self.read_errors
    }

    #[doc = "Imported source read errors recorded for existing paths, keyed by canonical path."]
    pub fn existing_read_errors(&self) -> &HashMap<PathBuf, String> {
        &self.existing_errors
    }

    #[doc = "Imported source read errors recorded for missing paths, keyed by normalized path."]
    pub fn missing_read_errors(&self) -> &HashMap<PathBuf, String> {
        &self.missing_errors
    }

    pub(crate) fn merge(&mut self, other: Self) {
        for (path, src) in other.by_path {
            self.by_path.entry(path).or_insert(src);
        }
        for (key, src) in other.by_key {
            self.by_key.entry(key).or_insert(src);
        }
        for (key, err) in other.read_errors {
            self.read_errors.entry(key).or_insert(err);
        }
        for (key, err) in other.existing_errors {
            self.existing_errors.entry(key).or_insert(err);
        }
        for (key, err) in other.missing_errors {
            self.missing_errors.entry(key).or_insert(err);
        }
        for m in other.manifests {
            if !self.manifests.iter().any(|k| k.path() == m.path()) {
                self.manifests.push(m);
            }
        }
        for (path, err) in other.bad_manifests {
            self.bad_manifests.entry(path).or_insert(err);
        }
        self.probed_absent.extend(other.probed_absent);
        self.probed_links.extend(other.probed_links);
        self.untracked_import_error |= other.untracked_import_error;
    }

    pub(crate) fn lookup(&self, path: &Path) -> Option<std::io::Result<String>> {
        if ends_with_dir_marker(path) {
            return None;
        }
        if let Some(src) = self.by_path.get(path) {
            return Some(Ok(src.clone()));
        }
        match resolve_import_key(path) {
            ImportKey::Existing(key) => {
                self.by_key
                    .get(&key)
                    .map(|src| Ok(src.clone()))
                    .or_else(|| {
                        self.existing_errors
                            .get(&key)
                            .map(|err| Err(std::io::Error::other(err.clone())))
                    })
            }
            ImportKey::Missing(key) if !key.exists() => self
                .by_key
                .get(&key)
                .map(|src| Ok(src.clone()))
                .or_else(|| {
                    self.missing_errors
                        .get(&key)
                        .map(|err| Err(std::io::Error::other(err.clone())))
                }),
            ImportKey::Missing(_) | ImportKey::DirMarker(_) => None,
        }
    }

    #[doc = "Read `path` from the captured snapshot, falling back to the filesystem if absent."]
    pub fn read(&self, path: &Path) -> std::io::Result<String> {
        self.lookup(path)
            .unwrap_or_else(|| std::fs::read_to_string(path))
    }
}

#[doc = "Result of capturing a tagged host layout during a single parse."]
pub type CapturedLayout = Result<crate::host_layout::Layout, Vec<Diagnostic>>;

pub(crate) struct CapturedHost {
    pub(crate) layout: CapturedLayout,
    pub(crate) typed_consts: Vec<crate::const_typed::TypedConst>,
}

/// What one reading finds: the declared store words (before the slots),
/// the contracts, the procedures under `#[deny(thermodynamic_loss)]` and
/// the `#[budget(...)]` limits ([`crate::attrs`]).
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) borrows: crate::borrow::Borrows,
    pub(crate) declared: usize,
    pub(crate) enum_tags: Vec<(usize, u32)>,
    pub(crate) arrays: Vec<Region>,
    pub(crate) list: Vec<Contract>,
    pub(crate) denied: Vec<Name>,
    pub(crate) budgets: Vec<ProcBudget>,
    pub(crate) origins: HashMap<String, String>,
    pub(crate) loops: Loops,
    pub(crate) imported_sources: ImportSnapshot,
    pub(crate) host_layout: Option<CapturedLayout>,
    pub(crate) typed_consts: Vec<crate::const_typed::TypedConst>,
    pub(crate) capture_doc: bool,
    pub(crate) doc_consts: BTreeMap<String, String>,
    pub(crate) doc_types: HashSet<String>,
    pub(crate) doc_surface: Option<crate::doc_surface::DocSurface>,
}

impl Found {
    pub(crate) fn with_parsed(
        mut self,
        imports: ImportSnapshot,
        host: Option<CapturedHost>,
    ) -> Self {
        self.imported_sources = imports;
        if let Some(mut captured) = host {
            if let Ok(layout) = &mut captured.layout {
                for region in &self.arrays {
                    if !layout
                        .arrays
                        .iter()
                        .any(|(name, _, _)| name == &region.name)
                    {
                        layout
                            .arrays
                            .push((region.name.clone(), region.base, region.len));
                    }
                }
                layout.arrays.sort_by_key(|a| a.1);
            }
            self.host_layout = Some(captured.layout);
            self.typed_consts = captured.typed_consts;
        }
        self
    }
}

/// Parse and check `src`, keeping its contracts: [`crate::parse_checked`]
/// and what it erases.
pub fn parse(src: &str) -> Result<Contracted, Vec<Diagnostic>> {
    Ok(finish_parsed_file(crate::parse::parse_contracted(src)?)?.contracted)
}

/// Parse and check `src` as the file at `path` (resolving project imports),
/// keeping its contracts and attributes.
pub fn parse_file(path: &Path, src: &str) -> Result<Contracted, Vec<Diagnostic>> {
    parse_file_with(path, src, &|path| std::fs::read_to_string(path))
}

#[doc = "Parse and check `src` as `path`, returning both the checked program and a snapshot of all loaded imports."]
pub fn parse_file_snapshot(
    path: &Path,
    src: &str,
) -> Result<(Contracted, ImportSnapshot), Vec<Diagnostic>> {
    let (contracted, _, imports) = parse_file_with_layout(path, src, false)?;
    Ok((contracted, imports))
}

#[doc = "Parse and check `src` as `path`, returning the checked program, optional single-pass tagged host layout, and loaded import snapshot."]
pub fn parse_file_with_layout(
    path: &Path,
    src: &str,
    with_layout: bool,
) -> Result<
    (
        Contracted,
        Option<crate::host_layout::Layout>,
        ImportSnapshot,
    ),
    Vec<Diagnostic>,
> {
    let (contracted, layout, imports) = parse_file_with_layout_result(path, src, with_layout)?;
    Ok((contracted, layout.and_then(Result::ok), imports))
}

#[doc = "Parse and check `src` as `path`, preserving host-layout capture diagnostics alongside the checked program and loaded import snapshot."]
pub fn parse_file_with_layout_result(
    path: &Path,
    src: &str,
    with_layout: bool,
) -> Result<(Contracted, Option<CapturedLayout>, ImportSnapshot), Vec<Diagnostic>> {
    finish_layout_parse(crate::parse::parse_file_contracted_layout(
        path,
        src,
        with_layout,
    )?)
}

#[doc = "Parse and check `src` as `path` using a pre-validated optional manifest, preserving host-layout diagnostics and loaded imports."]
pub fn parse_file_with_layout_manifest(
    path: &Path,
    src: &str,
    with_layout: bool,
    manifest: Option<crate::manifest::Manifest>,
) -> Result<(Contracted, Option<CapturedLayout>, ImportSnapshot), Vec<Diagnostic>> {
    finish_layout_parse(crate::parse::parse_file_contracted_layout_manifest(
        path,
        src,
        with_layout,
        Some(manifest),
    )?)
}

#[doc = "Single-pass checked parse output for host binding generation."]
pub struct BindgenParsed {
    #[doc = "Checked program and extracted contracts/attributes."]
    pub contracted: Contracted,
    #[doc = "Single-pass C++-ordered tagged host layout."]
    pub host_layout: Option<CapturedLayout>,
    #[doc = "Root module's host-exportable constants, populated when requested."]
    pub typed_consts: Vec<crate::const_typed::TypedConst>,
    #[doc = "Snapshot of all imported sources and manifests loaded during the parse."]
    pub imports: ImportSnapshot,
}

#[doc = "Parse and check `src` as `path` in one pass for host binding generation."]
pub fn parse_file_for_bindgen(
    path: &Path,
    src: &str,
    capture_consts: bool,
) -> Result<BindgenParsed, Vec<Diagnostic>> {
    parse_file_for_bindgen_with(path, src, capture_consts, &|p| std::fs::read_to_string(p))
}

#[doc = "Parse and check `src` as `path` in one pass for host binding generation, reading imports with `read`."]
pub fn parse_file_for_bindgen_with(
    path: &Path,
    src: &str,
    capture_consts: bool,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
) -> Result<BindgenParsed, Vec<Diagnostic>> {
    let (program, mut found, edition) =
        crate::parse::parse_file_contracted_bindgen(path, src, capture_consts, read)?;
    check(&program)?;
    let typed_consts = std::mem::take(&mut found.typed_consts);
    let parsed = pack_parsed_file(program, found, edition);
    Ok(BindgenParsed {
        contracted: parsed.contracted,
        host_layout: parsed.host_layout,
        typed_consts,
        imports: parsed.imports,
    })
}

#[doc = "Options for a single-pass file parse with custom import reader, optional virtual-overlay check, cached manifests, optional layout/doc capture, and optional library stub."]
pub struct ParseFileOptions<'a> {
    #[doc = "Reader invoked for imported `.rc` files."]
    pub read: &'a (dyn Fn(&Path) -> std::io::Result<String> + Sync),
    #[doc = "Optional predicate identifying virtual overlay paths absent on disk."]
    pub has_virtual: Option<&'a (dyn Fn(&Path) -> bool + Sync)>,
    #[doc = "Optional pre-validated manifest for the root file (`Some(None)` means no manifest)."]
    pub manifest: Option<Option<crate::manifest::Manifest>>,
    #[doc = "Already-loaded manifests to reuse when resolving imported modules."]
    pub known_manifests: &'a [crate::manifest::Manifest],
    #[doc = "Whether to capture the tagged host layout during the parse."]
    pub capture_layout: bool,
    #[doc = "Whether to capture the concrete tree, constants, and type tags for documentation."]
    pub capture_doc: bool,
    #[doc = "Optional synthetic entry stub retried when the root file omits `main`."]
    pub library_stub: Option<&'a str>,
    #[doc = "When true, preserve the unstubbed diagnostics if the stub retry also fails."]
    pub keep_orig_err: bool,
}

#[doc = "Diagnostics plus any imported sources/manifests loaded before [`parse_file_configured`] failed."]
pub struct ParseFileError {
    #[doc = "Compiler diagnostics explaining why parsing or checking failed."]
    pub diagnostics: Vec<Diagnostic>,
    #[doc = "Imported sources and manifests loaded before the failure, for cache reuse."]
    pub imports: ImportSnapshot,
}

#[doc = "Result of [`parse_file_configured`]."]
pub struct ParsedFile {
    #[doc = "Checked program and extracted contracts/attributes."]
    pub contracted: Contracted,
    #[doc = "Optional single-pass tagged host layout."]
    pub host_layout: Option<CapturedLayout>,
    #[doc = "Optional single-pass documentation surface."]
    pub doc_surface: Option<crate::doc_surface::DocSurface>,
    #[doc = "Snapshot of all imported sources and manifests loaded during the parse."]
    pub imports: ImportSnapshot,
    #[doc = "Whether `library_stub` was appended to satisfy entry checking."]
    pub used_stub: bool,
}

#[doc = "Parse and check `src` as `path` using [`ParseFileOptions`], retrying with `library_stub` and cached imports/manifests if `src` fails."]
pub fn parse_file_configured(
    path: &Path,
    src: &str,
    opts: &ParseFileOptions<'_>,
) -> Result<ParsedFile, Box<ParseFileError>> {
    parse_file_configured_with_maps(path, src, opts, None, None)
}

#[doc = "Parse and check `src` as `path` using [`ParseFileOptions`] while borrowing shared valid and failed manifest caches in O(1)."]
pub fn parse_file_configured_cached(
    path: &Path,
    src: &str,
    opts: &ParseFileOptions<'_>,
    shared_manifests: &HashMap<PathBuf, crate::manifest::Manifest>,
    shared_bad_manifests: &HashMap<PathBuf, crate::manifest::Error>,
) -> Result<ParsedFile, Box<ParseFileError>> {
    parse_file_configured_with_maps(
        path,
        src,
        opts,
        Some(shared_manifests),
        Some(shared_bad_manifests),
    )
}

/// Parse and check a file, reading imported text through the supplied reader.
/// Import paths and manifests are resolved on disk. Editors can supply open
/// buffers at the resolved paths.
pub fn parse_file_with(
    path: &Path,
    src: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
) -> Result<Contracted, Vec<Diagnostic>> {
    Ok(finish_parsed_file(crate::parse::parse_file_with(path, src, read)?)?.contracted)
}

#[doc = "Parse and check a file offline using the supplied import reader without network fetches or lockfile writes."]
pub fn parse_file_with_offline(
    path: &Path,
    src: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
) -> Result<Contracted, Vec<Diagnostic>> {
    Ok(finish_parsed_file(crate::parse::parse_file_with_offline(path, src, read)?)?.contracted)
}
