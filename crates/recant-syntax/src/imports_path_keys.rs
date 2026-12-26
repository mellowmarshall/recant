#![doc = "Lexical and virtual path walking helpers for import path resolution."]

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub(crate) fn is_traversable_dir(path: &Path) -> bool {
    path.is_dir() && fs::metadata(path.join(".")).is_ok_and(|m| m.is_dir())
}

pub(crate) fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

pub(crate) fn walk_components(
    cur: &mut PathBuf,
    path: &Path,
    virtual_depth: &mut usize,
    traversable: &mut bool,
    allow_virtual: bool,
) {
    for comp in path.components() {
        match comp {
            Component::CurDir => {
                if !*traversable && *virtual_depth == 0 {
                    cur.push(comp.as_os_str());
                }
            }
            Component::ParentDir => {
                if *virtual_depth > 0 {
                    cur.pop();
                    *virtual_depth -= 1;
                } else if *traversable {
                    cur.pop();
                } else {
                    cur.push(comp.as_os_str());
                }
            }
            Component::RootDir | Component::Prefix(_) => cur.push(comp.as_os_str()),
            Component::Normal(part) => {
                cur.push(part);
                if *virtual_depth > 0 {
                    if allow_virtual {
                        *virtual_depth += 1;
                    } else {
                        *virtual_depth = 0;
                        *traversable = false;
                    }
                } else if *traversable {
                    match fs::metadata(&*cur).and_then(|_| fs::canonicalize(&*cur)) {
                        Ok(canon) => {
                            *traversable = is_traversable_dir(&canon);
                            *cur = canon;
                        }
                        Err(_) => {
                            if allow_virtual
                                && fs::symlink_metadata(&*cur)
                                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                            {
                                *virtual_depth = 1;
                            } else {
                                *traversable = false;
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn ends_with_dir_marker(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/")
        || bytes.ends_with(b"/.")
        || (cfg!(windows) && (bytes.ends_with(b"\\") || bytes.ends_with(b"\\.")))
}

pub(crate) fn resolve_relative(dir: &Path, relative: &Path) -> PathBuf {
    if dir.is_dir() {
        return dir.join(relative);
    }
    resolve_virtual_relative(dir, relative)
}

pub(crate) fn resolve_virtual_relative(dir: &Path, relative: &Path) -> PathBuf {
    let mut cur = PathBuf::new();
    let mut virtual_depth = 0usize;
    let mut traversable = true;
    walk_components(
        &mut cur,
        &absolutize(dir),
        &mut virtual_depth,
        &mut traversable,
        true,
    );
    walk_components(
        &mut cur,
        relative,
        &mut virtual_depth,
        &mut traversable,
        false,
    );
    if ends_with_dir_marker(relative) {
        let mut os = cur.into_os_string();
        let bytes = relative.as_os_str().as_encoded_bytes();
        if bytes.ends_with(b"/.") || bytes.ends_with(b"\\.") {
            os.push("/.");
        } else {
            os.push("/");
        }
        return PathBuf::from(os);
    }
    cur
}
