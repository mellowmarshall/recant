//! Pure-Rust scanner for a Cargo workspace's crate dependency DAG and
//! each crate's internal Rust module sub-DAG.
//!
//! Reads `Cargo.toml` manifests and `src/` trees directly with `std::fs`
//! (zero external dependencies, deterministic `BTreeSet` ordering, no
//! hash-order nondeterminism).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::arch_rust::{ModuleNode, count_rs_tree, scan_crate_modules};

/// Architectural layer band for workspace crates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Band {
    /// Shared primitives, meters, reference workloads, golden emulators.
    Foundation,
    /// Surface syntax, R-MIR, frontends (LLVM/ONNX), backend, optimizer.
    Compiler,
    /// Analytic models, ASAP7 SPICE, netlists, layout, pipeline, engine, CMOS baseline.
    Silicon,
    /// Formal SMT proofs, visualization, CLI driver.
    Verify,
}

impl Band {
    /// Stable lowercase key for CSS classes and `data-band` attributes.
    pub fn key(self) -> &'static str {
        match self {
            Band::Foundation => "foundation",
            Band::Compiler => "compiler",
            Band::Silicon => "silicon",
            Band::Verify => "verify",
        }
    }

    /// Human-readable label for legends and filters.
    pub fn label(self) -> &'static str {
        match self {
            Band::Foundation => "Foundation",
            Band::Compiler => "Compiler",
            Band::Silicon => "Physics & Silicon",
            Band::Verify => "Verify & Driver",
        }
    }

    /// Palette series slot index (`0..=7`) from `crate::palette`.
    pub fn slot(self) -> usize {
        match self {
            Band::Foundation => 0,
            Band::Compiler => 2,
            Band::Silicon => 3,
            Band::Verify => 6,
        }
    }

    /// All four bands in canonical order.
    pub const ALL: [Band; 4] = [
        Band::Foundation,
        Band::Compiler,
        Band::Silicon,
        Band::Verify,
    ];
}

/// One Cargo crate in the scanned workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateArch {
    /// Cargo package name.
    pub name: String,
    /// Relative path from workspace root (with `/` separators).
    pub rel_path: String,
    /// Package description from `Cargo.toml`.
    pub description: String,
    /// Architectural band.
    pub band: Band,
    /// Total `.rs` source files under `src/`.
    pub files: usize,
    /// Total code lines under `src/`.
    pub loc: usize,
    /// Workspace-internal normal dependencies (`[dependencies]`).
    pub deps: Vec<String>,
    /// Workspace-internal dev dependencies (`[dev-dependencies]`).
    pub dev_deps: Vec<String>,
    /// Total declared top-level Rust modules before clustering.
    pub raw_module_count: usize,
    /// Whether `modules` were grouped by shared `_` prefix stem.
    pub clustered: bool,
    /// Internal module (or cluster) nodes, sorted by name.
    pub modules: Vec<ModuleNode>,
}

/// The complete scanned architecture of a Cargo workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceArch {
    /// Workspace directory name.
    pub workspace_name: String,
    /// All scanned crates, sorted by name.
    pub crates: Vec<CrateArch>,
    /// Sum of `files` across all crates.
    pub total_files: usize,
    /// Sum of `loc` across all crates.
    pub total_loc: usize,
}

/// Walk upward from `start` until a `Cargo.toml` containing `[workspace]`
/// is found.
pub fn find_workspace_root(start: &Path) -> Result<PathBuf, String> {
    let mut cur =
        fs::canonicalize(start).map_err(|e| format!("cannot resolve {}: {e}", start.display()))?;
    loop {
        let cargo = cur.join("Cargo.toml");
        if cargo.is_file() {
            let text = fs::read_to_string(&cargo)
                .map_err(|e| format!("cannot read {}: {e}", cargo.display()))?;
            if text.lines().any(|l| l.trim() == "[workspace]") {
                return Ok(cur);
            }
        }
        if !cur.pop() {
            return Err(format!(
                "no Cargo workspace root found above {}",
                start.display()
            ));
        }
    }
}

/// Scan a Cargo workspace rooted at `root`. When `unclustered` is false,
/// crates with more than [`crate::arch_rust::CLUSTER_THRESHOLD`] top-level
/// modules are grouped by shared `_` prefix stem.
pub fn scan_workspace(root: &Path, unclustered: bool) -> Result<WorkspaceArch, String> {
    let root =
        fs::canonicalize(root).map_err(|e| format!("cannot resolve {}: {e}", root.display()))?;
    let root_toml = root.join("Cargo.toml");
    let root_text = fs::read_to_string(&root_toml)
        .map_err(|e| format!("cannot read {}: {e}", root_toml.display()))?;
    let member_dirs = expand_workspace_members(&root, &root_text)?;
    if member_dirs.is_empty() {
        return Err(format!(
            "{} declares no readable workspace members",
            root_toml.display()
        ));
    }

    let mut parsed = Vec::new();
    let mut known = BTreeSet::new();
    for dir in member_dirs {
        let manifest = dir.join("Cargo.toml");
        let text = fs::read_to_string(&manifest)
            .map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
        let pkg = parse_member_manifest(&text)
            .ok_or_else(|| format!("{}: missing [package] name", manifest.display()))?;
        known.insert(pkg.name.clone());
        parsed.push((dir, pkg));
    }

    let mut crates = Vec::with_capacity(parsed.len());
    for (dir, pkg) in parsed {
        let deps: Vec<String> = pkg
            .deps
            .into_iter()
            .filter(|d| known.contains(d) && d != &pkg.name)
            .collect();
        let dev_deps: Vec<String> = pkg
            .dev_deps
            .into_iter()
            .filter(|d| known.contains(d) && d != &pkg.name)
            .collect();
        let src_dir = dir.join("src");
        let (files, loc) = count_rs_tree(&src_dir);
        let (raw_module_count, clustered, modules) = scan_crate_modules(&src_dir, unclustered);
        let rel_path = dir
            .strip_prefix(&root)
            .unwrap_or(&dir)
            .to_string_lossy()
            .replace('\\', "/");
        let band = classify_band(&pkg.name);
        crates.push(CrateArch {
            name: pkg.name,
            rel_path,
            description: pkg.description,
            band,
            files,
            loc,
            deps,
            dev_deps,
            raw_module_count,
            clustered,
            modules,
        });
    }

    crates.sort_by(|a, b| a.name.cmp(&b.name));
    let total_files = crates.iter().map(|c| c.files).sum();
    let total_loc = crates.iter().map(|c| c.loc).sum();
    let workspace_name = common_crate_prefix(&crates).unwrap_or_else(|| "workspace".to_string());
    Ok(WorkspaceArch {
        workspace_name,
        crates,
        total_files,
        total_loc,
    })
}

fn common_crate_prefix(crates: &[CrateArch]) -> Option<String> {
    if crates.len() < 2 {
        return None;
    }
    let first = crates[0].name.split('-').next()?;
    if first.is_empty() {
        return None;
    }
    let prefix = format!("{first}-");
    let matches = crates
        .iter()
        .filter(|c| c.name == first || c.name.starts_with(&prefix))
        .count();
    if matches * 2 >= crates.len() {
        Some(first.to_string())
    } else {
        None
    }
}

fn classify_band(name: &str) -> Band {
    match name {
        "recant-syntax" | "recant-mir" | "recant-backend" | "recant-opt" | "recant-lift"
        | "recant-onnx" => Band::Compiler,
        "recant-sim"
        | "recant-energy"
        | "recant-spice"
        | "recant-netlist"
        | "recant-layout"
        | "recant-core-model"
        | "recant-engine"
        | "recant-baseline"
        | "recant-baseline-firmware" => Band::Silicon,
        "recant-smt" | "recant-viz" | "recant-cli" => Band::Verify,
        _ => Band::Foundation,
    }
}

struct ParsedManifest {
    name: String,
    description: String,
    deps: BTreeSet<String>,
    dev_deps: BTreeSet<String>,
}

fn expand_workspace_members(root: &Path, text: &str) -> Result<Vec<PathBuf>, String> {
    let mut in_workspace = false;
    let mut collecting = false;
    let mut buf = String::new();
    for raw_line in text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && !collecting {
            in_workspace = line == "[workspace]";
            continue;
        }
        if !in_workspace {
            continue;
        }
        if !collecting {
            if let Some(rest) = line.strip_prefix("members")
                && let Some(eq) = rest.trim_start().strip_prefix('=')
            {
                collecting = true;
                buf.push_str(eq.trim());
                if buf.contains(']') {
                    break;
                }
            }
        } else {
            buf.push(' ');
            buf.push_str(line);
            if line.contains(']') {
                break;
            }
        }
    }
    let patterns = extract_quoted_strings(&buf);
    let mut dirs = BTreeSet::new();
    for pat in patterns {
        if let Some(prefix) = pat.strip_suffix("/*") {
            let base = root.join(prefix);
            if let Ok(entries) = fs::read_dir(&base) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() && p.join("Cargo.toml").is_file() {
                        dirs.insert(p);
                    }
                }
            }
        } else {
            let p = root.join(&pat);
            if p.is_dir() && p.join("Cargo.toml").is_file() {
                dirs.insert(p);
            }
        }
    }
    Ok(dirs.into_iter().collect())
}

fn parse_member_manifest(text: &str) -> Option<ParsedManifest> {
    let mut section = String::new();
    let mut name = String::new();
    let mut description = String::new();
    let mut deps = BTreeSet::new();
    let mut dev_deps = BTreeSet::new();

    for raw_line in text.lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            if let Some(dep) = section.strip_prefix("dependencies.") {
                deps.insert(dep.split('.').next().unwrap_or(dep).trim().to_string());
            } else if let Some(dep) = section.strip_prefix("dev-dependencies.") {
                dev_deps.insert(dep.split('.').next().unwrap_or(dep).trim().to_string());
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().trim_matches('"');
        let val = v.trim();
        match section.as_str() {
            "package" => {
                if key == "name" {
                    if let Some(s) = first_quoted(val) {
                        name = s;
                    }
                } else if key == "description"
                    && let Some(s) = first_quoted(val)
                {
                    description = s;
                }
            }
            "dependencies" => {
                deps.insert(key.to_string());
            }
            "dev-dependencies" => {
                dev_deps.insert(key.to_string());
            }
            _ => {}
        }
    }

    if name.is_empty() {
        return None;
    }
    Some(ParsedManifest {
        name,
        description,
        deps,
        dev_deps,
    })
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut esc = false;
    for (i, ch) in line.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
        } else if ch == '"' {
            in_str = true;
        } else if ch == '#' {
            return &line[..i];
        }
    }
    line
}

fn first_quoted(s: &str) -> Option<String> {
    extract_quoted_strings(s).into_iter().next()
}

fn extract_quoted_strings(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_str = false;
    let mut esc = false;
    for ch in s.chars() {
        if in_str {
            if esc {
                cur.push(ch);
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                out.push(std::mem::take(&mut cur));
                in_str = false;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_str = true;
        }
    }
    out
}
