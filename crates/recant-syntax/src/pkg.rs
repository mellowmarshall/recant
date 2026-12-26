#![doc = "Content-addressed cache, canonical tree hashing, and `recant.lock` resolution."]

use crate::manifest::Manifest;
use crate::pkg_dep::RemoteDependency;
use crate::pkg_fetch::fetch_and_cache;
use crate::pkg_lock::{LOCK_FILE, LockedDependency, LockedKind, Lockfile};
use crate::pkg_sha256::{Hasher, hex};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[doc = "Policy controlling how remote dependencies interact with `recant.lock` and upstream sources."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    #[doc = "Reuse verified cache when locked; fetch missing cache entries or generate `recant.lock` if absent."]
    Ensure,
    #[doc = "Require an existing `recant.lock` and fully verified local cache entries without upstream access."]
    Offline,
    #[doc = "Re-resolve remote dependencies from `recant.toml`, populate the cache, and rewrite `recant.lock`."]
    Refresh,
}

#[doc = "Default project-local content-addressed cache directory (`<project_root>/.recant/cache`)."]
pub fn default_cache_dir(project_root: &Path) -> PathBuf {
    project_root.join(".recant").join("cache")
}

#[doc = "Deterministic content-addressed cache directory path for one locked dependency."]
pub fn cache_path(cache_dir: &Path, locked: &LockedDependency) -> PathBuf {
    match &locked.kind {
        LockedKind::Git { commit, .. } => cache_dir
            .join("git")
            .join(format!("{commit}-{}", locked.sha256)),
        LockedKind::Url { filename } => {
            cache_dir
                .join("url")
                .join(format!("{}-{}", locked.sha256, hex(filename.as_bytes())))
        }
    }
}

#[doc = "Compute the canonical SHA-256 hex digest of a regular file, rejecting symlinks."]
pub fn file_sha256(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("{}: expected a regular file", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(hex(&bytes))
}

#[doc = "Compute the canonical SHA-256 hex digest of a directory tree, rejecting any symlink."]
pub fn tree_sha256(dir: &Path) -> Result<String, String> {
    let root_meta = fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(format!("{}: expected a regular directory", dir.display()));
    }
    let mut entries = Vec::new();
    collect_tree(dir, Path::new(""), &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = Hasher::new();
    hasher.update(b"recant-tree-v1\0");
    for (rel, is_dir, path) in entries {
        if is_dir {
            hasher.update(b"D\0");
            hasher.update(rel.as_bytes());
            hasher.update(b"\0");
        } else {
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let len = u64::try_from(bytes.len())
                .map_err(|_| format!("{}: file too large", path.display()))?;
            hasher.update(b"F\0");
            hasher.update(rel.as_bytes());
            hasher.update(b"\0");
            hasher.update(&len.to_be_bytes());
            hasher.update(&bytes);
        }
    }
    Ok(hasher.finish_hex())
}

#[doc = "Verify that a cached dependency exists and matches its pinned SHA-256 digest."]
pub fn verify_cached(cache_dir: &Path, locked: &LockedDependency) -> Result<PathBuf, String> {
    let dir = cache_path(cache_dir, locked);
    if !dir.is_dir() {
        return Err(format!(
            "cached dependency {:?} is missing at {}",
            locked.name,
            dir.display()
        ));
    }
    match &locked.kind {
        LockedKind::Git { .. } => {
            let actual = tree_sha256(&dir)?;
            if actual != locked.sha256 {
                return Err(format!(
                    "integrity check failed for dependency {:?}: expected sha256 {}, got {actual}",
                    locked.name, locked.sha256
                ));
            }
        }
        LockedKind::Url { filename } => {
            verify_url_dir(&dir, filename, &locked.name, &locked.sha256)?;
        }
    }
    Ok(dir)
}

#[doc = "Resolve and verify all remote dependencies of `manifest` according to `mode`."]
pub fn resolve_all(
    manifest: &Manifest,
    cache_dir: &Path,
    mode: LockMode,
) -> Result<BTreeMap<String, PathBuf>, String> {
    if manifest.remote_dependencies.is_empty() {
        return Ok(BTreeMap::new());
    }
    match mode {
        LockMode::Offline => {
            let lock = Lockfile::read(manifest.root())?.ok_or_else(|| {
                format!(
                    "{} is missing under {}",
                    LOCK_FILE,
                    manifest.root().display()
                )
            })?;
            lock.verify_matches(&manifest.remote_dependencies)?;
            let mut out = BTreeMap::new();
            for (name, entry) in &lock.dependencies {
                out.insert(name.clone(), verify_cached(cache_dir, entry)?);
            }
            Ok(out)
        }
        LockMode::Ensure => {
            if let Some(lock) = Lockfile::read(manifest.root())? {
                lock.verify_matches(&manifest.remote_dependencies)?;
                let mut out = BTreeMap::new();
                for (name, entry) in &lock.dependencies {
                    let path =
                        ensure_locked_entry(&manifest.remote_dependencies[name], entry, cache_dir)?;
                    out.insert(name.clone(), path);
                }
                Ok(out)
            } else {
                refresh_lock(manifest, cache_dir)
            }
        }
        LockMode::Refresh => refresh_lock(manifest, cache_dir),
    }
}

#[doc = "Resolve one dependency root (local path or verified cached remote package)."]
pub fn resolve_one(
    manifest: &Manifest,
    name: &str,
    cache_dir: &Path,
    mode: LockMode,
) -> Result<Option<PathBuf>, String> {
    if let Some(rel) = manifest.dependencies.get(name) {
        return Ok(Some(manifest.root().join(rel)));
    }
    let Some(spec) = manifest.remote_dependencies.get(name) else {
        return Ok(None);
    };
    if mode != LockMode::Refresh
        && let Some(lock) = Lockfile::read(manifest.root())?
    {
        lock.verify_matches(&manifest.remote_dependencies)?;
        let entry = &lock.dependencies[name];
        let dir = match mode {
            LockMode::Offline => verify_cached(cache_dir, entry)?,
            LockMode::Ensure => ensure_locked_entry(spec, entry, cache_dir)?,
            LockMode::Refresh => unreachable!(),
        };
        return Ok(Some(dir));
    }
    let mut all = resolve_all(manifest, cache_dir, mode)?;
    Ok(all.remove(name))
}

fn refresh_lock(
    manifest: &Manifest,
    cache_dir: &Path,
) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut locked_map = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for (name, spec) in &manifest.remote_dependencies {
        let (entry, path) = fetch_and_cache(name, spec, None, None, cache_dir)?;
        locked_map.insert(name.clone(), entry);
        paths.insert(name.clone(), path);
    }
    let lock = Lockfile::new(locked_map);
    lock.write_atomic(manifest.root())?;
    Ok(paths)
}

fn ensure_locked_entry(
    spec: &RemoteDependency,
    locked: &LockedDependency,
    cache_dir: &Path,
) -> Result<PathBuf, String> {
    let target = cache_path(cache_dir, locked);
    if target.exists() {
        return verify_cached(cache_dir, locked);
    }
    let pinned_commit = match &locked.kind {
        LockedKind::Git { commit, .. } => Some(commit.as_str()),
        LockedKind::Url { .. } => None,
    };
    let (_, path) = fetch_and_cache(
        &locked.name,
        spec,
        pinned_commit,
        Some(locked.sha256.as_str()),
        cache_dir,
    )?;
    Ok(path)
}

fn verify_url_dir(dir: &Path, filename: &str, name: &str, expected: &str) -> Result<(), String> {
    let entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if entries.len() != 1 || entries[0].file_name().to_str() != Some(filename) {
        return Err(format!(
            "integrity check failed for dependency {name:?}: unexpected cache contents in {}",
            dir.display()
        ));
    }
    let actual = file_sha256(&dir.join(filename))?;
    if actual != expected {
        return Err(format!(
            "integrity check failed for dependency {name:?}: expected sha256 {expected}, got {actual}"
        ));
    }
    Ok(())
}

fn collect_tree(
    dir: &Path,
    prefix: &Path,
    out: &mut Vec<(String, bool, PathBuf)>,
) -> Result<(), String> {
    let mut items: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    items.sort_by_key(|e| e.file_name());
    for entry in items {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing symlink inside remote package cache: {}",
                path.display()
            ));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("non-UTF-8 entry in {}", dir.display()))?;
        let rel_path = if prefix.as_os_str().is_empty() {
            PathBuf::from(&name)
        } else {
            prefix.join(&name)
        };
        let rel_posix = rel_path
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if meta.is_dir() {
            out.push((rel_posix, true, path.clone()));
            collect_tree(&path, &rel_path, out)?;
        } else if meta.is_file() {
            out.push((rel_posix, false, path));
        } else {
            return Err(format!(
                "unsupported non-regular entry in remote package cache: {}",
                path.display()
            ));
        }
    }
    Ok(())
}
