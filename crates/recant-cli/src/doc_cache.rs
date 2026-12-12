#![doc = "Shared single-pass source and manifest cache and virtual path resolution for `recant doc`."]

use crate::doc_input::Source;
use crate::exit::Exit;
use crate::stages::fail;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::Manifest;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct DocCache {
    by_path: HashMap<PathBuf, String>,
    by_key: HashMap<PathBuf, String>,
    manifests: Vec<Manifest>,
}

impl DocCache {
    pub(crate) fn insert_source(
        &mut self,
        raw: &Path,
        display_path: Option<&Path>,
        lookup_key: Option<&Path>,
        src: String,
    ) {
        if !raw.as_os_str().is_empty() {
            self.by_path.insert(raw.to_path_buf(), src.clone());
        }
        if let Some(p) = display_path {
            self.by_key.insert(p.to_path_buf(), src.clone());
        }
        if let Some(p) = lookup_key {
            self.by_key.insert(p.to_path_buf(), src);
        }
    }

    pub(crate) fn insert_manifest(&mut self, manifest: Manifest) {
        if !self.manifests.iter().any(|k| k.path() == manifest.path()) {
            self.manifests.push(manifest);
        }
    }

    pub(crate) fn manifests(&self) -> &[Manifest] {
        &self.manifests
    }

    pub(crate) fn merge(&mut self, snapshot: &ImportSnapshot) {
        for (path, src) in snapshot.by_path() {
            self.by_path
                .entry(path.clone())
                .or_insert_with(|| src.clone());
        }
        for (key, src) in snapshot.by_key() {
            self.by_key
                .entry(key.clone())
                .or_insert_with(|| src.clone());
        }
        for manifest in snapshot.manifests() {
            self.insert_manifest(manifest.clone());
        }
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        if self.by_path.contains_key(path) {
            return true;
        }
        let raw = path.to_string_lossy();
        if let Some(virt) = resolve_virtual_path(&raw)
            && self.by_key.contains_key(&virt)
        {
            return true;
        }
        canonicalize_or_virtual(&raw).is_some_and(|canon| self.by_key.contains_key(&canon))
    }

    pub(crate) fn read(&self, path: &Path) -> std::io::Result<String> {
        if let Some(src) = self.by_path.get(path) {
            return Ok(src.clone());
        }
        let raw = path.to_string_lossy();
        if let Some(virt) = resolve_virtual_path(&raw)
            && let Some(src) = self.by_key.get(&virt)
        {
            return Ok(src.clone());
        }
        if let Some(canon) = canonicalize_or_virtual(&raw)
            && let Some(src) = self.by_key.get(&canon)
        {
            return Ok(src.clone());
        }
        fs::read_to_string(path)
    }

    pub(crate) fn load_source(&mut self, source: &Source) -> Result<String, Exit> {
        self.load_path(
            &source.label,
            &source.parse_path,
            source.display_path.as_deref(),
            source.lookup_key.as_deref(),
            source.src.as_deref(),
        )
        .map_err(|msg| fail(Exit::Io, msg))
    }

    pub(crate) fn load_path(
        &mut self,
        label: &str,
        parse_path: &Path,
        display_path: Option<&Path>,
        lookup_key: Option<&Path>,
        preloaded: Option<&str>,
    ) -> Result<String, String> {
        if let Some(text) = preloaded {
            return Ok(text.to_owned());
        }
        let text = self.read(parse_path).map_err(|e| format!("{label}: {e}"))?;
        self.insert_source(parse_path, display_path, lookup_key, text.clone());
        Ok(text)
    }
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
