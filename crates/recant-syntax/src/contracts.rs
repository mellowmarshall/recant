#![doc = "Parse and check procedure contracts and attributes."]
use recant_ast::ast::Name;
use recant_ast::check::check;
use recant_ast::contracts::{Contract, Contracted, Loops, ProcBudget, Region};
use recant_ast::diag::Diagnostic;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[doc = "Captured source texts of imported modules loaded during one parse."]
#[derive(Debug, Default, Clone)]
pub struct ImportSnapshot {
    by_path: HashMap<PathBuf, String>,
    by_key: HashMap<PathBuf, String>,
}

impl ImportSnapshot {
    pub(crate) fn from_entries(
        entries: impl IntoIterator<Item = (PathBuf, PathBuf, String)>,
    ) -> Self {
        let mut by_path = HashMap::new();
        let mut by_key = HashMap::new();
        for (path, key, src) in entries {
            by_path.insert(path, src.clone());
            by_key.insert(key, src);
        }
        Self { by_path, by_key }
    }

    #[doc = "Read `path` from the captured snapshot, falling back to the filesystem if absent."]
    pub fn read(&self, path: &Path) -> std::io::Result<String> {
        if let Some(src) = self.by_path.get(path) {
            return Ok(src.clone());
        }
        if let Some(src) = self.by_key.get(&crate::imports_load::normalize_key(path)) {
            return Ok(src.clone());
        }
        std::fs::read_to_string(path)
    }
}

#[doc = "Result of capturing a tagged host layout during a single parse."]
pub type CapturedLayout = Result<crate::host_layout::Layout, Vec<Diagnostic>>;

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
}

impl Found {
    pub(crate) fn with_parsed(
        mut self,
        imports: ImportSnapshot,
        mut host: Option<CapturedLayout>,
    ) -> Self {
        if let Some(Ok(layout)) = &mut host {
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
        self.imported_sources = imports;
        self.host_layout = host;
        self
    }
}

/// Parse and check `src`, keeping its contracts: [`crate::parse_checked`]
/// and what it erases.
pub fn parse(src: &str) -> Result<Contracted, Vec<Diagnostic>> {
    let (program, found, edition) = crate::parse::parse_contracted(src)?;
    check(&program)?;
    Ok(Contracted {
        program,
        edition,
        contracts: found.list,
        denied: found.denied,
        budgets: found.budgets,
        origins: found.origins,
        borrows: found.borrows,
        declared: found.declared,
        enum_tags: found.enum_tags,
        arrays: found.arrays,
        loops: found.loops,
    })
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

fn finish_layout_parse(
    (program, found, edition): (recant_ast::ast::Program, Found, &'static str),
) -> Result<(Contracted, Option<CapturedLayout>, ImportSnapshot), Vec<Diagnostic>> {
    check(&program)?;
    let imports = found.imported_sources;
    let layout = found.host_layout;
    let contracted = Contracted {
        program,
        edition,
        contracts: found.list,
        denied: found.denied,
        budgets: found.budgets,
        origins: found.origins,
        borrows: found.borrows,
        declared: found.declared,
        enum_tags: found.enum_tags,
        arrays: found.arrays,
        loops: found.loops,
    };
    Ok((contracted, layout, imports))
}

/// Parse and check a file, reading imported text through the supplied reader.
/// Import paths and manifests are resolved on disk. Editors can supply open
/// buffers at the resolved paths.
pub fn parse_file_with(
    path: &Path,
    src: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
) -> Result<Contracted, Vec<Diagnostic>> {
    let (program, found, edition) = crate::parse::parse_file_with(path, src, read)?;
    check(&program)?;
    Ok(Contracted {
        program,
        edition,
        contracts: found.list,
        denied: found.denied,
        budgets: found.budgets,
        origins: found.origins,
        borrows: found.borrows,
        declared: found.declared,
        enum_tags: found.enum_tags,
        arrays: found.arrays,
        loops: found.loops,
    })
}
