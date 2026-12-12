use crate::args::CheckCmd;
use crate::check_gate::{self, Diagnosed, Gate, budgets_json, proofs_json};
use crate::check_snapshot::Input;
use crate::exit::Exit;
use crate::lint::files::discover;
use crate::sarif::{self, OutputFormat};
use crate::stages;
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::laws::strings;
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use recant_syntax::render::{json_all, string};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Default)]
pub(crate) struct CheckCache {
    manifests: HashMap<PathBuf, Manifest>,
    dir_manifests: HashMap<PathBuf, Result<Option<Manifest>, String>>,
    bad_manifests: HashMap<PathBuf, ManifestError>,
    by_canon: HashMap<PathBuf, String>,
    existing_errors: HashMap<PathBuf, String>,
    missing_errors: HashMap<PathBuf, String>,
}

fn ends_with_dir_marker(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/")
        || bytes.ends_with(b"\\")
        || bytes.ends_with(b"/.")
        || bytes.ends_with(b"\\.")
}

fn is_traversable_dir(path: &Path) -> bool {
    path.is_dir() && fs::metadata(path.join(".")).is_ok_and(|m| m.is_dir())
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn normalize_missing_key(path: &Path) -> PathBuf {
    let abs = absolutize(path);
    let mut cur = PathBuf::new();
    let mut traversable = true;
    for comp in abs.components() {
        match comp {
            Component::CurDir => {
                if !traversable {
                    cur.push(comp.as_os_str());
                }
            }
            Component::ParentDir => {
                if traversable {
                    cur.pop();
                } else {
                    cur.push(comp.as_os_str());
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                cur.push(comp.as_os_str());
            }
            Component::Normal(part) => {
                cur.push(part);
                if traversable {
                    match fs::metadata(&cur).and_then(|_| fs::canonicalize(&cur)) {
                        Ok(canon) => {
                            traversable = is_traversable_dir(&canon);
                            cur = canon;
                        }
                        Err(_) => {
                            traversable = false;
                        }
                    }
                }
            }
        }
    }
    cur
}

impl CheckCache {
    pub(crate) fn manifests(&self) -> &HashMap<PathBuf, Manifest> {
        &self.manifests
    }

    pub(crate) fn bad_manifests(&self) -> &HashMap<PathBuf, ManifestError> {
        &self.bad_manifests
    }

    pub(crate) fn record_snapshot(&mut self, snap: &ImportSnapshot) {
        for manifest in snap.manifests() {
            self.manifests
                .entry(manifest.path().to_path_buf())
                .or_insert_with(|| manifest.clone());
        }
        for (path, err) in snap.bad_manifests() {
            self.bad_manifests
                .entry(path.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, err) in snap.existing_read_errors() {
            self.existing_errors
                .entry(key.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, err) in snap.missing_read_errors() {
            self.missing_errors
                .entry(key.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, src) in snap.by_key() {
            self.by_canon
                .entry(key.clone())
                .or_insert_with(|| src.clone());
        }
    }

    pub(crate) fn read_import(&self, path: &Path) -> std::io::Result<String> {
        if ends_with_dir_marker(path) {
            return fs::read_to_string(path);
        }
        if fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
        {
            if let Some(src) = self.by_canon.get(&canon) {
                return Ok(src.clone());
            }
            if let Some(err) = self.existing_errors.get(&canon) {
                return Err(std::io::Error::other(err.clone()));
            }
            return fs::read_to_string(path);
        }
        let key = normalize_missing_key(path);
        if !key.exists()
            && let Some(err) = self.missing_errors.get(&key)
        {
            return Err(std::io::Error::other(err.clone()));
        }
        fs::read_to_string(path)
    }

    pub(crate) fn read_source(&mut self, path: &Path) -> std::io::Result<String> {
        if ends_with_dir_marker(path) {
            return fs::read_to_string(path);
        }
        if fs::metadata(path).is_ok()
            && let Ok(canon) = fs::canonicalize(path)
        {
            if let Some(src) = self.by_canon.get(&canon) {
                return Ok(src.clone());
            }
            if let Some(err) = self.existing_errors.get(&canon) {
                return Err(std::io::Error::other(err.clone()));
            }
            return match fs::read_to_string(path) {
                Ok(src) => {
                    self.by_canon.insert(canon, src.clone());
                    Ok(src)
                }
                Err(err) => {
                    self.existing_errors.insert(canon, err.to_string());
                    Err(err)
                }
            };
        }
        let key = normalize_missing_key(path);
        if !key.exists()
            && let Some(err) = self.missing_errors.get(&key)
        {
            return Err(std::io::Error::other(err.clone()));
        }
        match fs::read_to_string(path) {
            Ok(src) => Ok(src),
            Err(err) => {
                if !key.exists() {
                    self.missing_errors.insert(key, err.to_string());
                }
                Err(err)
            }
        }
    }

    pub(crate) fn discover(&mut self, dir: &Path) -> Result<Option<Manifest>, String> {
        let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let key = fs::metadata(&abs)
            .and_then(|_| fs::canonicalize(&abs))
            .unwrap_or(abs);
        if let Some(cached) = self.dir_manifests.get(&key) {
            return cached.clone();
        }
        let res = match Manifest::discover_cached(
            &key,
            &[],
            Some(&self.manifests),
            None,
            &mut self.bad_manifests,
        ) {
            Ok(found) => {
                if let Some(manifest) = &found {
                    self.manifests
                        .entry(manifest.path().to_path_buf())
                        .or_insert_with(|| manifest.clone());
                }
                Ok(found)
            }
            Err(err) => Err(err.to_string()),
        };
        self.dir_manifests.insert(key, res.clone());
        res
    }
}

pub(crate) fn command(c: &CheckCmd) -> Result<Exit, Exit> {
    let mut inputs: Vec<(String, bool)> = Vec::new();
    if !c.files.is_empty() {
        let paths = discover(&c.files)?;
        inputs.extend(paths.iter().map(|p| (p.display().to_string(), false)));
    }
    if c.stdin {
        let name = c.stdin_filepath.as_deref().unwrap_or("-");
        inputs.push((name.to_owned(), true));
    }
    if inputs.is_empty() {
        return Err(stages::fail(Exit::Usage, "no .rc files found"));
    }
    let (mut checked, mut failed) = (0, 0);
    let (mut objects, mut results) = (Vec::new(), Vec::new());
    let mut cache = CheckCache::default();
    for (file, stdin) in &inputs {
        let input = match stdin {
            true => Input::read_stdin(file, c.stdin_filepath.is_none())?,
            false => Input::read_file_cached(file, &mut cache)?,
        };
        let src = input.src.as_str();
        let d = check_gate::diagnose_input_cached(c, &input, &mut cache)?;
        if c.format == OutputFormat::Human {
            stages::report(file, &d.ds, src);
        }
        let g = check_gate::gate(c, file, src, &d)?;
        checked += 1;
        failed += usize::from(!g.ok);
        match c.format {
            OutputFormat::Human if d.gated(c) => stages::say(&check_gate::human(file, &g))?,
            OutputFormat::Human => {}
            OutputFormat::Json => objects.push(file_json(c, file, src, &d, &g)),
            OutputFormat::Sarif => results.extend(sarif::check_results(
                file,
                src,
                &d.ds,
                g.proofs.as_ref(),
                g.budgets.as_ref(),
            )),
        }
        if c.fail_fast && !g.ok {
            break;
        }
    }
    let skipped = inputs.len() - checked;
    let passed = checked - failed;
    let text = match c.format {
        OutputFormat::Human => {
            let noun = ["files", "file"][usize::from(checked == 1)];
            let rest = match skipped {
                0 => String::new(),
                n => format!(" ({n} skipped)"),
            };
            format!("Checked {checked} {noun}: {passed} ok, {failed} failed{rest}\n")
        }
        OutputFormat::Json => format!(
            "{{\"ok\":{},\"files_checked\":{checked},\"files_passed\":{passed},\"files_failed\":{failed},\"stopped_early\":{},\"files\":[{}]}}\n",
            failed == 0,
            skipped > 0,
            objects.join(",")
        ),
        OutputFormat::Sarif => sarif::render(&results),
    };
    stages::say(&text)?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(failed > 0)])
}

fn file_json(c: &CheckCmd, file: &str, src: &str, d: &Diagnosed, g: &Gate) -> String {
    format!(
        "{{\"file\":{},\"ok\":{},\"library\":{},\"laws_checked\":{},\"diagnostics\":{},\"proofs\":{},\"budgets\":{}}}",
        string(file),
        g.ok,
        d.library,
        strings(&g.laws),
        json_all(&d.ds, src).replace('\n', ""),
        proofs_json(c, g),
        g.budgets.as_ref().map_or("null".to_string(), budgets_json),
    )
}
