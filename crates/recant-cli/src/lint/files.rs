use crate::exit::Exit;
use crate::stages::fail;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(crate) fn discover(args: &[String]) -> Result<Vec<PathBuf>, Exit> {
    let mut paths = BTreeSet::new();
    for arg in args {
        let path = Path::new(arg);
        walk(path, true, &mut paths).map_err(|e| fail(Exit::Usage, format!("{arg}: {e}")))?;
    }
    let mut unique = BTreeMap::new();
    for path in paths {
        let key = path
            .canonicalize()
            .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))?;
        unique.entry(key).or_insert(path);
    }
    let mut paths: Vec<_> = unique.into_values().collect();
    paths.sort();
    Ok(paths)
}

fn walk(path: &Path, explicit: bool, paths: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let kind = fs::symlink_metadata(path)?.file_type();
    if kind.is_symlink() {
        if explicit {
            return Err(io::Error::other("symbolic links are excluded"));
        }
    } else if kind.is_dir() {
        if explicit
            || !path
                .file_name()
                .is_some_and(|n| n == "target" || n.as_encoded_bytes().starts_with(b"."))
        {
            let mut entries = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                walk(&entry.path(), false, paths)?;
            }
        }
    } else if kind.is_file() && path.extension().is_some_and(|e| e == "rc") {
        paths.insert(path.to_owned());
    } else if explicit {
        return Err(io::Error::other("expected a .rc file or directory"));
    }
    Ok(())
}

pub(super) fn replace(path: &Path, original: &str, edited: &str) -> Result<(), Exit> {
    replace_file(path, original, edited)
        .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))
}

fn replace_file(path: &Path, original: &str, edited: &str) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || fs::read_to_string(path)? != original {
        return Err(io::Error::other("the input changed during lint"));
    }
    if metadata.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "file is read-only",
        ));
    }
    fs::OpenOptions::new().write(true).open(path)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let (temp, mut file) = (0..100)
        .find_map(|i| {
            let temp = parent.join(format!(".recant-lint-{}-{i}", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                result => Some(result.map(|file| (temp, file))),
            }
        })
        .ok_or_else(|| io::Error::other("could not reserve a temporary file"))??;
    let result = (|| {
        file.write_all(edited.as_bytes())?;
        file.set_permissions(metadata.permissions())?;
        file.sync_all()?;
        drop(file);
        if !fs::symlink_metadata(path)?.is_file() || fs::read_to_string(path)? != original {
            return Err(io::Error::other("the input changed during lint"));
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
