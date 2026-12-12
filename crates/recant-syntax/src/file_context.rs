#![doc = "File, import reader, and manifest caching context for single-pass parsing."]

use crate::manifest::{Error as ManifestError, Manifest};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) type ReadImport<'a> = dyn Fn(&Path) -> std::io::Result<String> + Sync + 'a;
pub(crate) type HasVirtual<'a> = dyn Fn(&Path) -> bool + Sync + 'a;

pub(crate) struct FileContext<'a> {
    pub(crate) path: &'a Path,
    pub(crate) read: &'a ReadImport<'a>,
    pub(crate) has_virtual: Option<&'a HasVirtual<'a>>,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) known_manifests: Vec<Manifest>,
    pub(crate) shared_manifests: Option<&'a HashMap<PathBuf, Manifest>>,
    pub(crate) shared_bad_manifests: Option<&'a HashMap<PathBuf, ManifestError>>,
    pub(crate) bad_manifests: HashMap<PathBuf, ManifestError>,
    pub(crate) capture_layout: bool,
    pub(crate) layout_cpp: bool,
    pub(crate) capture_consts: bool,
    pub(crate) capture_doc: bool,
}

impl<'a> FileContext<'a> {
    pub(crate) fn new(path: &'a Path, read: &'a ReadImport<'a>) -> Result<Self, Diagnostic> {
        let mut bad = HashMap::new();
        Self::new_reusing(path, read, None, Vec::new(), None, None, &mut bad)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_reusing(
        path: &'a Path,
        read: &'a ReadImport<'a>,
        has_virtual: Option<&'a HasVirtual<'a>>,
        known_manifests: Vec<Manifest>,
        shared_manifests: Option<&'a HashMap<PathBuf, Manifest>>,
        shared_bad_manifests: Option<&'a HashMap<PathBuf, ManifestError>>,
        bad_manifests: &mut HashMap<PathBuf, ManifestError>,
    ) -> Result<Self, Diagnostic> {
        let manifest = Manifest::discover_cached(
            crate::imports_path::directory(path),
            &known_manifests,
            shared_manifests,
            shared_bad_manifests,
            bad_manifests,
        )
        .map_err(|e| Diagnostic::new(Code::Import, Span::default(), e.to_string()))?;
        Ok(Self::with_manifests(
            path,
            read,
            has_virtual,
            manifest,
            known_manifests,
            shared_manifests,
            shared_bad_manifests,
            bad_manifests.clone(),
            false,
            false,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn with_manifests(
        path: &'a Path,
        read: &'a ReadImport<'a>,
        has_virtual: Option<&'a HasVirtual<'a>>,
        manifest: Option<Manifest>,
        mut known_manifests: Vec<Manifest>,
        shared_manifests: Option<&'a HashMap<PathBuf, Manifest>>,
        shared_bad_manifests: Option<&'a HashMap<PathBuf, ManifestError>>,
        bad_manifests: HashMap<PathBuf, ManifestError>,
        capture_layout: bool,
        capture_doc: bool,
    ) -> Self {
        if let Some(m) = &manifest
            && !known_manifests.iter().any(|k| k.path() == m.path())
        {
            known_manifests.push(m.clone());
        }
        Self {
            path,
            read,
            has_virtual,
            manifest,
            known_manifests,
            shared_manifests,
            shared_bad_manifests,
            bad_manifests,
            capture_layout,
            layout_cpp: false,
            capture_consts: false,
            capture_doc,
        }
    }

    pub(crate) fn child_reusing(
        &self,
        path: &'a Path,
        known_manifests: &mut Vec<Manifest>,
        bad_manifests: &mut HashMap<PathBuf, ManifestError>,
    ) -> Result<Self, Diagnostic> {
        let manifest = Manifest::discover_cached(
            crate::imports_path::directory(path),
            known_manifests,
            self.shared_manifests,
            self.shared_bad_manifests,
            bad_manifests,
        )
        .map_err(|e| Diagnostic::new(Code::Import, Span::default(), e.to_string()))?;
        if let Some(m) = &manifest
            && !known_manifests.iter().any(|k| k.path() == m.path())
        {
            known_manifests.push(m.clone());
        }
        Ok(Self {
            path,
            read: self.read,
            has_virtual: self.has_virtual,
            manifest,
            known_manifests: known_manifests.clone(),
            shared_manifests: self.shared_manifests,
            shared_bad_manifests: self.shared_bad_manifests,
            bad_manifests: bad_manifests.clone(),
            capture_layout: false,
            layout_cpp: false,
            capture_consts: false,
            capture_doc: false,
        })
    }
}
