//! Identity of an imported file for [`crate::imports_load`] (#2150): the
//! file that an import names, the name of that file in messages, and the one
//! loaded module of each file that a module imports under a private alias.

use crate::file_context::FileContext;
use crate::imports_alias::Import;
use crate::imports_path::{
    ImportKey, directory, resolve_import_key, resolve_with_mode, resolve_with_mode_probes,
};
use crate::imports_within::ResolveProbes;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// One resolved import: the target file, its display path and its key.
pub(crate) struct Target {
    pub(crate) path: PathBuf,
    pub(crate) display: String,
    pub(crate) key: ImportKey,
}

/// Resolve the import `raw` of `file`, with the display path of the target
/// relative to `root_dir`.
pub(crate) fn resolve(
    file: &FileContext<'_>,
    root_dir: &Path,
    raw: &str,
) -> Result<Target, String> {
    let from_dir = directory(file.path);
    let has_virtual = |p: &Path| file.has_virtual.is_some_and(|check| check(p));
    let path = resolve_with_mode(
        from_dir,
        file.manifest.as_ref(),
        raw,
        &has_virtual,
        file.offline,
    )?;
    let display = if path == from_dir.join(raw) {
        display_rel(root_dir, &path, raw)
    } else {
        raw.to_owned()
    };
    let key = resolve_import_key(&path);
    Ok(Target { path, display, key })
}

pub(crate) fn resolve_probed(
    file: &FileContext<'_>,
    root_dir: &Path,
    raw: &str,
    probes: &mut ResolveProbes,
) -> Result<Target, String> {
    let from_dir = directory(file.path);
    let has_virtual = |p: &Path| file.has_virtual.is_some_and(|check| check(p));
    let path = resolve_with_mode_probes(
        from_dir,
        file.manifest.as_ref(),
        raw,
        &has_virtual,
        file.offline,
        probes,
    )?;
    let display = if path == from_dir.join(raw) {
        display_rel(root_dir, &path, raw)
    } else {
        raw.to_owned()
    };
    let key = resolve_import_key(&path);
    Ok(Target { path, display, key })
}

/// Format `target` as a clean normalized display path relative to `root_dir`
/// (with `/` separators) so files with the same basename in different
/// directories and multi-hop cycle chains stay unambiguous.
fn display_rel(root_dir: &Path, target: &Path, fallback: &str) -> String {
    let norm = |p: &Path| -> PathBuf {
        let mut out = PathBuf::new();
        for comp in p.components() {
            match comp {
                Component::CurDir => {}
                Component::ParentDir => {
                    if !matches!(
                        out.components().next_back(),
                        None | Some(Component::ParentDir)
                    ) {
                        out.pop();
                    } else {
                        out.push(comp.as_os_str());
                    }
                }
                other => out.push(other.as_os_str()),
            }
        }
        out
    };
    let rel = target
        .strip_prefix(root_dir)
        .map(norm)
        .unwrap_or_else(|_| norm(target));
    let s = rel.to_string_lossy().replace('\\', "/");
    if s.is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

/// Where a module's aliased import of a file goes.
pub(crate) enum Shared {
    /// Load or reuse the file in this namespace of the root.
    Namespace(String),
    /// Reuse this module, already loaded for the file.
    Module(usize),
}

/// The namespace of each file that the root imports, and the first module
/// that a module's aliased import loaded for each other file.
pub(crate) struct Identity {
    root: HashMap<ImportKey, String>,
    loaded: HashMap<ImportKey, usize>,
}

impl Identity {
    /// Record the namespace of each import of the root `file`: `alias::` for
    /// an aliased import and the empty namespace for an import with no
    /// alias. If the root imports one file two times, the first import in
    /// source order gives the namespace.
    pub(crate) fn new(file: &FileContext<'_>, root_dir: &Path, imports: &[Import]) -> Self {
        let mut root = HashMap::new();
        for (raw, _, alias) in imports {
            if let Ok(target) = resolve(file, root_dir, raw) {
                root.entry(target.key).or_insert_with(|| {
                    alias
                        .as_ref()
                        .map_or_else(String::new, |a| format!("{}::", a.text))
                });
            }
        }
        Identity {
            root,
            loaded: HashMap::new(),
        }
    }

    /// The target of a module's aliased import of `key`, if the file is
    /// imported by the root or an aliased import of a module loaded it.
    pub(crate) fn shared(&self, key: &ImportKey) -> Option<Shared> {
        if let Some(namespace) = self.root.get(key) {
            return Some(Shared::Namespace(namespace.clone()));
        }
        self.loaded.get(key).map(|&id| Shared::Module(id))
    }

    /// Record `id`, which a module's aliased import loaded, as the module
    /// of `key` if the file has none yet. A module that an import with no
    /// alias loaded is not recorded: it is a copy in the importer's prefix.
    pub(crate) fn record(&mut self, key: ImportKey, id: usize) {
        self.loaded.entry(key).or_insert(id);
    }
}
