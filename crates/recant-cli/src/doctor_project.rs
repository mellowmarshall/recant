//! `recant doctor --project DIR`: the project's own `recant.toml` (never a
//! parent's), its `.rc` sources, and the energy files the manifest names.

use super::{Check, Status};
use crate::{energy_budget, profile_energy};
use recant_syntax::edition::DEFAULT_EDITION;
use recant_syntax::manifest::{FILE, Manifest};
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MANIFEST: &str = "Run recant init to create recant.toml.";
const SOURCES: &str = "Add at least one .rc source file under this project.";
const BUDGETS: &str = "Fix the budget file that energy.budgets names in recant.toml.";
const PARAMS: &str = "Fix the parameter file that energy.params names in recant.toml.";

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
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                let skip = matches!(entry.file_name().to_str(), Some(".git" | "target"));
                if skip { 0 } else { sources(&entry.path()) }
            }
            Ok(kind) if kind.is_file() => {
                usize::from(entry.path().extension() == Some(OsStr::new("rc")))
            }
            _ => 0,
        })
        .sum()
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
        check("sources", Status::Ok, Some(dir), version, SOURCES.into())
    } else {
        check("sources", Status::Missing, Some(dir), None, SOURCES.into())
    });
    if let Some(m) = parsed {
        if let Some(rel) = &m.energy.budgets {
            out.push(energy("budgets", m.root(), rel, BUDGETS, budgets));
        }
        if let Some(rel) = &m.energy.params {
            out.push(energy("params", m.root(), rel, PARAMS, params));
        }
    }
    out
}
