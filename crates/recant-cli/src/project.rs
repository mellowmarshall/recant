use recant_syntax::manifest::Manifest;
use std::path::{Path, PathBuf};

use crate::{exit::Exit, stages};

pub(crate) fn for_file(file: &str) -> Result<Option<Manifest>, String> {
    let dir = Path::new(file)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Manifest::discover(dir).map_err(|e| e.to_string())
}

pub(crate) fn configuration(file: &str) -> Result<Option<Manifest>, Exit> {
    for_file(file).map_err(|e| stages::fail(Exit::Diagnostics, e))
}

pub(crate) fn path_text(path: PathBuf) -> Result<String, String> {
    path.into_os_string()
        .into_string()
        .map_err(|path| format!("{path:?}: the path is not UTF-8"))
}

pub(crate) fn defaults(
    manifest: Option<&Manifest>,
    explicit: Option<String>,
    field: impl Fn(&Manifest) -> Option<&PathBuf>,
) -> Result<Option<String>, String> {
    if explicit.is_some() {
        return Ok(explicit);
    }
    manifest
        .and_then(|m| field(m).map(|path| m.root().join(path)))
        .map(path_text)
        .transpose()
}

pub(crate) fn energy_params(file: &str, explicit: Option<String>) -> Result<Option<String>, Exit> {
    if explicit.is_some() {
        return Ok(explicit);
    }
    defaults(configuration(file)?.as_ref(), None, |m| {
        m.energy.params.as_ref()
    })
    .map_err(|e| stages::fail(Exit::Usage, e))
}
