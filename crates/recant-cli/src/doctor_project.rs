//! `recant doctor --project DIR`: the project's own `recant.toml` (never a
//! parent's), its `.rc` sources, and the energy files the manifest names.

use super::{Check, Status};
use crate::{energy_budget, energy_lock, profile_energy, project, test_runner};
use recant_syntax::edition::DEFAULT_EDITION;
use recant_syntax::manifest::{FILE, Manifest};
use recant_syntax::pkg::{cache_path, default_cache_dir, verify_cached};
use recant_syntax::pkg_lock::{LOCK_FILE, Lockfile};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MANIFEST: &str = "Run recant init to create recant.toml.";
const SOURCES: &str = "Add at least one .rc source file under this project.";
const BUDGETS: &str = "Fix the budget file that energy.budgets names in recant.toml.";
const PARAMS: &str = "Fix the parameter file that energy.params names in recant.toml.";
const LOCK: &str = "Fix the energy lockfile that energy.lock names in recant.toml.";
const TEST_ROOTS: &str = "Fix test.roots in recant.toml.";
const DEPS: &str = "Fix [dependencies] in recant.toml.";

fn check(
    name: &'static str,
    status: Status,
    path: Option<PathBuf>,
    version: Option<String>,
    hint: String,
) -> Check {
    Check {
        name,
        required: true,
        status,
        path,
        version,
        pin: None,
        hint,
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn sources(dir: &Path) -> usize {
    let mut visited_dirs = HashSet::new();
    let root = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned());
    visited_dirs.insert(root.clone());
    let mut files = HashSet::new();
    collect_sources(&root, &mut visited_dirs, &mut files);
    files.len()
}

fn collect_sources(dir: &Path, visited_dirs: &mut HashSet<PathBuf>, files: &mut HashSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let target = if kind.is_symlink() {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            meta.file_type()
        } else {
            kind
        };
        if target.is_dir() {
            let name = entry.file_name();
            if name == "target" || name.as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let Ok(canon) = fs::canonicalize(&path) else {
                continue;
            };
            if visited_dirs.insert(canon.clone()) {
                collect_sources(&canon, visited_dirs, files);
            }
        } else if target.is_file() && path.extension() == Some(OsStr::new("rc")) {
            files.insert(fs::canonicalize(&path).unwrap_or(path));
        }
    }
}

fn manifest(path: &Path) -> Result<Manifest, String> {
    let src = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Manifest::parse(path, &src).map_err(|e| e.to_string())
}

fn energy(
    name: &'static str,
    root: &Path,
    rel: &Path,
    hint: &str,
    validate: impl FnOnce(&Path) -> Result<String, String>,
) -> Check {
    let path = root.join(rel);
    if !path.is_file() {
        let reason = format!("{} is configured but missing", path.display());
        return check(
            name,
            Status::Missing,
            None,
            None,
            format!("{reason}. {hint}"),
        );
    }
    match validate(&path) {
        Ok(version) => check(name, Status::Ok, Some(path), Some(version), hint.into()),
        Err(e) => check(
            name,
            Status::Mismatch,
            Some(path),
            None,
            format!("{e}. {hint}"),
        ),
    }
}

fn budgets(path: &Path) -> Result<String, String> {
    let entries = energy_budget::read(&path.to_string_lossy(), true)?;
    Ok(count(entries.len(), "entry", "entries"))
}

fn params(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let p = profile_energy::checked(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(profile_energy::word(&p).to_owned())
}

fn lock(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = energy_lock::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(count(entries.len(), "entry", "entries"))
}

fn lockfile(root: &Path, rel: &Path) -> Check {
    let mut out = energy("energy_lock", root, rel, LOCK, lock);
    if matches!(out.status, Status::Mismatch) {
        out.path = None;
    }
    out
}

fn listed(
    name: &'static str,
    what: &str,
    root: &Path,
    missing: &[String],
    bad: &[String],
    version: String,
    hint: &str,
) -> Check {
    if !missing.is_empty() {
        let reason = format!("missing {what}: {}", missing.join(", "));
        return check(
            name,
            Status::Missing,
            None,
            None,
            format!("{reason}. {hint}"),
        );
    }
    if !bad.is_empty() {
        let reason = format!("bad {what}: {}", bad.join("; "));
        return check(
            name,
            Status::Mismatch,
            None,
            None,
            format!("{reason}. {hint}"),
        );
    }
    let path = Some(root.to_owned());
    check(name, Status::Ok, path, Some(version), hint.into())
}

fn test_roots(root: &Path, roots: &[PathBuf]) -> Check {
    if roots.is_empty() {
        let hint = format!("test.roots is empty. {TEST_ROOTS}");
        return check("test_roots", Status::Mismatch, None, None, hint);
    }
    let (mut missing, mut bad, mut valid) = (Vec::new(), Vec::new(), Vec::new());
    for rel in roots {
        let path = root.join(rel);
        let Ok(meta) = fs::metadata(&path) else {
            missing.push(rel.display().to_string());
            continue;
        };
        if (meta.is_file() && path.extension() == Some(OsStr::new("rc"))) || meta.is_dir() {
            match project::path_text(path) {
                Ok(text) => valid.push(text),
                Err(e) => bad.push(e),
            }
        } else if meta.is_file() {
            bad.push(format!("{} is not a .rc file", rel.display()));
        } else {
            bad.push(format!("{} is not a file or directory", rel.display()));
        }
    }
    let total = if missing.is_empty() && bad.is_empty() {
        let mut errors = Vec::new();
        let found = test_runner::discover_any(&valid, &mut errors);
        bad.extend(errors);
        if bad.is_empty() && found.is_empty() {
            let hint = format!("test.roots contains no .rc files. {TEST_ROOTS}");
            return check("test_roots", Status::Mismatch, None, None, hint);
        }
        found.len()
    } else {
        0
    };
    let version = format!(
        "{}, {}",
        count(roots.len(), "root", "roots"),
        count(total, ".rc file", ".rc files")
    );
    listed(
        "test_roots",
        "test roots",
        root,
        &missing,
        &bad,
        version,
        TEST_ROOTS,
    )
}

fn dependencies(m: &Manifest) -> Check {
    let base = fs::canonicalize(m.root()).unwrap_or_else(|_| m.root().to_owned());
    let (mut missing, mut bad) = (Vec::new(), Vec::new());
    for (name, rel) in &m.dependencies {
        let path = base.join(rel);
        let Ok(meta) = fs::metadata(&path) else {
            missing.push(format!("{name} ({})", rel.display()));
            continue;
        };
        if !meta.is_dir() {
            bad.push(format!("{name} ({}) is not a directory", rel.display()));
        } else if sources(&path) == 0 {
            bad.push(format!("{name} ({}) contains no .rc files", rel.display()));
        }
    }
    if !m.remote_dependencies.is_empty() {
        let cache = default_cache_dir(m.root());
        match Lockfile::read(m.root()) {
            Ok(None) => missing.push(format!("{LOCK_FILE} is missing")),
            Err(err) => bad.push(err),
            Ok(Some(lock)) => match lock.verify_matches(&m.remote_dependencies) {
                Err(err) => bad.push(err),
                Ok(()) => {
                    for (name, entry) in &lock.dependencies {
                        let cached = cache_path(&cache, entry);
                        if !cached.is_dir() {
                            missing.push(format!("{name} (cache missing at {})", cached.display()));
                        } else {
                            match verify_cached(&cache, entry) {
                                Ok(path) if sources(&path) == 0 => bad.push(format!(
                                    "{name} ({}) contains no .rc files",
                                    path.display()
                                )),
                                Ok(_) => {}
                                Err(err) => bad.push(err),
                            }
                        }
                    }
                }
            },
        }
    }
    let version = count(m.dependency_count(), "dependency", "dependencies");
    listed(
        "dependencies",
        "dependencies",
        m.root(),
        &missing,
        &bad,
        version,
        DEPS,
    )
}

pub(super) fn checks(dir: &Path) -> Vec<Check> {
    let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    let path = dir.join(FILE);
    let mut out = Vec::new();
    let parsed = match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            out.push(check(
                "manifest",
                Status::Missing,
                None,
                None,
                MANIFEST.into(),
            ));
            None
        }
        _ => match manifest(&path) {
            Ok(m) => {
                let edition = format!("edition {}", m.edition.unwrap_or(DEFAULT_EDITION));
                out.push(check(
                    "manifest",
                    Status::Ok,
                    Some(path),
                    Some(edition),
                    MANIFEST.into(),
                ));
                Some(m)
            }
            Err(e) => {
                let hint = format!("{e}. Fix recant.toml.");
                out.push(check("manifest", Status::Mismatch, Some(path), None, hint));
                None
            }
        },
    };
    let n = sources(&dir);
    out.push(if n > 0 {
        let version = Some(count(n, ".rc file", ".rc files"));
        check(
            "sources",
            Status::Ok,
            Some(dir.clone()),
            version,
            SOURCES.into(),
        )
    } else {
        check(
            "sources",
            Status::Missing,
            Some(dir.clone()),
            None,
            SOURCES.into(),
        )
    });
    if let Some(m) = parsed {
        if let Some(rel) = &m.energy.budgets {
            out.push(energy("budgets", m.root(), rel, BUDGETS, budgets));
        }
        if let Some(rel) = &m.energy.params {
            out.push(energy("params", m.root(), rel, PARAMS, params));
        }
        if let Some(rel) = &m.energy.lock {
            out.push(lockfile(m.root(), rel));
        }
        if let Some(roots) = &m.test_roots {
            out.push(test_roots(m.root(), roots));
        }
        if m.dependency_count() > 0 {
            out.push(dependencies(&m));
        }
    }
    if let Some(agent_check) = super::agent::project_optional_check(&dir) {
        out.push(agent_check);
    }
    out
}
