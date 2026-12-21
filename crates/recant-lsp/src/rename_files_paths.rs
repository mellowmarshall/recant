//! Path mapping, symlink/directory precedence, virtual manifest/stdlib lookup,
//! and collision-safe import rewriting for `workspace/willRenameFiles` and
//! `workspace/didRenameFiles` (#1847).

use crate::imports::{entry_key, path_key, valid_named_module};
use crate::utf16::file_path;
use recant_syntax::manifest::{self, Manifest};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

const STDLIB_REL: &str = "spec/lang/examples/scoped";

#[derive(Clone, Debug)]
pub(crate) struct RawMove {
    pub(crate) old_uri: String,
    pub(crate) new_uri: String,
}

#[derive(Clone, Debug)]
pub(crate) struct FileMove {
    pub(crate) old_path: PathBuf,
    pub(crate) new_path: PathBuf,
    pub(crate) old_entry: PathBuf,
    pub(crate) new_entry: PathBuf,
    pub(crate) old_canon: PathBuf,
    pub(crate) new_canon: PathBuf,
    pub(crate) old_abs: PathBuf,
    pub(crate) new_abs: PathBuf,
    pub(crate) is_dir: bool,
    pub(crate) is_dir_link: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RenameMap {
    pub(crate) moves: Vec<FileMove>,
}

enum PreTarget {
    Std(PathBuf),
    Dep { name: String, path: PathBuf },
    Relative(PathBuf),
}

impl RenameMap {
    pub(crate) fn from_raw(raw_moves: &[RawMove]) -> Self {
        let mut moves = Vec::new();
        for item in raw_moves {
            let (Some(old_path), Some(new_path)) =
                (file_path(&item.old_uri), file_path(&item.new_uri))
            else {
                continue;
            };
            let old_abs = normalize_lexical(&old_path);
            let new_abs = normalize_lexical(&new_path);
            let old_entry = entry_key(&old_path);
            let new_entry = entry_key(&new_path);
            let old_canon = path_key(&old_path);
            let new_canon = path_key(&new_path);
            let old_meta = fs::symlink_metadata(&old_path).ok();
            let (is_dir, is_dir_link) = match old_meta {
                Some(m) => {
                    let dir = m.is_dir();
                    let link = !dir
                        && m.file_type().is_symlink()
                        && fs::metadata(&old_path).is_ok_and(|t| t.is_dir());
                    (dir, link)
                }
                None => {
                    let new_meta = fs::symlink_metadata(&new_path).ok();
                    let dir = new_meta.as_ref().is_some_and(fs::Metadata::is_dir)
                        || has_trailing_slash(&item.old_uri)
                        || has_trailing_slash(&item.new_uri);
                    let link = !dir
                        && new_meta.is_some_and(|m| m.file_type().is_symlink())
                        && fs::metadata(&new_path).is_ok_and(|t| t.is_dir());
                    (dir, link)
                }
            };
            moves.push(FileMove {
                old_path,
                new_path,
                old_entry,
                new_entry,
                old_canon,
                new_canon,
                old_abs,
                new_abs,
                is_dir,
                is_dir_link,
            });
        }
        Self { moves }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }

    pub(crate) fn map_entry(&self, path: &Path) -> PathBuf {
        let key = entry_key(path);
        let abs = normalize_lexical(path);
        self.map_forward(&key, &abs).unwrap_or(key)
    }

    fn map_forward(&self, key: &Path, abs: &Path) -> Option<PathBuf> {
        for m in self.moves.iter().rev() {
            if !m.is_dir && !m.is_dir_link && (key == m.old_entry || abs == m.old_abs) {
                return Some(m.new_entry.clone());
            }
        }
        let mut best: Option<(usize, usize, PathBuf)> = None;
        for (idx, m) in self.moves.iter().enumerate() {
            if !m.is_dir && !m.is_dir_link {
                continue;
            }
            let matched = if m.is_dir_link {
                strip_entry_prefix(abs, &m.old_entry)
                    .or_else(|| abs.strip_prefix(&m.old_abs).ok().map(Path::to_path_buf))
            } else {
                key.strip_prefix(&m.old_entry)
                    .ok()
                    .map(Path::to_path_buf)
                    .or_else(|| abs.strip_prefix(&m.old_abs).ok().map(Path::to_path_buf))
            };
            if let Some(rest) = matched {
                let depth = m.old_entry.components().count();
                let mapped = if rest.as_os_str().is_empty() {
                    m.new_entry.clone()
                } else {
                    m.new_entry.join(rest)
                };
                if best.as_ref().is_none_or(|(best_depth, best_idx, _)| {
                    (depth, idx) >= (*best_depth, *best_idx)
                }) {
                    best = Some((depth, idx, mapped));
                }
            }
        }
        best.map(|(_, _, path)| path)
    }

    fn reverse_map_entry(&self, target: &Path) -> Option<PathBuf> {
        let key = entry_key(target);
        let abs = normalize_lexical(target);
        for m in self.moves.iter().rev() {
            if !m.is_dir && !m.is_dir_link && (key == m.new_entry || abs == m.new_abs) {
                return Some(m.old_path.clone());
            }
        }
        let mut best: Option<(usize, usize, PathBuf)> = None;
        for (idx, m) in self.moves.iter().enumerate() {
            if !m.is_dir && !m.is_dir_link {
                continue;
            }
            let matched = if m.is_dir_link {
                strip_entry_prefix(&abs, &m.new_entry)
                    .or_else(|| abs.strip_prefix(&m.new_abs).ok().map(Path::to_path_buf))
            } else {
                key.strip_prefix(&m.new_entry)
                    .ok()
                    .map(Path::to_path_buf)
                    .or_else(|| abs.strip_prefix(&m.new_abs).ok().map(Path::to_path_buf))
            };
            if let Some(rest) = matched {
                let depth = m.new_entry.components().count();
                let orig = if rest.as_os_str().is_empty() {
                    m.old_path.clone()
                } else {
                    m.old_path.join(rest)
                };
                if best.as_ref().is_none_or(|(best_depth, best_idx, _)| {
                    (depth, idx) >= (*best_depth, *best_idx)
                }) {
                    best = Some((depth, idx, orig));
                }
            }
        }
        best.map(|(_, _, path)| path)
    }

    fn exists_after(&self, path: &Path) -> bool {
        let key = entry_key(path);
        let abs = normalize_lexical(path);
        if let Some(orig) = self.reverse_map_entry(path) {
            return fs::symlink_metadata(&orig).is_ok();
        }
        if let Some(dest) = self.map_forward(&key, &abs)
            && dest != key
        {
            return false;
        }
        fs::symlink_metadata(path).is_ok()
    }

    fn moved_away(&self, path: &Path) -> bool {
        let key = entry_key(path);
        let abs = normalize_lexical(path);
        self.map_forward(&key, &abs).is_some_and(|dest| dest != key)
    }

    pub(crate) fn touches_path(&self, path: &Path) -> bool {
        let key = entry_key(path);
        let canon = path_key(path);
        let abs = normalize_lexical(path);
        self.moves.iter().any(|m| {
            key == m.old_entry
                || key == m.new_entry
                || canon == m.old_canon
                || canon == m.new_canon
                || ((m.is_dir || m.is_dir_link)
                    && (key.starts_with(&m.old_entry)
                        || key.starts_with(&m.new_entry)
                        || canon.starts_with(&m.old_canon)
                        || canon.starts_with(&m.new_canon)
                        || abs.starts_with(&m.old_abs)
                        || abs.starts_with(&m.new_abs)))
        })
    }

    pub(crate) fn manifest_dirs(&self) -> BTreeSet<PathBuf> {
        let mut dirs = BTreeSet::new();
        for m in &self.moves {
            for p in [
                &m.old_path,
                &m.new_path,
                &m.old_entry,
                &m.new_entry,
                &m.old_canon,
                &m.new_canon,
            ] {
                if p.file_name().and_then(|n| n.to_str()) == Some(manifest::FILE)
                    && let Some(parent) = p.parent()
                {
                    dirs.insert(path_key(parent));
                }
            }
        }
        dirs
    }
}

pub(crate) fn rewrite_import(
    raw: &str,
    from_file: &Path,
    to_file: &Path,
    map: &RenameMap,
) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    let raw_path = Path::new(raw);
    if raw_path.has_root() || matches!(raw_path.components().next(), Some(Component::Prefix(_))) {
        return None;
    }
    let from_dir = parent_dir(from_file);
    let to_dir = parent_dir(to_file);
    let pre_manifest = Manifest::discover(from_dir).ok().flatten();
    let pre_target = resolve_pre_target(raw, from_file, from_dir, pre_manifest.as_ref())?;
    let (pre_raw, origin_std, origin_dep) = match pre_target {
        PreTarget::Std(p) => (p, true, None),
        PreTarget::Dep { name, path } => (path, false, Some(name)),
        PreTarget::Relative(p) => (p, false, None),
    };
    let pre_entry = entry_key(&pre_raw);
    let pre_abs = normalize_lexical(&pre_raw);
    let mapped = map.map_forward(&pre_entry, &pre_abs);
    let target_moved = mapped
        .as_ref()
        .is_some_and(|p| p != &pre_entry && p != &pre_abs);
    let post_target = mapped.unwrap_or(pre_entry);
    let from_entry = entry_key(from_file);
    let to_entry = entry_key(to_file);
    let importer_moved = to_entry != from_entry;
    if !importer_moved && !target_moved {
        return None;
    }
    let post_manifest = discover_post_manifest(to_dir, map);
    let post_std = post_stdlib_root(to_dir, post_manifest.as_ref(), map);
    let candidate = if origin_std
        && let Some(std_root) = &post_std
        && let Some(rel) = named_suffix(&post_target, std_root)
    {
        format!("std/{rel}")
    } else if let Some(dep_name) = origin_dep
        && let Some(project) = &post_manifest
        && let Some(rel) = dep_suffix(&post_target, project, &dep_name, map)
    {
        format!("{dep_name}/{rel}")
    } else {
        let rel = relative_path(to_dir, &post_target)?;
        guard_relative(rel, raw, post_manifest.as_ref())
    };
    if candidate == raw || has_invalid_string_char(&candidate) {
        return None;
    }
    Some(candidate)
}

fn resolve_pre_target(
    raw: &str,
    from_file: &Path,
    from_dir: &Path,
    manifest: Option<&Manifest>,
) -> Option<PreTarget> {
    if let Some((name, suffix)) = raw.split_once('/') {
        let module = Path::new(suffix);
        if name == "std" && valid_named_module(module) {
            let root = recant_syntax::stdlib_roots(from_file).into_iter().last()?;
            return Some(PreTarget::Std(root.join(module)));
        }
        if let Some(project) = manifest
            && let Some(dep_rel) = project.dependencies.get(name)
            && valid_named_module(module)
        {
            let dep_root = project.root().join(dep_rel);
            let direct = dep_root.join(module);
            let src = dep_root.join("src").join(module);
            let chosen =
                if fs::symlink_metadata(&direct).is_ok() || fs::symlink_metadata(&src).is_err() {
                    direct
                } else {
                    src
                };
            return Some(PreTarget::Dep {
                name: name.to_owned(),
                path: chosen,
            });
        }
    }
    Some(PreTarget::Relative(from_dir.join(raw)))
}

fn discover_post_manifest(start_dir: &Path, map: &RenameMap) -> Option<Manifest> {
    let abs = std::path::absolute(start_dir).ok()?;
    let start = path_key(&abs);
    for anc in start.ancestors() {
        let cand = anc.join(manifest::FILE);
        if let Some(orig) = map.reverse_map_entry(&cand)
            && let Ok(text) = fs::read_to_string(&orig)
            && let Ok(m) = Manifest::parse(&cand, &text)
        {
            return Some(m);
        }
        if !map.moved_away(&cand)
            && let Ok(text) = fs::read_to_string(&cand)
            && let Ok(m) = Manifest::parse(&cand, &text)
        {
            return Some(m);
        }
        if anc.join(".git").exists() {
            break;
        }
    }
    None
}

fn post_stdlib_root(
    to_dir: &Path,
    post_manifest: Option<&Manifest>,
    map: &RenameMap,
) -> Option<PathBuf> {
    if let Some(env_val) = std::env::var_os("RECANT_STDLIB") {
        if env_val.is_empty() {
            return None;
        }
        let raw = PathBuf::from(env_val);
        let abs = std::path::absolute(&raw).unwrap_or(raw);
        let mapped = map.map_entry(&abs);
        return Some(mapped);
    }
    let cwd = std::env::current_dir().ok();
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(STDLIB_REL);
    let mut candidates = Vec::new();
    if let Some(m) = post_manifest {
        candidates.push(m.root().join(STDLIB_REL));
    }
    for anc in to_dir.ancestors() {
        candidates.push(anc.join(STDLIB_REL));
    }
    if let Some(cwd) = cwd {
        for anc in cwd.ancestors() {
            candidates.push(anc.join(STDLIB_REL));
        }
    }
    candidates.push(checkout);
    candidates
        .into_iter()
        .find(|cand| map.exists_after(cand))
        .map(|cand| path_key(&cand))
}

fn dep_suffix(
    target: &Path,
    project: &Manifest,
    dep_name: &str,
    map: &RenameMap,
) -> Option<String> {
    let dep_rel = project.dependencies.get(dep_name)?;
    let dep_root = project.root().join(dep_rel);
    let src_root = dep_root.join("src");
    if let Some(rel) = named_suffix(target, &src_root)
        && !map.exists_after(&dep_root.join(&rel))
    {
        return Some(rel);
    }
    named_suffix(target, &dep_root)
}

fn named_suffix(target: &Path, root: &Path) -> Option<String> {
    let root_key = path_key(root);
    let rel = target.strip_prefix(&root_key).ok()?;
    if !valid_named_module(rel) {
        return None;
    }
    slash_path(rel)
}

fn relative_path(from_dir: &Path, to_file: &Path) -> Option<String> {
    let from = normalize_lexical(&path_key(from_dir));
    let to = normalize_lexical(to_file);
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let common = from_parts
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 {
        return None;
    }
    let mut out = PathBuf::new();
    for part in &from_parts[common..] {
        if matches!(part, Component::Normal(_)) {
            out.push("..");
        }
    }
    for part in &to_parts[common..] {
        out.push(part.as_os_str());
    }
    if out.as_os_str().is_empty() {
        return None;
    }
    slash_path(&out)
}

fn guard_relative(rel: String, raw: &str, manifest: Option<&Manifest>) -> String {
    if rel.starts_with("./") || rel.starts_with("../") {
        return rel;
    }
    if let Some((first, _)) = rel.split_once('/') {
        let collides =
            first == "std" || manifest.is_some_and(|m| m.dependencies.contains_key(first));
        if collides {
            return format!("./{rel}");
        }
    }
    if raw.starts_with("./") {
        return format!("./{rel}");
    }
    rel
}

fn slash_path(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_str()?),
            Component::ParentDir => parts.push(".."),
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn has_invalid_string_char(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '"' | '\\' | '\r' | '\n' | '\0'))
}

fn has_trailing_slash(uri: &str) -> bool {
    uri.ends_with('/') || uri.ends_with("%2F") || uri.ends_with("%2f")
}

pub(crate) fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

fn strip_entry_prefix(path: &Path, prefix: &Path) -> Option<PathBuf> {
    let mut tail = Vec::new();
    let mut cur = path;
    loop {
        if entry_key(cur) == prefix {
            let mut out = PathBuf::new();
            for seg in tail.into_iter().rev() {
                out.push(seg);
            }
            return Some(out);
        }
        let name = cur.file_name()?;
        tail.push(name);
        cur = cur.parent()?;
    }
}
