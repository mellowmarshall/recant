#![doc = "File, import reader, and manifest caching context for single-pass parsing."]

use crate::manifest::{Error as ManifestError, Manifest};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) type ReadImport<'a> = dyn Fn(&Path) -> std::io::Result<String> + Sync + 'a;
pub(crate) type HasVirtual<'a> = dyn Fn(&Path) -> bool + Sync + 'a;

#[derive(Clone, Default)]
pub(crate) struct ManifestState {
    pub(crate) known: Vec<Manifest>,
    pub(crate) bad: HashMap<PathBuf, ManifestError>,
    pub(crate) absent: HashSet<PathBuf>,
}

pub(crate) struct FileContext<'a> {
    pub(crate) path: &'a Path,
    pub(crate) read: &'a ReadImport<'a>,
    pub(crate) has_virtual: Option<&'a HasVirtual<'a>>,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) known_manifests: Vec<Manifest>,
    pub(crate) shared_manifests: Option<&'a HashMap<PathBuf, Manifest>>,
    pub(crate) shared_bad_manifests: Option<&'a HashMap<PathBuf, ManifestError>>,
    pub(crate) bad_manifests: HashMap<PathBuf, ManifestError>,
    pub(crate) absent_manifests: HashSet<PathBuf>,
    pub(crate) capture_layout: bool,
    pub(crate) layout_cpp: bool,
    pub(crate) capture_consts: bool,
    pub(crate) capture_doc: bool,
    pub(crate) offline: bool,
    pub(crate) parallel: crate::ParseParallelConfig,
}

impl<'a> FileContext<'a> {
    pub(crate) fn new(path: &'a Path, read: &'a ReadImport<'a>) -> Result<Self, Diagnostic> {
        let mut bad = HashMap::new();
        Self::new_reusing(path, read, None, Vec::new(), None, None, &mut bad)
    }

    pub(crate) fn manifest_state(&self) -> ManifestState {
        ManifestState {
            known: self.known_manifests.clone(),
            bad: self.bad_manifests.clone(),
            absent: self.absent_manifests.clone(),
        }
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
        let mut absent = HashSet::new();
        let manifest = Manifest::discover_cached_absent(
            crate::imports_path::directory(path),
            &known_manifests,
            shared_manifests,
            shared_bad_manifests,
            bad_manifests,
            &mut absent,
        )
        .map_err(|e| Diagnostic::new(Code::Import, Span::default(), e.to_string()))?;
        let mut ctx = Self::with_manifests(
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
        );
        ctx.absent_manifests = absent;
        Ok(ctx)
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
            absent_manifests: HashSet::new(),
            capture_layout,
            layout_cpp: false,
            capture_consts: false,
            capture_doc,
            offline: false,
            parallel: crate::ParseParallelConfig { threads: 1 },
        }
    }

    pub(crate) fn child_reusing(
        &self,
        path: &'a Path,
        state: &mut ManifestState,
    ) -> Result<Self, Diagnostic> {
        let manifest = Manifest::discover_cached_absent(
            crate::imports_path::directory(path),
            &state.known,
            self.shared_manifests,
            self.shared_bad_manifests,
            &mut state.bad,
            &mut state.absent,
        )
        .map_err(|e| Diagnostic::new(Code::Import, Span::default(), e.to_string()))?;
        if let Some(m) = &manifest
            && !state.known.iter().any(|k| k.path() == m.path())
        {
            state.known.push(m.clone());
        }
        Ok(Self {
            path,
            read: self.read,
            has_virtual: self.has_virtual,
            manifest,
            known_manifests: state.known.clone(),
            shared_manifests: self.shared_manifests,
            shared_bad_manifests: self.shared_bad_manifests,
            bad_manifests: state.bad.clone(),
            absent_manifests: state.absent.clone(),
            capture_layout: false,
            layout_cpp: false,
            capture_consts: false,
            capture_doc: false,
            offline: self.offline,
            parallel: self.parallel,
        })
    }
}
