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
}

impl Found {
    pub(crate) fn with_imports(mut self, imports: ImportSnapshot) -> Self {
        self.imported_sources = imports;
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
    let (program, found, edition) = crate::parse::parse_file_contracted(path, src)?;
    check(&program)?;
    let imports = found.imported_sources;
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
    Ok((contracted, imports))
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
