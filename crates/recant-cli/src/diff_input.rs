use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct DiffCache {
    pub manifests: HashMap<PathBuf, Manifest>,
    pub bad_manifests: HashMap<PathBuf, ManifestError>,
    by_canon: HashMap<PathBuf, String>,
}

fn ends_with_dir_marker(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/")
        || bytes.ends_with(b"/.")
        || (cfg!(windows) && (bytes.ends_with(b"\\") || bytes.ends_with(b"\\.")))
}

impl DiffCache {
    pub fn record_manifest(&mut self, manifest: Option<&Manifest>) {
        if let Some(m) = manifest {
            self.manifests
                .entry(m.path().to_path_buf())
                .or_insert_with(|| m.clone());
        }
    }

    pub fn record_source_key(&mut self, key: PathBuf, src: &str) {
        self.by_canon.insert(key, src.to_owned());
    }

    pub fn record_snapshot(&mut self, snap: &ImportSnapshot) {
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
        for (key, src) in snap.by_key() {
            self.by_canon
                .entry(key.clone())
                .or_insert_with(|| src.clone());
        }
    }

    fn read_canonical(&self, key: &Path) -> Option<String> {
        self.by_canon.get(key).cloned()
    }

    pub fn read_import(&self, path: &Path) -> std::io::Result<String> {
        if !ends_with_dir_marker(path)
            && std::fs::metadata(path).is_ok()
            && let Ok(canon) = std::fs::canonicalize(path)
            && let Some(src) = self.by_canon.get(&canon)
        {
            return Ok(src.clone());
        }
        std::fs::read_to_string(path)
    }
}

pub(super) struct Input {
    pub display: String,
    pub parse_path: PathBuf,
    pub src: String,
    pub manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    temp: Option<PathBuf>,
}

impl Drop for Input {
    fn drop(&mut self) {
        if let Some(dir) = &self.temp {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

fn git(args: &[&str]) -> Result<String, Exit> {
    recant_meter::charge(recant_meter::Unit::Child, 1);
    let out = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| fail(Exit::Io, format!("git: {e}")))?;
    if !out.status.success() {
        return Err(fail(Exit::Io, String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(|e| fail(Exit::Io, e))
}

fn relative(path: &Path) -> Result<PathBuf, Exit> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => (),
            Component::ParentDir if out.pop() => (),
            _ => return Err(fail(Exit::Usage, "revision path must stay within its tree")),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(fail(Exit::Usage, "revision path must name a file"));
    }
    Ok(out)
}

fn materialize(
    dir: &Path,
    rev: &str,
    path: &Path,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<(), Exit> {
    let path = relative(path)?;
    if !seen.insert(path.clone()) {
        return Ok(());
    }
    if seen.len() > 256 {
        return Err(fail(Exit::Compile, "revision imports exceed 256 files"));
    }
    let spec = format!("{rev}:{}", path.display());
    let kind = git(&["cat-file", "-t", &spec])?;
    if kind.trim() != "blob" {
        return Err(fail(
            Exit::Usage,
            format!("{spec}: expected a file blob, got {}", kind.trim()),
        ));
    }
    let src = git(&["show", &spec])?;
    let dest = dir.join(&path);
    let io = |e| fail(Exit::Io, format!("revision temporary file: {e}"));
    std::fs::create_dir_all(dest.parent().unwrap_or(dir)).map_err(io)?;
    std::fs::write(dest, &src).map_err(io)?;
    let lex = recant_syntax::lexer::lex(&src);
    for pair in lex.tokens.windows(2) {
        if pair[0].text == "import"
            && let Some(raw) = pair[1]
                .text
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
        {
            let next = path.with_file_name(raw);
            materialize(dir, rev, &next, seen)?;
        }
    }
    Ok(())
}

impl Input {
    pub fn is_materialized(&self) -> bool {
        self.temp.is_some()
    }

    pub fn from_stdin(
        display: &str,
        unnamed: bool,
        src: String,
        manifest: Option<Manifest>,
    ) -> Self {
        Self {
            display: display.to_owned(),
            parse_path: if unnamed {
                PathBuf::new()
            } else {
                PathBuf::from(display)
            },
            src,
            manifest: Some(manifest),
            temp: None,
        }
    }

    pub fn load_cached(name: &str, cache: &mut DiffCache) -> Result<Self, Exit> {
        let mut input = Self {
            display: name.into(),
            parse_path: PathBuf::from(name),
            src: String::new(),
            manifest: None,
            temp: None,
        };
        if !Path::new(name).exists()
            && let Some((rev, path)) = name.split_once(':')
        {
            let rev = git(&[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{rev}^{{commit}}"),
            ])?;
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = loop {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let dir =
                    std::env::temp_dir().join(format!("recant-diff-{}-{n}", std::process::id()));
                match std::fs::create_dir(&dir) {
                    Ok(()) => break dir,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(fail(Exit::Io, e)),
                }
            };
            input.temp = Some(dir.clone());
            let path = relative(Path::new(path))?;
            materialize(&dir, rev.trim(), &path, &mut BTreeSet::new())?;
            input.parse_path = dir.join(path);
        }
        if input.temp.is_none()
            && !ends_with_dir_marker(&input.parse_path)
            && std::fs::metadata(&input.parse_path).is_ok()
            && let Ok(key) = std::fs::canonicalize(&input.parse_path)
        {
            if let Some(cached) = cache.read_canonical(&key) {
                input.src = cached;
                return Ok(input);
            }
            let read_path = input.parse_path.to_string_lossy();
            input.src = stages::read(&read_path)?;
            cache.record_source_key(key, &input.src);
            return Ok(input);
        }
        let read_path = input.parse_path.to_string_lossy();
        input.src = stages::read(&read_path)?;
        Ok(input)
    }
}
