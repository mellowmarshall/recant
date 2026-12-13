#![doc = "Single-pass manifest, source, and read-error cache for `recant-energy-lock`."]

use crate::energy_programs::{Costed, ProgramBudgets};
use recant_mir::lower::lower_contracted;
use recant_syntax::contracts::{self, ImportSnapshot, ParseFileOptions};
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
pub(crate) struct ProgramCache {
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
        || bytes.ends_with(b"/.")
        || (cfg!(windows) && (bytes.ends_with(b"\\") || bytes.ends_with(b"\\.")))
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

impl ProgramCache {
    pub(crate) fn with_project(project: &Manifest) -> Self {
        let mut cache = Self::default();
        cache
            .manifests
            .insert(project.path().to_path_buf(), project.clone());
        cache
    }

    fn record_snapshot(&mut self, snap: &ImportSnapshot) {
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
        for (key, err) in snap.existing_read_errors() {
            self.existing_errors
                .entry(key.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, err) in snap.missing_read_errors() {
            self.missing_errors
                .entry(key.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, src) in snap.by_key() {
            self.by_canon
                .entry(key.clone())
                .or_insert_with(|| src.clone());
        }
    }

    fn read_import(&self, path: &Path) -> std::io::Result<String> {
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

    fn read_source(&mut self, path: &Path) -> std::io::Result<String> {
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

    fn discover(&mut self, path: &Path) -> Result<Option<Manifest>, String> {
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

    pub(crate) fn load_native(
        &mut self,
        id: &str,
        file: &Path,
    ) -> Result<Option<ProgramBudgets>, String> {
        let src = self
            .read_source(file)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let Ok(manifest) = self.discover(file) else {
            return Ok(None);
        };
        let parsed = {
            let read = |p: &Path| self.read_import(p);
            let opts = ParseFileOptions {
                read: &read,
                has_virtual: None,
                manifest: Some(manifest),
                known_manifests: &[],
                capture_layout: false,
                capture_doc: false,
                library_stub: None,
                keep_orig_err: false,
            };
            contracts::parse_file_configured_cached(
                file,
                &src,
                &opts,
                &self.manifests,
                &self.bad_manifests,
            )
        };
        let parsed = match parsed {
            Ok(parsed) => {
                self.record_snapshot(&parsed.imports);
                parsed
            }
            Err(err) => {
                self.record_snapshot(&err.imports);
                return Ok(None);
            }
        };
        let Ok((m, map)) = lower_contracted(&parsed.contracted) else {
            return Ok(None);
        };
        let clean = recant_mir::wf::check_links(&m)
            .ok()
            .is_some_and(|c| recant_mir::park::diagnostics_links(&c, &map).is_empty());
        if !clean {
            return Ok(None);
        }
        let memory = m.declared_memory(&parsed.contracted.arrays);
        let costed = Costed::new(id.to_string(), m, Some((src, map)));
        let source_text = costed.source.as_ref().map_or("", |(s, _)| s.as_str());
        let budgets =
            crate::source_budget::read_contracted(id, source_text, &parsed.contracted, &costed);
        Ok(Some(ProgramBudgets {
            costed,
            budgets,
            memory,
        }))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::ProgramCache;
    use recant_syntax::contracts::{self, ParseFileOptions};
    use std::fs;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    struct Guard(PathBuf);

    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn record_snapshot_keeps_vanished_utf8_error_out_of_missing_cache() {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let dir = (0..1024u32)
            .find_map(|i| {
                let cand = base.join(format!("recant-energy-cache-vanished-{pid}-{i}"));
                fs::create_dir(&cand).ok().map(|()| cand)
            })
            .expect("create unique temp dir");
        let _guard = Guard(dir.clone());
        let bad = dir.join("bad.rc");
        let caller = dir.join("a.rc");
        fs::write(&bad, [0xffu8, 0xfe, b'\n']).expect("write invalid utf8");
        let src = "edition \"2027\"\nimport \"bad.rc\" as B\nx: u32\nfn main() { x += B::K }\n";
        fs::write(&caller, src).expect("write a.rc");

        let read_fs = |p: &Path| fs::read_to_string(p);
        let opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: Some(None),
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        let err = contracts::parse_file_configured(&caller, src, &opts)
            .err()
            .expect("invalid utf8 import fails");
        fs::remove_file(&bad).expect("remove bad.rc before record_snapshot");

        let mut cache = ProgramCache::default();
        cache.record_snapshot(&err.imports);
        let read_err = cache
            .read_import(&bad)
            .expect_err("vanished bad.rc still fails");
        assert_eq!(
            read_err.kind(),
            ErrorKind::NotFound,
            "vanished file reused UTF-8 error: {read_err}"
        );
    }
}
