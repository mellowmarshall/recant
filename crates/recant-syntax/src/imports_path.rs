//! Resolve imports on disk for the compiler and language server.

use crate::imports_within::{ResolveProbes, within_probes};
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
/// examples directory above the source or current working directory, then by
/// the compiler's checkout.
/// A selected standard library never falls back when a module is missing.
pub fn resolve_import(from: &Path, raw: &str) -> Result<PathBuf, String> {
    let dir = directory(from);
    let manifest = Manifest::discover(dir).map_err(|e| e.to_string())?;
    resolve(dir, manifest.as_ref(), raw)
}

#[doc = "Resolve an import from `from` using a pre-validated optional manifest without re-reading `recant.toml`."]
pub fn resolve_import_with_manifest(
    from: &Path,
    manifest: Option<&Manifest>,
    raw: &str,
) -> Result<PathBuf, String> {
    resolve(directory(from), manifest, raw)
}

#[doc = "Resolve an import from `from` using a pre-validated optional manifest and a virtual-file overlay predicate."]
pub fn resolve_import_with_manifest_overlay(
    from: &Path,
    manifest: Option<&Manifest>,
    raw: &str,
    has_virtual: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    resolve_with(directory(from), manifest, raw, has_virtual)
}

pub(crate) fn resolve(
    dir: &Path,
    manifest: Option<&Manifest>,
    raw: &str,
) -> Result<PathBuf, String> {
    resolve_with(dir, manifest, raw, &|_| false)
}

pub(crate) fn resolve_with(
    dir: &Path,
    manifest: Option<&Manifest>,
    raw: &str,
    has_virtual: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    let mut probes = ResolveProbes::default();
    resolve_with_probes(dir, manifest, raw, has_virtual, &mut probes)
}

pub(crate) fn resolve_with_probes(
    dir: &Path,
    manifest: Option<&Manifest>,
    raw: &str,
    has_virtual: &dyn Fn(&Path) -> bool,
    probes: &mut ResolveProbes,
) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("import path cannot be empty".into());
    }
    let relative = Path::new(raw);
    if relative.has_root() || matches!(relative.components().next(), Some(Component::Prefix(_))) {
        return Err(format!("import path {raw:?} must be relative"));
    }
    let candidate = resolve_relative(dir, relative);
    if let Some((name, suffix)) = raw.split_once('/') {
        let module = Path::new(suffix);
        if name == "std" {
            return within_probes(
                &stdlib(dir, manifest)?,
                module,
                raw,
                false,
                has_virtual,
                probes,
            );
        }
        if let Some(project) = manifest
            && let Some(root) = project.dependencies.get(name)
        {
            return within_probes(
                &project.root().join(root),
                module,
                raw,
                true,
                has_virtual,
                probes,
            );
        }
        if manifest.is_some()
            && !matches!(name, "." | "..")
            && (ends_with_dir_marker(relative)
                || (!candidate.is_file() && !has_virtual(&candidate)))
        {
            if !ends_with_dir_marker(relative)
                && fs::symlink_metadata(&candidate)
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                probes.absent.push(absolutize(&candidate));
            }
            return Err(format!(
                "unknown dependency {name:?} in import {raw:?}; declare it in recant.toml or use an explicit relative path"
            ));
        }
    }
    if ends_with_dir_marker(relative) || matches!(raw, "." | "..") {
        return Err(format!(
            "import path {raw:?} must name a file, not a directory"
        ));
    }
    Ok(candidate)
}

fn is_traversable_dir(path: &Path) -> bool {
    path.is_dir() && fs::metadata(path.join(".")).is_ok_and(|m| m.is_dir())
}

pub(crate) fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn walk_components(
    cur: &mut PathBuf,
    path: &Path,
    virtual_depth: &mut usize,
    traversable: &mut bool,
    allow_virtual: bool,
) {
    for comp in path.components() {
        match comp {
            Component::CurDir => {
                if !*traversable && *virtual_depth == 0 {
                    cur.push(comp.as_os_str());
                }
            }
            Component::ParentDir => {
                if *virtual_depth > 0 {
                    cur.pop();
                    *virtual_depth -= 1;
                } else if *traversable {
                    cur.pop();
                } else {
                    cur.push(comp.as_os_str());
                }
            }
            Component::RootDir | Component::Prefix(_) => cur.push(comp.as_os_str()),
            Component::Normal(part) => {
                cur.push(part);
                if *virtual_depth > 0 {
                    if allow_virtual {
                        *virtual_depth += 1;
                    } else {
                        *virtual_depth = 0;
                        *traversable = false;
                    }
                } else if *traversable {
                    match fs::metadata(&*cur).and_then(|_| fs::canonicalize(&*cur)) {
                        Ok(canon) => {
                            *traversable = is_traversable_dir(&canon);
                            *cur = canon;
                        }
                        Err(_) => {
                            if allow_virtual
                                && fs::symlink_metadata(&*cur)
                                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                            {
                                *virtual_depth = 1;
                            } else {
                                *traversable = false;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn resolve_relative(dir: &Path, relative: &Path) -> PathBuf {
    if dir.is_dir() {
        return dir.join(relative);
    }
    resolve_virtual_relative(dir, relative)
}

fn resolve_virtual_relative(dir: &Path, relative: &Path) -> PathBuf {
    let mut cur = PathBuf::new();
    let mut virtual_depth = 0usize;
    let mut traversable = true;
    walk_components(
        &mut cur,
        &absolutize(dir),
        &mut virtual_depth,
        &mut traversable,
        true,
    );
    walk_components(
        &mut cur,
        relative,
        &mut virtual_depth,
        &mut traversable,
        false,
    );
    if ends_with_dir_marker(relative) {
        let mut os = cur.into_os_string();
        let bytes = relative.as_os_str().as_encoded_bytes();
        if bytes.ends_with(b"/.") || bytes.ends_with(b"\\.") {
            os.push("/.");
        } else {
            os.push("/");
        }
        return PathBuf::from(os);
    }
    cur
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ImportKey {
    Existing(PathBuf),
    Missing(PathBuf),
    DirMarker(PathBuf),
}

pub(crate) fn ends_with_dir_marker(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/")
        || bytes.ends_with(b"/.")
        || (cfg!(windows) && (bytes.ends_with(b"\\") || bytes.ends_with(b"\\.")))
}

pub(crate) fn resolve_import_key(path: &Path) -> ImportKey {
    let dir_marker = ends_with_dir_marker(path);
    if !dir_marker
        && fs::metadata(path).is_ok()
        && let Ok(canon) = fs::canonicalize(path)
    {
        return ImportKey::Existing(canon);
    }
    let mut cur = PathBuf::new();
    let mut virtual_depth = 0usize;
    let mut traversable = true;
    walk_components(
        &mut cur,
        &absolutize(path),
        &mut virtual_depth,
        &mut traversable,
        false,
    );
    if dir_marker {
        ImportKey::DirMarker(cur)
    } else {
        ImportKey::Missing(cur)
    }
}

pub(crate) fn resolve_root_key(path: &Path) -> ImportKey {
    let dir = directory(path);
    if is_traversable_dir(dir) {
        return resolve_import_key(path);
    }
    match path.file_name() {
        Some(name) => resolve_import_key(&resolve_virtual_relative(dir, Path::new(name))),
        None => resolve_import_key(path),
    }
}

pub(crate) fn resolve_virtual_path(path: &Path) -> PathBuf {
    if !ends_with_dir_marker(path)
        && fs::metadata(path).is_ok()
        && let Ok(canon) = fs::canonicalize(path)
    {
        return canon;
    }
    let mut cur = PathBuf::new();
    let mut virtual_depth = 0usize;
    let mut traversable = true;
    walk_components(
        &mut cur,
        &absolutize(path),
        &mut virtual_depth,
        &mut traversable,
        false,
    );
    cur
}

/// Candidate standard library roots for a source file in resolution priority
/// order, up to and including the selected root.
pub fn stdlib_roots(from: &Path) -> Vec<PathBuf> {
    if let Some(path) = env_stdlib() {
        if path.as_os_str().is_empty() {
            return Vec::new();
        }
        return vec![std::path::absolute(&path).unwrap_or(path)];
    }
    let dir = directory(from);
    let manifest = Manifest::discover(dir).ok().flatten();
    let Ok(start) = std::path::absolute(dir) else {
        return Vec::new();
    };
    let cwd = std::env::current_dir().ok();
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(STDLIB);
    let mut roots = Vec::new();
    for candidate in stdlib_candidates(&start, manifest.as_ref(), cwd.as_deref(), &checkout) {
        let exists = candidate.is_dir();
        roots.push(candidate);
        if exists {
            break;
        }
    }
    roots
}

fn env_stdlib() -> Option<PathBuf> {
    std::env::var_os("RECANT_STDLIB").map(PathBuf::from)
}

fn stdlib(dir: &Path, manifest: Option<&Manifest>) -> Result<PathBuf, String> {
    if let Some(path) = env_stdlib() {
        return Ok(path);
    }
    let start = std::path::absolute(dir).map_err(|e| e.to_string())?;
    let cwd = std::env::current_dir().ok();
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(STDLIB);
    stdlib_in(&start, manifest, cwd.as_deref(), &checkout)
}

fn stdlib_candidates<'a>(
    start: &'a Path,
    manifest: Option<&'a Manifest>,
    cwd: Option<&'a Path>,
    checkout: &'a Path,
) -> impl Iterator<Item = PathBuf> + 'a {
    manifest
        .into_iter()
        .map(|m| m.root().join(STDLIB))
        .chain(start.ancestors().map(|p| p.join(STDLIB)))
        .chain(
            cwd.into_iter()
                .flat_map(Path::ancestors)
                .map(|p| p.join(STDLIB)),
        )
        .chain(std::iter::once(checkout.to_path_buf()))
}

fn stdlib_in(
    start: &Path,
    manifest: Option<&Manifest>,
    cwd: Option<&Path>,
    checkout: &Path,
) -> Result<PathBuf, String> {
    stdlib_candidates(start, manifest, cwd, checkout)
        .find(|p| p.is_dir())
        .ok_or_else(|| {
            format!(
                "cannot find the Recant standard library; set RECANT_STDLIB or provide {STDLIB}"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::{STDLIB, stdlib_in};
    use std::fs;
    use std::path::PathBuf;

    struct Guard(PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stdlib_falls_back_to_cwd_ancestors_before_checkout() {
        let base = std::env::temp_dir().join(format!("recant-imports-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let _guard = Guard(base.clone());

        let scratch = base.join("scratch");
        let worktree = base.join("wt");
        let wt_crate = worktree.join("crates/recant-cli");
        let wt_std = worktree.join(STDLIB);
        let stale = base.join("deleted-wt").join(STDLIB);
        let old_std = base.join("old-wt").join(STDLIB);
        let source_wt = base.join("src-wt");
        let source_std = source_wt.join(STDLIB);

        fs::create_dir_all(&scratch).unwrap();
        fs::create_dir_all(&wt_crate).unwrap();
        fs::create_dir_all(&wt_std).unwrap();
        fs::create_dir_all(&old_std).unwrap();
        fs::create_dir_all(&source_std).unwrap();

        assert_eq!(
            stdlib_in(&scratch, None, Some(&wt_crate), &stale).unwrap(),
            wt_std
        );
        assert_eq!(
            stdlib_in(&scratch, None, Some(&wt_crate), &old_std).unwrap(),
            wt_std
        );
        assert_eq!(
            stdlib_in(&source_wt, None, Some(&wt_crate), &old_std).unwrap(),
            source_std
        );
        assert_eq!(
            stdlib_in(&scratch, None, Some(&scratch), &old_std).unwrap(),
            old_std
        );
    }
}
