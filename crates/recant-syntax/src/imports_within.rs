#![doc = "Root-bounded named import resolution and probe recording for incremental cache tracking."]

use crate::imports_path::{absolutize, ends_with_dir_marker, resolve_virtual_path};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub(crate) struct ResolveProbes {
    pub(crate) absent: Vec<PathBuf>,
    pub(crate) links: Vec<(PathBuf, PathBuf)>,
}

pub(crate) fn within_probes(
    root: &Path,
    module: &Path,
    raw: &str,
    src_fallback: bool,
    has_virtual: &dyn Fn(&Path) -> bool,
    probes: &mut ResolveProbes,
) -> Result<PathBuf, String> {
    if module.as_os_str().is_empty()
        || ends_with_dir_marker(module)
        || module.as_os_str().as_encoded_bytes().contains(&b'\\')
        || module
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "named import {raw:?} requires a path inside its module root"
        ));
    }
    let root_abs = absolutize(root);
    let root_canon = match fs::metadata(&root_abs).and_then(|_| fs::canonicalize(&root_abs)) {
        Ok(canon) => canon,
        Err(e) => {
            if fs::symlink_metadata(&root_abs).is_err_and(|se| se.kind() == io::ErrorKind::NotFound)
            {
                probes.absent.push(root_abs);
            }
            return Err(format!(
                "cannot resolve import root {} for {raw:?}: {e}",
                root.display()
            ));
        }
    };
    if !root_canon.is_dir() {
        return Err(format!(
            "import root {} for {raw:?} is not a directory",
            root_canon.display()
        ));
    }
    if root_abs != root_canon {
        probes.links.push((root_abs, root_canon.clone()));
    }
    let check_within = |target: PathBuf| -> Result<PathBuf, String> {
        if !target.starts_with(&root_canon) {
            return Err(format!(
                "named import {raw:?} escapes its module root {}",
                root_canon.display()
            ));
        }
        Ok(target)
    };
    let resolve_one =
        |cand: &Path, probes: &mut ResolveProbes| -> Result<Result<PathBuf, io::Error>, String> {
            match fs::symlink_metadata(cand) {
                Ok(_) => match fs::metadata(cand).and_then(|_| fs::canonicalize(cand)) {
                    Ok(target) => {
                        let target = check_within(target)?;
                        if cand != target {
                            probes.links.push((cand.to_path_buf(), target.clone()));
                        }
                        Ok(Ok(target))
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        let virt = resolve_virtual_path(cand);
                        if has_virtual(&virt) || has_virtual(cand) {
                            return check_within(virt).map(Ok);
                        }
                        Err(format!(
                            "cannot resolve named import {raw:?} at {}: {e}",
                            cand.display()
                        ))
                    }
                    Err(e) => Err(format!(
                        "cannot resolve named import {raw:?} at {}: {e}",
                        cand.display()
                    )),
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let virt = resolve_virtual_path(cand);
                    if has_virtual(&virt) || has_virtual(cand) {
                        return check_within(virt).map(Ok);
                    }
                    probes.absent.push(cand.to_path_buf());
                    Ok(Err(e))
                }
                Err(e) => Err(format!(
                    "cannot resolve named import {raw:?} at {}: {e}",
                    cand.display()
                )),
            }
        };
    let primary = root_canon.join(module);
    let first_err = match resolve_one(&primary, probes)? {
        Ok(found) => return Ok(found),
        Err(err) => err,
    };
    let (missing, err) = if src_fallback {
        let alt = root_canon.join("src").join(module);
        match resolve_one(&alt, probes)? {
            Ok(found) => return Ok(found),
            Err(err) => (alt, err),
        }
    } else {
        (primary, first_err)
    };
    Err(format!(
        "cannot resolve named import {raw:?} at {}: {err}",
        missing.display()
    ))
}
