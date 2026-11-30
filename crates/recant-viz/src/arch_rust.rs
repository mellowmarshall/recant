//! Rust source-tree scanner for `arch_scan`: counts code lines, extracts
//! declared top-level modules and intra-crate `crate::<mod>` / `crate::{…}`
//! references, and groups large module sets by shared `_` prefix stem.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::arch_lex::{count_rust_code_lines, is_ident_byte, strip_rust_noise};

/// Threshold above which a crate's internal modules are automatically
/// grouped by shared `_` prefix stem unless `--unclustered` is passed.
pub const CLUSTER_THRESHOLD: usize = 28;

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

/// Count `.rs` files and code lines recursively under `dir`.
pub(crate) fn count_rs_tree(dir: &Path) -> (usize, usize) {
    let mut files = 0usize;
    let mut loc = 0usize;
    for path in collect_rs_files(dir) {
        files += 1;
        if let Ok(text) = fs::read_to_string(&path) {
            loc += count_rust_code_lines(&text);
        }
    }
    (files, loc)
}

/// Scan `src_dir` for declared top-level modules (`mod <name>;`) and their
/// intra-crate dependency edges (`crate::<name>` and `crate::{...}`).
pub(crate) fn scan_crate_modules(
    src_dir: &Path,
    unclustered: bool,
) -> (usize, bool, Vec<ModuleNode>) {
    let entry = if src_dir.join("lib.rs").is_file() {
        src_dir.join("lib.rs")
    } else if src_dir.join("main.rs").is_file() {
        src_dir.join("main.rs")
    } else {
        return (0, false, Vec::new());
    };
    let Ok(entry_text) = fs::read_to_string(&entry) else {
        return (0, false, Vec::new());
    };
    let clean_entry = strip_rust_noise(&entry_text);
    let mod_names = parse_mod_decls(&clean_entry);
    let mod_set: BTreeSet<String> = mod_names.iter().cloned().collect();
    let raw_count = mod_set.len();
    if raw_count == 0 {
        return (0, false, Vec::new());
    }

    let mut raw_nodes = Vec::with_capacity(raw_count);
    for name in &mod_set {
        let rs_file = src_dir.join(format!("{name}.rs"));
        let rs_dir = src_dir.join(name);
        let mut paths = Vec::new();
        if rs_file.is_file() {
            paths.push(rs_file);
        }
        if rs_dir.is_dir() {
            paths.extend(collect_rs_files(&rs_dir));
        }
        let mut files = 0usize;
        let mut loc = 0usize;
        let mut deps = BTreeSet::new();
        for p in paths {
            files += 1;
            if let Ok(text) = fs::read_to_string(&p) {
                loc += count_rust_code_lines(&text);
                let clean = strip_rust_noise(&text);
                for target in extract_crate_refs(&clean) {
                    if target != *name && mod_set.contains(&target) {
                        deps.insert(target);
                    }
                }
            }
        }
        raw_nodes.push(ModuleNode {
            name: name.clone(),
            files,
            loc,
            members: vec![name.clone()],
            deps: deps.into_iter().collect(),
        });
    }

    if !unclustered && raw_nodes.len() > CLUSTER_THRESHOLD {
        (raw_count, true, cluster_modules(&raw_nodes))
    } else {
        (raw_count, false, raw_nodes)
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

fn parse_mod_decls(clean: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    for line in clean.lines() {
        let mut t = line.trim();
        while let Some(after_attr) = t.strip_prefix("#[") {
            let Some(end) = after_attr.find(']') else {
                break;
            };
            t = after_attr[end + 1..].trim_start();
        }
        let rest = if let Some(r) = t.strip_prefix("pub(") {
            match r.find(')') {
                Some(i) => r[i + 1..].trim_start(),
                None => continue,
            }
        } else if let Some(r) = t.strip_prefix("pub ") {
            r.trim_start()
        } else {
            t
        };
        if let Some(after) = rest.strip_prefix("mod ") {
            let ident: String = after
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let tail = after.trim_start()[ident.len()..].trim_start();
            if !ident.is_empty() && tail.starts_with(';') {
                out.insert(ident);
            }
        }
    }
    out.into_iter().collect()
}

fn extract_crate_refs(clean: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = clean.as_bytes();
    let needle = b"crate::";
    let mut i = 0;
    while i + needle.len() < bytes.len() {
        if &bytes[i..i + needle.len()] == needle && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut j = i + needle.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'{' {
                j = extract_grouped_refs(clean, j + 1, &mut out);
                i = j;
                continue;
            }
            let start = j;
            while j < bytes.len() && is_ident_byte(bytes[j]) {
                j += 1;
            }
            if j > start {
                out.push(clean[start..j].to_string());
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Extract leading top-level module identifiers from `crate::{a::X, b, c::{D}}`.
fn extract_grouped_refs(clean: &str, mut i: usize, out: &mut Vec<String>) -> usize {
    let b = clean.as_bytes();
    let mut depth = 1usize;
    let mut expect_head = true;
    while i < b.len() && depth > 0 {
        match b[i] {
            b'{' => {
                depth += 1;
                expect_head = false;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                i += 1;
            }
            b',' if depth == 1 => {
                expect_head = true;
                i += 1;
            }
            c if c.is_ascii_whitespace() => {
                i += 1;
            }
            _ if depth == 1 && expect_head && (b[i].is_ascii_alphabetic() || b[i] == b'_') => {
                let start = i;
                while i < b.len() && is_ident_byte(b[i]) {
                    i += 1;
                }
                let ident = &clean[start..i];
                if ident != "self" {
                    out.push(ident.to_string());
                }
                expect_head = false;
            }
            _ => {
                if depth == 1 {
                    expect_head = false;
                }
                i += 1;
            }
        }
    }
    i
}
