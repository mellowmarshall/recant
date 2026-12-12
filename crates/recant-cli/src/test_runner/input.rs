#![doc = "Discovery, stdin loading, manifest pre-validation, and shared source/manifest caching for `recant test`."]

use crate::args_test::TestCmd;
use crate::doc_cache::{DocCache, canonicalize_or_virtual, resolve_virtual_path};
use crate::exit::Exit;
use crate::{project, stages};
use recant_syntax::manifest::{FILE as MANIFEST_FILE, Manifest};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) struct TestSource {
    pub(super) label: String,
    pub(super) parse_path: PathBuf,
    pub(super) display_path: Option<PathBuf>,
    pub(super) lookup_key: Option<PathBuf>,
    pub(super) src: Option<String>,
    pub(super) manifest: Option<Result<Option<Manifest>, String>>,
    pub(super) is_stdin: bool,
    pub(super) unnamed_stdin: bool,
}

pub(super) struct PreparedSuite {
    pub(super) sources: Vec<TestSource>,
    pub(super) errors: Vec<String>,
    pub(super) cache: DocCache,
    pub(super) has_budgets: bool,
}

fn dir_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn read_stdin(display: &str) -> Result<String, Exit> {
    std::io::read_to_string(std::io::stdin()).map_err(|e| {
        let label = if display == "-" {
            "stdin".to_owned()
        } else {
            format!("{display} (stdin)")
        };
        stages::fail(Exit::Io, format!("{label}: {e}"))
    })
}

pub(super) fn load_source(
    source: &TestSource,
    cache: &mut DocCache,
) -> Result<Result<String, String>, Exit> {
    if source.is_stdin && source.src.is_none() {
        return read_stdin(&source.label).map(Ok);
    }
    Ok(cache.load_path(
        &source.label,
        &source.parse_path,
        source.display_path.as_deref(),
        source.lookup_key.as_deref(),
        source.src.as_deref(),
    ))
}

fn walk(
    path: &Path,
    explicit: bool,
    allow_dash: bool,
    stdin_virtual: Option<&Path>,
    paths: &mut BTreeSet<PathBuf>,
    errors: &mut Vec<String>,
) -> std::io::Result<()> {
    if let Some(target_virtual) = stdin_virtual
        && resolve_virtual_path(&path.to_string_lossy()).as_deref() == Some(target_virtual)
    {
        return Ok(());
    }
    let kind = fs::symlink_metadata(path)?.file_type();
    let rc = path.extension().is_some_and(|e| e == "rc")
        || (explicit && allow_dash && path.file_name().is_some_and(|n| n == "-"));
    if kind.is_symlink() && !explicit && !rc {
        return Ok(());
    }
    let target = if kind.is_symlink() {
        fs::metadata(path)?.file_type()
    } else {
        kind
    };
    if target.is_dir() {
        let excluded = path
            .file_name()
            .is_some_and(|n| n == "target" || n.as_encoded_bytes().starts_with(b"."));
        if !explicit && (kind.is_symlink() || excluded) {
            return Ok(());
        }
        for entry in fs::read_dir(path)? {
            let child = entry?.path();
            if let Err(e) = walk(&child, false, allow_dash, stdin_virtual, paths, errors) {
                errors.push(format!("{}: {e}", child.display()));
            }
        }
    } else if target.is_file() && rc {
        paths.insert(path.to_owned());
    } else if explicit {
        errors.push(format!(
            "{}: expected a .rc file or directory",
            path.display()
        ));
    }
    Ok(())
}

pub(crate) fn discover(
    args: &[String],
    filter: Option<&str>,
    errors: &mut Vec<String>,
) -> Vec<String> {
    discover_entries(args, filter, false, None, true, errors)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

pub(crate) fn discover_any(args: &[String], errors: &mut Vec<String>) -> Vec<String> {
    discover_entries(args, None, false, None, false, errors)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

fn discover_entries(
    args: &[String],
    filter: Option<&str>,
    allow_dash: bool,
    stdin_virtual: Option<&Path>,
    require_non_empty: bool,
    errors: &mut Vec<String>,
) -> Vec<(String, PathBuf)> {
    let mut paths = BTreeSet::new();
    for arg in args {
        if let Err(e) = walk(
            Path::new(arg),
            true,
            allow_dash,
            stdin_virtual,
            &mut paths,
            errors,
        ) {
            errors.push(format!("{arg}: {e}"));
        }
    }
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    for path in paths {
        let Some(name) = path.to_str() else {
            errors.push(format!("{path:?}: the path is not UTF-8"));
            continue;
        };
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        match fs::canonicalize(&path) {
            Ok(key) => {
                if seen.insert(key.clone()) {
                    selected.push((name.to_owned(), key));
                }
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    errors.sort();
    if require_non_empty && selected.is_empty() && errors.is_empty() {
        errors.push("no .rc files matched the selected paths and filter".into());
    }
    selected
}

fn roots(manifest: &Manifest) -> Result<Option<Vec<String>>, String> {
    manifest
        .test_roots
        .as_ref()
        .map(|roots| {
            roots
                .iter()
                .map(|p| project::path_text(manifest.root().join(p)))
                .collect()
        })
        .transpose()
}

/// Discover the files under a project's configured test roots or its root directory.
pub fn project_sources(manifest: &Manifest) -> Result<Vec<String>, String> {
    let paths = roots(manifest)?.unwrap_or(vec![project::path_text(manifest.root().to_owned())?]);
    let mut errors = Vec::new();
    let files = discover(&paths, None, &mut errors);
    if errors.is_empty() {
        Ok(files)
    } else {
        Err(errors.join("\n"))
    }
}

fn discover_manifest(
    dir: &Path,
    cache: &mut DocCache,
    dir_manifests: &mut HashMap<PathBuf, Result<Option<Manifest>, String>>,
    bad_manifests: &mut HashMap<PathBuf, String>,
) -> Result<Option<Manifest>, String> {
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let key = fs::canonicalize(&abs).unwrap_or(abs);
    if let Some(cached) = dir_manifests.get(&key) {
        return cached.clone();
    }
    let mut cursor = key.clone();
    loop {
        let dir_cur = fs::canonicalize(&cursor).unwrap_or_else(|_| cursor.clone());
        let candidate = dir_cur.join(MANIFEST_FILE);
        if fs::symlink_metadata(&candidate).is_ok() {
            if let Some(err) = bad_manifests.get(&candidate) {
                let res = Err(err.clone());
                dir_manifests.insert(key, res.clone());
                return res;
            }
            break;
        }
        if fs::symlink_metadata(dir_cur.join(".git")).is_ok() {
            break;
        }
        let Some(parent) = dir_cur.parent() else {
            break;
        };
        if parent == dir_cur {
            break;
        }
        cursor = parent.to_path_buf();
    }
    let res = match Manifest::discover_reusing(&key, cache.manifests()) {
        Ok(found) => {
            if let Some(m) = &found {
                cache.insert_manifest(m.clone());
            }
            Ok(found)
        }
        Err(err) => {
            let msg = err.to_string();
            if err.path.file_name() == Some(OsStr::new(MANIFEST_FILE)) {
                bad_manifests.insert(err.path, msg.clone());
            }
            Err(msg)
        }
    };
    dir_manifests.insert(key, res.clone());
    res
}

pub(super) fn prepare(c: &TestCmd) -> Result<PreparedSuite, Exit> {
    if let Some(path) = c.stdin_filepath.as_deref()
        && fs::metadata(path).is_ok_and(|m| m.is_dir())
    {
        return Err(stages::fail(
            Exit::Usage,
            format!("{path}: expected a file path, found a directory"),
        ));
    }

    let mut errors = Vec::new();
    let mut cache = DocCache::default();
    let default_roots = |cache: &mut DocCache| -> Result<Vec<String>, String> {
        let project = Manifest::discover(Path::new(".")).map_err(|e| e.to_string())?;
        if let Some(m) = &project {
            cache.insert_manifest(m.clone());
        }
        Ok(project
            .as_ref()
            .map(roots)
            .transpose()?
            .flatten()
            .unwrap_or_else(|| vec![".".into()]))
    };

    let stdin_name = c.stdin_filepath.as_deref().unwrap_or("-");
    let stdin_virtual = c.stdin_filepath.as_deref().and_then(resolve_virtual_path);
    let stdin_lookup = c
        .stdin_filepath
        .as_deref()
        .and_then(canonicalize_or_virtual);

    let disk_entries = if c.paths.is_empty() && c.stdin {
        Vec::new()
    } else {
        let args = if c.paths.is_empty() {
            default_roots(&mut cache).map_err(|e| stages::fail(Exit::Diagnostics, e))?
        } else {
            c.paths.clone()
        };
        discover_entries(
            &args,
            c.filter.as_deref(),
            true,
            stdin_virtual.as_deref(),
            !c.stdin,
            &mut errors,
        )
    };

    let mut sources: Vec<TestSource> = disk_entries
        .into_iter()
        .map(|(name, canon)| TestSource {
            parse_path: PathBuf::from(&name),
            label: name,
            display_path: Some(canon.clone()),
            lookup_key: Some(canon),
            src: None,
            manifest: None,
            is_stdin: false,
            unnamed_stdin: false,
        })
        .collect();

    let stdin_parse_path = c
        .stdin_filepath
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_default();
    let stdin_included = c.stdin && c.filter.as_deref().is_none_or(|f| stdin_name.contains(f));
    if stdin_included {
        sources.retain(|e| {
            !(stdin_lookup.is_some() && e.lookup_key == stdin_lookup)
                && !(stdin_virtual.is_some() && e.display_path == stdin_virtual)
        });
        sources.push(TestSource {
            label: stdin_name.to_owned(),
            parse_path: stdin_parse_path.clone(),
            display_path: stdin_virtual.clone(),
            lookup_key: stdin_lookup.clone(),
            src: None,
            manifest: None,
            is_stdin: true,
            unnamed_stdin: c.stdin_filepath.is_none(),
        });
    } else if c.stdin && sources.is_empty() && errors.is_empty() {
        errors.push("no .rc files matched the selected paths and filter".into());
    }

    let mut dir_manifests = HashMap::new();
    let mut bad_manifests = HashMap::new();
    for source in &mut sources {
        let dir = if source.parse_path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir_of(&source.parse_path)
        };
        source.manifest = Some(discover_manifest(
            dir,
            &mut cache,
            &mut dir_manifests,
            &mut bad_manifests,
        ));
    }

    let has_budgets = c.budgets.is_some()
        || sources.iter().any(|s| {
            matches!(
                &s.manifest,
                Some(Ok(Some(m))) if m.energy.budgets.is_some()
            )
        });
    if c.params.is_some() && !c.doc && !has_budgets {
        return Err(stages::fail(
            Exit::Usage,
            format!("`--params` needs --budgets {}", crate::args::HINT),
        ));
    }

    if c.stdin && c.stdin_filepath.is_some() {
        let active = match sources
            .iter()
            .position(|s| matches!(s.manifest, Some(Err(_))))
        {
            Some(i) if c.fail_fast && !c.list => &sources[..=i],
            _ => &sources[..],
        };
        let stdin_runnable = active
            .iter()
            .any(|s| s.is_stdin && !matches!(s.manifest, Some(Err(_))));
        let disk_overlay_needed = !c.list
            && active
                .iter()
                .any(|s| !s.is_stdin && !matches!(s.manifest, Some(Err(_))));
        if stdin_runnable || disk_overlay_needed {
            let stdin_src = read_stdin(stdin_name)?;
            cache.insert_source(
                &stdin_parse_path,
                stdin_virtual.as_deref(),
                stdin_lookup.as_deref(),
                stdin_src.clone(),
            );
            for source in &mut sources {
                if source.is_stdin {
                    source.src = Some(stdin_src.clone());
                }
            }
        }
    }

    Ok(PreparedSuite {
        sources,
        errors,
        cache,
        has_budgets,
    })
}
