use crate::exit::Exit;
use crate::stages::{self, fail};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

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
    pub fn from_stdin(
        display: &str,
        unnamed: bool,
        src: String,
        manifest: Option<recant_syntax::manifest::Manifest>,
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

    pub fn load(name: &str) -> Result<Self, Exit> {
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
        let read_path = input.parse_path.to_string_lossy();
        input.src = stages::read(&read_path)?;
        Ok(input)
    }
}
