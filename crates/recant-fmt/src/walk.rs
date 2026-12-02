use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) fn collect(path: &Path, files: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        directory(path, files)
    } else if metadata.is_file() && is_recant(path) {
        files.insert(path.to_path_buf());
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a .rc file or a directory",
        ))
    }
}

fn directory(path: &Path, files: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let mut pending = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        if matches!(
            path.file_name().and_then(OsStr::to_str),
            Some(".git" | "target")
        ) {
            continue;
        }
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && is_recant(&path) {
                files.insert(path);
            }
        }
    }
    Ok(())
}

fn is_recant(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("rc"))
}
