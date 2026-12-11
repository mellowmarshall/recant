#![doc = "Path equivalence and output-overwrite guards for CLI file arguments."]

use std::path::{Component, Path, PathBuf};

#[doc = "Refuse `-o OUT` when it names the input: `file`, or with `stdin` the name `--stdin-filepath` gives it (unnamed standard input is no file)."]
pub(crate) fn guard_output(
    out: Option<&str>,
    stdin: bool,
    file: &str,
    stdin_filepath: Option<&str>,
) -> Result<(), String> {
    let input = if stdin { stdin_filepath } else { Some(file) };
    match (out, input) {
        (Some(out), Some(input)) if same_file(out, input) => {
            Err(format!("`-o {out}` would overwrite the input"))
        }
        _ => Ok(()),
    }
}

#[doc = "Whether the paths `a` and `b` name one file (spelled alike, resolving to the same real or virtual path through existing parent directories, or sharing one inode)."]
pub(crate) fn same_file(a: &str, b: &str) -> bool {
    if a == b || Path::new(a) == Path::new(b) {
        return true;
    }
    if resolve_path(a).is_some_and(|p| Some(p) == resolve_path(b)) {
        return true;
    }
    #[cfg(unix)]
    if let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) {
        use std::os::unix::fs::MetadataExt;
        return ma.dev() == mb.dev() && ma.ino() == mb.ino();
    }
    false
}

fn resolve_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let path = Path::new(raw);
    if let Ok(real) = std::fs::canonicalize(path) {
        return Some(real);
    }
    if let Some(name) = path.file_name() {
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Ok(real_parent) = std::fs::canonicalize(parent) {
            return Some(real_parent.join(name));
        }
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let mut norm = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match norm.components().next_back() {
                Some(Component::Normal(_)) => {
                    norm.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => norm.push(comp.as_os_str()),
            },
            _ => norm.push(comp.as_os_str()),
        }
    }
    let mut cur = norm.as_path();
    let mut tail = Vec::new();
    loop {
        if let Ok(mut base) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return Some(base);
        }
        let name = cur.file_name()?;
        tail.push(name.to_os_string());
        cur = cur.parent()?;
    }
}
