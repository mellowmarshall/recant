//! Rust source-tree scanner for `arch_scan`: counts code lines, extracts
//! declared top-level modules and intra-crate `crate::<mod>` / `crate::{…}`
//! references, and groups large module sets by shared `_` prefix stem.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::arch_lex::{count_rust_code_lines, scan_entry_file, scan_rust_file};

/// Threshold above which a crate's internal modules are automatically
/// grouped by shared `_` prefix stem unless `--unclustered` is passed.
pub const CLUSTER_THRESHOLD: usize = 32;

/// One node in a crate's internal module (or clustered subsystem) sub-DAG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleNode {
    /// Module or cluster identifier.
    pub name: String,
    /// Number of `.rs` source files covered by this node.
    pub files: usize,
    /// Non-blank, non-comment Rust code lines covered by this node.
    pub loc: usize,
    /// Constituent top-level modules (length 1 when unclustered).
    pub members: Vec<String>,
    /// Internal sibling nodes that this node references (`crate::<dep>`).
    pub deps: Vec<String>,
}

pub(crate) struct SrcScan {
    pub files: usize,
    pub loc: usize,
    pub raw_module_count: usize,
    pub clustered: bool,
    pub modules: Vec<ModuleNode>,
}

pub(crate) fn scan_src_tree(src_dir: &Path, unclustered: bool) -> SrcScan {
    let all_paths = collect_rs_files(src_dir);
    let total_files = all_paths.len();
    let lib_path = src_dir.join("lib.rs");
    let main_path = src_dir.join("main.rs");
    let entry_idx = all_paths
        .iter()
        .position(|p| *p == lib_path)
        .or_else(|| all_paths.iter().position(|p| *p == main_path));

    let mut total_loc = 0usize;
    let mut mod_set = BTreeSet::new();
    let mut entry_self_text = None;

    if let Some(idx) = entry_idx
        && let Ok(text) = fs::read_to_string(&all_paths[idx])
    {
        total_loc += scan_entry_file(&text, &mut mod_set);
        if module_owner(src_dir, &all_paths[idx], &mod_set).is_some() {
            entry_self_text = Some(text);
        }
    }

    let raw_count = mod_set.len();
    if raw_count == 0 {
        for (idx, p) in all_paths.iter().enumerate() {
            if Some(idx) == entry_idx {
                continue;
            }
            if let Ok(text) = fs::read_to_string(p) {
                total_loc += count_rust_code_lines(&text);
            }
        }
        return SrcScan {
            files: total_files,
            loc: total_loc,
            raw_module_count: 0,
            clustered: false,
            modules: Vec::new(),
        };
    }

    let mut acc: BTreeMap<&str, (usize, usize, BTreeSet<String>)> = mod_set
        .iter()
        .map(|name| (name.as_str(), (0, 0, BTreeSet::new())))
        .collect();

    for (idx, p) in all_paths.iter().enumerate() {
        if Some(idx) == entry_idx {
            if let Some(owner) = module_owner(src_dir, p, &mod_set)
                && let Some(entry) = acc.get_mut(owner)
            {
                entry.0 += 1;
                if let Some(text) = &entry_self_text {
                    entry.1 += scan_rust_file(text, &mod_set, &mut entry.2);
                }
            }
            continue;
        }
        if let Some(owner) = module_owner(src_dir, p, &mod_set)
            && let Some(entry) = acc.get_mut(owner)
        {
            entry.0 += 1;
            if let Ok(text) = fs::read_to_string(p) {
                let loc = scan_rust_file(&text, &mod_set, &mut entry.2);
                total_loc += loc;
                entry.1 += loc;
            }
        } else if let Ok(text) = fs::read_to_string(p) {
            total_loc += count_rust_code_lines(&text);
        }
    }

    let raw_nodes: Vec<ModuleNode> = acc
        .into_iter()
        .map(|(name, (files, loc, mut deps))| {
            deps.remove(name);
            ModuleNode {
                name: name.to_string(),
                files,
                loc,
                members: vec![name.to_string()],
                deps: deps.into_iter().collect(),
            }
        })
        .collect();

    let (clustered, modules) = if !unclustered && raw_nodes.len() > CLUSTER_THRESHOLD {
        (true, cluster_modules(&raw_nodes))
    } else {
        (false, raw_nodes)
    };

    SrcScan {
        files: total_files,
        loc: total_loc,
        raw_module_count: raw_count,
        clustered,
        modules,
    }
}

fn module_owner<'a>(src: &Path, path: &Path, mods: &'a BTreeSet<String>) -> Option<&'a str> {
    let rel = path.strip_prefix(src).ok()?;
    let mut comps = rel.components();
    let first = comps.next()?.as_os_str().to_str()?;
    if comps.next().is_some() {
        mods.get(first).map(String::as_str)
    } else {
        let stem = first.strip_suffix(".rs")?;
        mods.get(stem).map(String::as_str)
    }
}

fn collect_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            out.extend(collect_rs_files(&p));
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
    out
}

fn cluster_modules(nodes: &[ModuleNode]) -> Vec<ModuleNode> {
    let mut prefix_counts: BTreeMap<String, usize> = BTreeMap::new();
    for n in nodes {
        let stem = n.name.split('_').next().unwrap_or(&n.name);
        *prefix_counts.entry(stem.to_string()).or_default() += 1;
    }
    let mut to_cluster: BTreeMap<String, String> = BTreeMap::new();
    for n in nodes {
        let stem = n.name.split('_').next().unwrap_or(&n.name);
        let group = if prefix_counts.get(stem).copied().unwrap_or(0) >= 2 {
            stem.to_string()
        } else {
            n.name.clone()
        };
        to_cluster.insert(n.name.clone(), group);
    }

    let mut grouped: BTreeMap<String, (usize, usize, Vec<String>, BTreeSet<String>)> =
        BTreeMap::new();
    for n in nodes {
        let g = to_cluster[&n.name].clone();
        let entry = grouped.entry(g.clone()).or_default();
        entry.0 += n.files;
        entry.1 += n.loc;
        entry.2.push(n.name.clone());
        for d in &n.deps {
            if let Some(dg) = to_cluster.get(d)
                && *dg != g
            {
                entry.3.insert(dg.clone());
            }
        }
    }

    grouped
        .into_iter()
        .map(|(name, (files, loc, mut members, deps))| {
            members.sort();
            ModuleNode {
                name,
                files,
                loc,
                members,
                deps: deps.into_iter().collect(),
            }
        })
        .collect()
}
