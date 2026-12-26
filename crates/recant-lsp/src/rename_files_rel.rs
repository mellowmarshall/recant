#![doc = "Relative path formatting, collision guarding, and lexical normalization helpers for LSP file renames."]

use crate::imports::{entry_key, path_key, valid_named_module};
use recant_syntax::manifest::Manifest;
use std::path::{Component, Path, PathBuf};

pub(crate) fn named_suffix(target: &Path, root: &Path) -> Option<String> {
    let root_key = path_key(root);
    let rel = target.strip_prefix(&root_key).ok()?;
    if !valid_named_module(rel) {
        return None;
    }
    slash_path(rel)
}

pub(crate) fn relative_path(from_dir: &Path, to_file: &Path) -> Option<String> {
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

pub(crate) fn guard_relative(rel: String, raw: &str, manifest: Option<&Manifest>) -> String {
    if rel.starts_with("./") || rel.starts_with("../") {
        return rel;
    }
    if let Some((first, _)) = rel.split_once('/') {
        let collides = first == "std" || manifest.is_some_and(|m| m.has_dependency(first));
        if collides {
            return format!("./{rel}");
        }
    }
    if raw.starts_with("./") {
        return format!("./{rel}");
    }
    rel
}

pub(crate) fn slash_path(path: &Path) -> Option<String> {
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

pub(crate) fn has_invalid_string_char(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '"' | '\\' | '\r' | '\n' | '\0'))
}

pub(crate) fn has_trailing_slash(uri: &str) -> bool {
    uri.ends_with('/') || uri.ends_with("%2F") || uri.ends_with("%2f")
}

pub(crate) fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(crate) fn normalize_lexical(path: &Path) -> PathBuf {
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

pub(crate) fn strip_entry_prefix(path: &Path, prefix: &Path) -> Option<PathBuf> {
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
