#![doc = "Shared single-pass source and manifest cache and virtual path resolution for `recant doc` and `recant test`."]

use crate::doc_input::Source;
use crate::exit::Exit;
use crate::stages::fail;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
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
            if !self.contains(key) {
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
        if fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
            && let Some(src) = self.virtual_by_key.get(&canon)
        {
            return Some(src.as_str());
        }
        if let Some(key) = normalize_virtual_lookup(path, false)
            && let Some(src) = self.virtual_by_key.get(&key)
        {
            return Some(src.as_str());
        }
        normalize_virtual_lookup(path, true)
            .and_then(|key| self.virtual_by_key.get(&key))
            .map(String::as_str)
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        self.lookup_virtual(path).is_some()
    }

    pub(crate) fn read(&self, path: &Path) -> std::io::Result<String> {
        if let Some(src) = self.lookup_virtual(path) {
            return Ok(src.to_owned());
        }
        if !ends_with_dir_marker(path)
            && fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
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
        let canon = if ends_with_dir_marker(parse_path) {
            None
        } else {
            fs::metadata(parse_path)
                .and_then(|_| fs::canonicalize(parse_path))
                .ok()
        };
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

enum PathStep {
    Root(OsString),
    Cur,
    Parent,
    Normal(OsString),
}

fn push_steps(queue: &mut VecDeque<PathStep>, path: &Path, front: bool) {
    let steps: Vec<PathStep> = path
        .components()
        .map(|comp| match comp {
            Component::CurDir => PathStep::Cur,
            Component::ParentDir => PathStep::Parent,
            Component::RootDir | Component::Prefix(_) => {
                PathStep::Root(comp.as_os_str().to_os_string())
            }
            Component::Normal(part) => PathStep::Normal(part.to_os_string()),
        })
        .collect();
    if front {
        for step in steps.into_iter().rev() {
            queue.push_front(step);
        }
    } else {
        queue.extend(steps);
    }
}

fn normalize_virtual_lookup(path: &Path, follow_leaf: bool) -> Option<PathBuf> {
    let abs = absolutize(path);
    let mut cur = PathBuf::new();
    let mut queue = VecDeque::new();
    push_steps(&mut queue, &abs, false);
    let mut traversable = true;
    let mut hops = 0usize;
    while let Some(step) = queue.pop_front() {
        match step {
            PathStep::Cur => {
                if !traversable {
                    cur.push(".");
                }
            }
            PathStep::Parent => {
                if traversable {
                    cur.pop();
                } else {
                    cur.push("..");
                }
            }
            PathStep::Root(root) => cur.push(root),
            PathStep::Normal(part) => {
                cur.push(part);
                if traversable {
                    match fs::metadata(&cur).and_then(|_| fs::canonicalize(&cur)) {
                        Ok(canon) => {
                            traversable = is_traversable_dir(&canon);
                            cur = canon;
                        }
                        Err(_) => {
                            let can_follow = follow_leaf || !queue.is_empty();
                            if can_follow && let Ok(target) = fs::read_link(&cur) {
                                if queue.is_empty()
                                    && (ends_with_dir_marker(&target)
                                        || target == Path::new(".")
                                        || target == Path::new(".."))
                                {
                                    return None;
                                }
                                if hops >= 40 {
                                    return None;
                                }
                                hops += 1;
                                cur.pop();
                                if target.is_absolute() {
                                    cur.clear();
                                }
                                push_steps(&mut queue, &target, true);
                            } else {
                                traversable = false;
                            }
                        }
                    }
                }
            }
        }
    }
    Some(cur)
}

fn normalize_traversable(path: &Path) -> PathBuf {
    if fs::metadata(path).is_ok()
        && let Ok(canon) = fs::canonicalize(path)
    {
        return canon;
    }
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
            Component::RootDir | Component::Prefix(_) => cur.push(comp.as_os_str()),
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
    let path = Path::new(raw);
    if ends_with_dir_marker(path) {
        return None;
    }
    fs::metadata(path)
        .and_then(|_| fs::canonicalize(path))
        .ok()
        .or_else(|| resolve_virtual_path(raw))
}
