//! Resolve imports on disk for the compiler and language server.

use crate::manifest::Manifest;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

const STDLIB: &str = "spec/lang/examples/scoped";

pub(crate) fn directory(file: &Path) -> &Path {
    file.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Resolve an import from a source file. Explicit relative paths are based
/// on the importing file. Package names come from its nearest manifest.
/// The standard library is selected by RECANT_STDLIB, then by a scoped
/// examples directory above the source, then by the compiler's checkout.
/// A selected standard library never falls back when a module is missing.
pub fn resolve_import(from: &Path, raw: &str) -> Result<PathBuf, String> {
    let dir = directory(from);
    let manifest = Manifest::discover(dir).map_err(|e| e.to_string())?;
    resolve(dir, manifest.as_ref(), raw)
}

pub(crate) fn resolve(
    dir: &Path,
    manifest: Option<&Manifest>,
    raw: &str,
) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("import path cannot be empty".into());
    }
    let relative = Path::new(raw);
    if relative.has_root() || matches!(relative.components().next(), Some(Component::Prefix(_))) {
        return Err(format!("import path {raw:?} must be relative"));
    }
    if let Some((name, suffix)) = raw.split_once('/') {
        let module = Path::new(suffix);
        if name == "std" {
            return within(&stdlib(dir, manifest)?, module, raw, false);
        }
        if let Some(project) = manifest
            && let Some(root) = project.dependencies.get(name)
        {
            return within(&project.root().join(root), module, raw, true);
        }
        if manifest.is_some() && !matches!(name, "." | "..") && !dir.join(relative).is_file() {
            return Err(format!(
                "unknown dependency {name:?} in import {raw:?}; declare it in recant.toml or use an explicit relative path"
            ));
        }
    }
    Ok(dir.join(relative))
}

fn stdlib(dir: &Path, manifest: Option<&Manifest>) -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("RECANT_STDLIB") {
        return Ok(path.into());
    }
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(STDLIB);
    let start = std::path::absolute(dir).map_err(|e| e.to_string())?;
    manifest
        .into_iter()
        .map(|m| m.root().join(STDLIB))
        .chain(start.ancestors().map(|p| p.join(STDLIB)))
        .chain(std::iter::once(checkout))
        .find(|p| p.is_dir())
        .ok_or_else(|| {
            format!(
                "cannot find the Recant standard library; set RECANT_STDLIB or provide {STDLIB}"
            )
        })
}

fn within(root: &Path, module: &Path, raw: &str, src_fallback: bool) -> Result<PathBuf, String> {
    if module.as_os_str().is_empty()
        || module.as_os_str().as_encoded_bytes().contains(&b'\\')
        || module
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "named import {raw:?} requires a path inside its module root"
        ));
    }
    let root = fs::canonicalize(root).map_err(|e| {
        format!(
            "cannot resolve import root {} for {raw:?}: {e}",
            root.display()
        )
    })?;
    if !root.is_dir() {
        return Err(format!(
            "import root {} for {raw:?} is not a directory",
            root.display()
        ));
    }
    let primary = root.join(module);
    let candidate = match fs::symlink_metadata(&primary) {
        Err(e) if src_fallback && e.kind() == io::ErrorKind::NotFound => {
            root.join("src").join(module)
        }
        _ => primary,
    };
    let target = fs::canonicalize(&candidate).map_err(|e| {
        format!(
            "cannot resolve named import {raw:?} at {}: {e}",
            candidate.display()
        )
    })?;
    if !target.starts_with(&root) {
        return Err(format!(
            "named import {raw:?} escapes its module root {}",
            root.display()
        ));
    }
    Ok(target)
}
