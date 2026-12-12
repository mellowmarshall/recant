#![doc = "Shared single-pass source and manifest cache and virtual path resolution for `recant doc` and `recant test`."]

use crate::doc_input::Source;
use crate::exit::Exit;
use crate::stages::fail;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
pub(crate) struct DocCache {
    virtual_by_key: HashMap<PathBuf, String>,
    disk_by_canon: HashMap<PathBuf, String>,
    manifests: HashMap<PathBuf, Manifest>,
    bad_manifests: HashMap<PathBuf, ManifestError>,
    dir_manifests: HashMap<PathBuf, Result<Option<Manifest>, String>>,
}

impl DocCache {
    pub(crate) fn insert_virtual(
        &mut self,
        display_path: Option<&Path>,
        lookup_key: Option<&Path>,
        src: String,
    ) {
        if let Some(p) = display_path {
            self.virtual_by_key.insert(p.to_path_buf(), src.clone());
        }
        if let Some(p) = lookup_key {
            self.virtual_by_key.insert(p.to_path_buf(), src);
        }
    }

    pub(crate) fn insert_manifest(&mut self, manifest: Manifest) {
        self.manifests
            .entry(manifest.path().to_path_buf())
            .or_insert(manifest);
    }

    pub(crate) fn manifests(&self) -> &HashMap<PathBuf, Manifest> {
        &self.manifests
    }

    pub(crate) fn bad_manifests(&self) -> &HashMap<PathBuf, ManifestError> {
        &self.bad_manifests
    }

    pub(crate) fn discover_manifest(&mut self, dir: &Path) -> Result<Option<Manifest>, String> {
        let key = normalize_traversable(dir);
        if let Some(cached) = self.dir_manifests.get(&key) {
            return cached.clone();
        }
        let mut failed = HashMap::new();
        let res = match Manifest::discover_cached(
            dir,
            &[],
            Some(&self.manifests),
            Some(&self.bad_manifests),
            &mut failed,
        ) {
            Ok(found) => {
                if let Some(m) = &found {
                    self.insert_manifest(m.clone());
                }
                Ok(found)
            }
            Err(err) => {
                let msg = err.to_string();
                for (path, bad) in failed {
                    self.bad_manifests.entry(path).or_insert(bad);
                }
                Err(msg)
            }
        };
        self.dir_manifests.insert(key, res.clone());
        res
    }

    pub(crate) fn merge(&mut self, snapshot: &ImportSnapshot) {
        for manifest in snapshot.manifests() {
            self.insert_manifest(manifest.clone());
        }
        for (path, err) in snapshot.bad_manifests() {
            self.bad_manifests
                .entry(path.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, src) in snapshot.by_key() {
            if !self.virtual_by_key.contains_key(key) {
                self.disk_by_canon
                    .entry(key.clone())
                    .or_insert_with(|| src.clone());
            }
        }
    }

    fn lookup_virtual(&self, path: &Path) -> Option<&str> {
        if self.virtual_by_key.is_empty() || ends_with_dir_marker(path) {
            return None;
        }
        if let Ok(canon) = fs::canonicalize(path)
            && let Some(src) = self.virtual_by_key.get(&canon)
        {
            return Some(src.as_str());
        }
        let key = normalize_traversable(path);
        self.virtual_by_key.get(&key).map(String::as_str)
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        self.lookup_virtual(path).is_some()
    }

    pub(crate) fn read(&self, path: &Path) -> std::io::Result<String> {
        if let Some(src) = self.lookup_virtual(path) {
            return Ok(src.to_owned());
        }
        if let Ok(canon) = fs::canonicalize(path)
            && let Some(src) = self.disk_by_canon.get(&canon)
        {
            return Ok(src.clone());
        }
        fs::read_to_string(path)
    }

    pub(crate) fn load_source(&mut self, source: &Source) -> Result<String, Exit> {
        self.load_path(&source.label, &source.parse_path, source.src.as_deref())
            .map_err(|msg| fail(Exit::Io, msg))
    }

    pub(crate) fn load_path(
        &mut self,
        label: &str,
        parse_path: &Path,
        preloaded: Option<&str>,
    ) -> Result<String, String> {
        if let Some(text) = preloaded {
            return Ok(text.to_owned());
        }
        if let Some(src) = self.lookup_virtual(parse_path) {
            return Ok(src.to_owned());
        }
        let canon = fs::canonicalize(parse_path).ok();
        if let Some(key) = &canon
            && let Some(src) = self.disk_by_canon.get(key)
        {
            return Ok(src.clone());
        }
        let text = fs::read_to_string(parse_path).map_err(|e| format!("{label}: {e}"))?;
        if let Some(key) = canon {
            self.disk_by_canon.insert(key, text.clone());
        }
        Ok(text)
    }
}

fn ends_with_dir_marker(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/")
        || bytes.ends_with(b"\\")
        || bytes.ends_with(b"/.")
        || bytes.ends_with(b"\\.")
}

fn normalize_traversable(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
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
            Component::RootDir | Component::Prefix(_) => cur.push(comp.as_os_str()),
            Component::Normal(part) => {
                cur.push(part);
                if traversable {
                    match fs::canonicalize(&cur) {
                        Ok(canon) => {
                            traversable = canon.is_dir();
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

pub(crate) fn resolve_virtual_path(raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    let file_name = path.file_name()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy())
        .unwrap_or(std::borrow::Cow::Borrowed("."));
    Some(crate::args_path::resolve_path(&parent)?.join(file_name))
}

pub(crate) fn canonicalize_or_virtual(raw: &str) -> Option<PathBuf> {
    fs::canonicalize(raw)
        .ok()
        .or_else(|| resolve_virtual_path(raw))
}
