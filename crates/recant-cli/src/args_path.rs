#![doc = "Path equivalence and output-overwrite guards for CLI file arguments."]

use std::collections::VecDeque;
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

#[doc = "Whether the paths `a` and `b` name one file (spelled alike, resolving to the same real or virtual path through existing parent directories and symlinks, or sharing one inode)."]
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

pub(crate) fn resolve_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let path = Path::new(raw);
    let mut cur = if path.is_absolute() {
        PathBuf::new()
    } else {
        let cwd = std::env::current_dir().ok()?;
        std::fs::canonicalize(&cwd).unwrap_or(cwd)
    };
    let mut queue: VecDeque<std::ffi::OsString> = VecDeque::new();
    let push_components = |q: &mut VecDeque<std::ffi::OsString>, p: &Path, front: bool| {
        let parts: Vec<_> = p
            .components()
            .map(|c| c.as_os_str().to_os_string())
            .collect();
        if front {
            for part in parts.into_iter().rev() {
                q.push_front(part);
            }
        } else {
            q.extend(parts);
        }
    };
    push_components(&mut queue, path, false);
    let mut hops = 0usize;
    while let Some(part) = queue.pop_front() {
        match Path::new(&part).components().next()? {
            Component::CurDir => {}
            Component::ParentDir => {
                cur.pop();
            }
            Component::RootDir | Component::Prefix(_) => {
                cur.push(&part);
            }
            Component::Normal(_) => {
                cur.push(&part);
                if let Ok(target) = std::fs::read_link(&cur) {
                    if hops >= 40 {
                        return None;
                    }
                    hops += 1;
                    cur.pop();
                    if target.is_absolute() {
                        cur.clear();
                    }
                    push_components(&mut queue, &target, true);
                }
            }
        }
    }
    Some(cur)
}
