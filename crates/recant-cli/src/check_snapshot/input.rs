#![doc = "Pinned single-read input loading for `recant check`."]

use crate::check_batch::CheckCache;
use crate::exit::Exit;
use crate::stages;
use std::path::{Component, Path, PathBuf};

pub(crate) struct Input {
    pub(crate) display: String,
    pub(crate) context: PathBuf,
    pub(crate) identity: PathBuf,
    pub(crate) identity_canonical: bool,
    pub(crate) src: String,
    pub(crate) stdin: bool,
    pub(crate) unnamed_stdin: bool,
}

impl Input {
    pub(crate) fn read_file(file: &str) -> Result<Self, Exit> {
        let (context, identity, identity_canonical) = pin(file, false, false);
        let src = std::fs::read_to_string(&identity)
            .map_err(|e| stages::fail(Exit::Io, format!("{file}: {e}")))?;
        Ok(Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src,
            stdin: false,
            unnamed_stdin: false,
        })
    }

    pub(crate) fn names_dir(file: &str) -> bool {
        match std::fs::canonicalize(file) {
            Ok(path) => std::fs::metadata(path),
            Err(_) => std::fs::metadata(file),
        }
        .is_ok_and(|m| m.is_dir())
    }

    pub(crate) fn read_file_cached(file: &str, cache: &mut CheckCache) -> Result<Self, Exit> {
        let (context, identity, identity_canonical) = pin(file, false, false);
        let src = cache
            .read_source(&identity)
            .map_err(|e| stages::fail(Exit::Io, format!("{file}: {e}")))?;
        Ok(Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src,
            stdin: false,
            unnamed_stdin: false,
        })
    }

    pub(crate) fn read_stdin(file: &str, unnamed_stdin: bool) -> Result<Self, Exit> {
        let (context, identity, identity_canonical) = pin(file, true, unnamed_stdin);
        let src = crate::check_gate::read_stdin()?;
        Ok(Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src,
            stdin: true,
            unnamed_stdin,
        })
    }

    #[cfg(test)]
    pub(crate) fn from_source(file: &str, src: &str, stdin: bool, unnamed_stdin: bool) -> Self {
        let (context, identity, identity_canonical) = pin(file, stdin, unnamed_stdin);
        Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src: src.to_owned(),
            stdin,
            unnamed_stdin,
        }
    }
}

pub(crate) fn context_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn is_traversable_dir(path: &Path) -> bool {
    path.is_dir() && std::fs::metadata(path.join(".")).is_ok_and(|m| m.is_dir())
}

fn pin(file: &str, stdin: bool, unnamed_stdin: bool) -> (PathBuf, PathBuf, bool) {
    let context = pin_context(file, stdin);
    if stdin && unnamed_stdin {
        return (context.clone(), context, false);
    }
    match std::fs::metadata(&context).and_then(|_| std::fs::canonicalize(&context)) {
        Ok(identity) => (context, identity, true),
        Err(_) => (context.clone(), context, false),
    }
}

fn pin_context(file: &str, virtual_parent: bool) -> PathBuf {
    let path = Path::new(file);
    if file.ends_with('/')
        || file.ends_with('\\')
        || file == "."
        || file == ".."
        || file.ends_with("/.")
        || file.ends_with("\\.")
        || !matches!(path.components().next_back(), Some(Component::Normal(_)))
    {
        return path.to_path_buf();
    }
    let dir = context_dir(path);
    let Some(leaf) = path.file_name() else {
        return path.to_path_buf();
    };
    if is_traversable_dir(dir)
        && let Ok(parent) = std::fs::canonicalize(dir)
    {
        return parent.join(leaf);
    }
    if virtual_parent
        && std::fs::metadata(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        && let Some(dir_text) = dir.to_str()
        && let Some(parent) = crate::args_path::resolve_path(dir_text)
    {
        return parent.join(leaf);
    }
    path.to_path_buf()
}
