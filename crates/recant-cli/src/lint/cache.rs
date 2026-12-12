#![doc = "Single-pass manifest, source, and read-error cache for `recant lint`."]

use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
pub(super) struct LintCache {
    manifests: HashMap<PathBuf, Manifest>,
    dir_manifests: HashMap<PathBuf, Result<Option<Manifest>, String>>,
    bad_manifests: HashMap<PathBuf, ManifestError>,
    by_canon: HashMap<PathBuf, String>,
    existing_errors: HashMap<PathBuf, String>,
    missing_errors: HashMap<PathBuf, String>,
}

fn ends_with_dir_marker(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/")
        || bytes.ends_with(b"\\")
        || bytes.ends_with(b"/.")
        || bytes.ends_with(b"\\.")
}

fn is_traversable_dir(path: &Path) -> bool {
    path.is_dir() && fs::metadata(path.join(".")).is_ok_and(|m| m.is_dir())
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn normalize_missing_key(path: &Path) -> PathBuf {
    let abs = absolutize(path);
    let mut cur = PathBuf::new();
    let mut traversable = true;
    for comp in abs.components() {
        match comp {
            Component::CurDir => {
                if !traversable {
                    cur.push(comp.as_os_str());
                }
            }
            Component::ParentDir => {
                if traversable {
                    cur.pop();
                } else {
                    cur.push(comp.as_os_str());
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                cur.push(comp.as_os_str());
            }
            Component::Normal(part) => {
                cur.push(part);
                if traversable {
                    match fs::metadata(&cur).and_then(|_| fs::canonicalize(&cur)) {
                        Ok(canon) => {
                            traversable = is_traversable_dir(&canon);
                            cur = canon;
                        }
                        Err(_) => {
                            traversable = false;
                        }
                    }
                }
            }
        }
    }
    cur
}

impl LintCache {
    pub(super) fn manifests(&self) -> &HashMap<PathBuf, Manifest> {
        &self.manifests
    }

    pub(super) fn bad_manifests(&self) -> &HashMap<PathBuf, ManifestError> {
        &self.bad_manifests
    }

    pub(super) fn record_snapshot(&mut self, snap: &ImportSnapshot) {
        for manifest in snap.manifests() {
            self.manifests
                .entry(manifest.path().to_path_buf())
                .or_insert_with(|| manifest.clone());
        }
        for (path, err) in snap.bad_manifests() {
            self.bad_manifests
                .entry(path.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, err) in snap.read_errors() {
            if fs::metadata(key).is_ok() {
                self.existing_errors
                    .entry(key.clone())
                    .or_insert_with(|| err.clone());
            } else {
                self.missing_errors
                    .entry(key.clone())
                    .or_insert_with(|| err.clone());
            }
        }
        for (key, src) in snap.by_key() {
            self.by_canon
                .entry(key.clone())
                .or_insert_with(|| src.clone());
        }
    }

    pub(super) fn replace_source(&mut self, path: &Path, src: &str) {
        if !ends_with_dir_marker(path)
            && fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
        {
            self.existing_errors.remove(&canon);
            self.missing_errors.remove(&canon);
            self.by_canon.insert(canon, src.to_owned());
        }
    }

    pub(super) fn read_import(&self, path: &Path) -> std::io::Result<String> {
        if ends_with_dir_marker(path) {
            return fs::read_to_string(path);
        }
        if fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
        {
            if let Some(src) = self.by_canon.get(&canon) {
                return Ok(src.clone());
            }
            if let Some(err) = self.existing_errors.get(&canon) {
                return Err(std::io::Error::other(err.clone()));
            }
            return fs::read_to_string(path);
        }
        let key = normalize_missing_key(path);
        if !key.exists()
            && let Some(err) = self.missing_errors.get(&key)
        {
            return Err(std::io::Error::other(err.clone()));
        }
        fs::read_to_string(path)
    }

    pub(super) fn read_source(&mut self, path: &Path) -> std::io::Result<String> {
        if ends_with_dir_marker(path) {
            return fs::read_to_string(path);
        }
        if fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
        {
            if let Some(src) = self.by_canon.get(&canon) {
                return Ok(src.clone());
            }
            if let Some(err) = self.existing_errors.get(&canon) {
                return Err(std::io::Error::other(err.clone()));
            }
            return match fs::read_to_string(path) {
                Ok(src) => {
                    self.by_canon.insert(canon, src.clone());
                    Ok(src)
                }
                Err(err) => {
                    self.existing_errors.insert(canon, err.to_string());
                    Err(err)
                }
            };
        }
        let key = normalize_missing_key(path);
        if !key.exists()
            && let Some(err) = self.missing_errors.get(&key)
        {
            return Err(std::io::Error::other(err.clone()));
        }
        match fs::read_to_string(path) {
            Ok(src) => Ok(src),
            Err(err) => {
                if !key.exists() {
                    self.missing_errors.insert(key, err.to_string());
                }
                Err(err)
            }
        }
    }

    pub(super) fn discover(&mut self, path: &Path) -> Result<Option<Manifest>, String> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let key = fs::metadata(&abs)
            .and_then(|_| fs::canonicalize(&abs))
            .unwrap_or(abs);
        if let Some(cached) = self.dir_manifests.get(&key) {
            return cached.clone();
        }
        let res = match Manifest::discover_cached(
            &key,
            &[],
            Some(&self.manifests),
            None,
            &mut self.bad_manifests,
        ) {
            Ok(found) => {
                if let Some(manifest) = &found {
                    self.manifests
                        .entry(manifest.path().to_path_buf())
                        .or_insert_with(|| manifest.clone());
                }
                Ok(found)
            }
            Err(err) => Err(err.to_string()),
        };
        self.dir_manifests.insert(key, res.clone());
        res
    }
}
