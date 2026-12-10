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
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                if !is_skipped(&entry.file_name()) {
                    pending.push(path);
                }
            } else if kind.is_file() && is_recant(&path) {
                files.insert(path);
            }
        }
    }
    Ok(())
}

#[doc = "Returns the collected files in path order, one for each canonical file."]
pub(crate) fn deduplicate(files: BTreeSet<PathBuf>) -> Result<Vec<PathBuf>, (PathBuf, io::Error)> {
    let mut seen = BTreeSet::new();
    let mut unique = Vec::new();
    for path in files {
        match fs::canonicalize(&path) {
            Ok(canonical) => {
                if seen.insert(canonical) {
                    unique.push(path);
                }
            }
            Err(error) => return Err((path, error)),
        }
    }
    Ok(unique)
}

fn is_skipped(name: &OsStr) -> bool {
    name == "target" || name.as_encoded_bytes().starts_with(b".")
}

fn is_recant(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("rc"))
}
