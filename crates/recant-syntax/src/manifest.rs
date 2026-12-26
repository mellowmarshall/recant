//! Project manifest discovery and the subset of TOML used by Recant.

use crate::edition::{self, DEFAULT_EDITION};
use crate::pkg::{LockMode, default_cache_dir, resolve_one};
use crate::pkg_dep::{ParsedDep, RemoteDependency, parse_inline_dep};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The project manifest filename.
pub const FILE: &str = "recant.toml";

/// Local paths for energy tooling, relative to the project root.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Energy {
    /// The default energy parameter set.
    pub params: Option<PathBuf>,
    /// The default entry-point budget file.
    pub budgets: Option<PathBuf>,
    /// The default energy lockfile.
    pub lock: Option<PathBuf>,
}

/// A project's configuration and its location on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    path: PathBuf,
    /// The package name.
    pub name: String,
    /// The package version.
    pub version: String,
    /// The pinned language edition, if present.
    pub edition: Option<&'static str>,
    /// Local package roots, keyed by import prefix.
    pub dependencies: BTreeMap<String, PathBuf>,
    #[doc = "Remote git or URL package dependencies, keyed by import prefix."]
    pub remote_dependencies: BTreeMap<String, RemoteDependency>,
    /// Defaults for energy tooling.
    pub energy: Energy,
    /// Optional test roots, relative to the project root.
    pub test_roots: Option<Vec<PathBuf>>,
}

/// A manifest read, parse or validation error.
#[derive(Clone, Debug)]
pub struct Error {
    /// The manifest path, or the directory where discovery failed.
    pub path: PathBuf,
    /// The one-based line for parse and validation errors.
    pub line: Option<usize>,
    /// A description of the problem.
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.path.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for Error {}

impl Manifest {
    /// The path to the manifest.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The directory containing the manifest.
    pub fn root(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    #[doc = "True when `name` is declared as either a local or remote dependency."]
    pub fn has_dependency(&self, name: &str) -> bool {
        self.dependencies.contains_key(name) || self.remote_dependencies.contains_key(name)
    }

    #[doc = "Total number of local and remote dependencies declared in `[dependencies]`."]
    pub fn dependency_count(&self) -> usize {
        self.dependencies.len() + self.remote_dependencies.len()
    }

    #[doc = "Resolve the directory root of dependency `name`, verifying `recant.lock` and cache for remote packages."]
    pub fn resolve_dependency_root(&self, name: &str) -> Result<Option<PathBuf>, String> {
        resolve_one(
            self,
            name,
            &default_cache_dir(self.root()),
            LockMode::Ensure,
        )
    }

    #[doc = "Resolve the directory root of dependency `name` strictly offline from `recant.lock` and local cache."]
    pub fn resolve_dependency_root_offline(&self, name: &str) -> Result<Option<PathBuf>, String> {
        resolve_one(
            self,
            name,
            &default_cache_dir(self.root()),
            LockMode::Offline,
        )
    }

    /// Find the closest manifest, up to and including the first Git root.
    pub fn discover(start_dir: &Path) -> Result<Option<Self>, Error> {
        Self::discover_reusing(start_dir, &[])
    }

    #[doc = "Find the closest manifest up to the first Git root, reusing any matching manifest in `existing` without re-reading it."]
    pub fn discover_reusing(start_dir: &Path, existing: &[Self]) -> Result<Option<Self>, Error> {
        let mut failed = HashMap::new();
        Self::discover_cached(start_dir, existing, None, None, &mut failed)
    }

    #[doc = "Find the closest manifest up to the first Git root, reusing valid manifests and failed manifest errors without re-reading `recant.toml`."]
    pub fn discover_cached(
        start_dir: &Path,
        existing: &[Self],
        shared_known: Option<&HashMap<PathBuf, Self>>,
        shared_failed: Option<&HashMap<PathBuf, Error>>,
        failed: &mut HashMap<PathBuf, Error>,
    ) -> Result<Option<Self>, Error> {
        let mut absent = HashSet::new();
        Self::discover_cached_absent(
            start_dir,
            existing,
            shared_known,
            shared_failed,
            failed,
            &mut absent,
        )
    }

    pub(crate) fn discover_cached_absent(
        start_dir: &Path,
        existing: &[Self],
        shared_known: Option<&HashMap<PathBuf, Self>>,
        shared_failed: Option<&HashMap<PathBuf, Error>>,
        failed: &mut HashMap<PathBuf, Error>,
        absent: &mut HashSet<PathBuf>,
    ) -> Result<Option<Self>, Error> {
        let io_error = |path: &Path, error: io::Error| Error {
            path: path.to_owned(),
            line: None,
            message: error.to_string(),
        };
        let abs = std::path::absolute(start_dir).map_err(|e| io_error(start_dir, e))?;
        let mut cursor = fs::metadata(&abs)
            .and_then(|_| fs::canonicalize(&abs))
            .unwrap_or(abs);
        loop {
            let dir = fs::metadata(&cursor)
                .and_then(|_| fs::canonicalize(&cursor))
                .unwrap_or_else(|_| cursor.clone());
            let path = dir.join(FILE);
            if let Some(known) = shared_known
                .and_then(|map| map.get(&path))
                .or_else(|| existing.iter().find(|m| m.path == path))
            {
                return Ok(Some(known.clone()));
            }
            if let Some(err) = shared_failed
                .and_then(|map| map.get(&path))
                .or_else(|| failed.get(&path))
            {
                return Err(err.clone());
            }
            if !absent.contains(&path) {
                match fs::read_to_string(&path) {
                    Ok(src) => match Self::parse(&path, &src) {
                        Ok(manifest) => return Ok(Some(manifest)),
                        Err(err) => {
                            failed.insert(path, err.clone());
                            return Err(err);
                        }
                    },
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        match fs::symlink_metadata(&path) {
                            Ok(_) => {
                                let err = io_error(&path, e);
                                failed.insert(path, err.clone());
                                return Err(err);
                            }
                            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                                absent.insert(path);
                            }
                            Err(e) => {
                                let err = io_error(&path, e);
                                failed.insert(path, err.clone());
                                return Err(err);
                            }
                        }
                    }
                    Err(e) => {
                        let err = io_error(&path, e);
                        failed.insert(path, err.clone());
                        return Err(err);
                    }
                }
            }
            match fs::symlink_metadata(dir.join(".git")) {
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error(&dir, e)),
            }
            let Some(parent) = dir.parent() else {
                break;
            };
            cursor = parent.to_path_buf();
        }
        Ok(None)
    }

    /// Parse a manifest with bare keys, single-line strings, string arrays,
    /// and inline dependency path tables. Unknown fields are errors.
    pub fn parse(path: &Path, src: &str) -> Result<Self, Error> {
        let mut input = Input {
            rest: src,
            path,
            line: 1,
        };
        let mut manifest = Self {
            path: path.to_owned(),
            name: String::new(),
            version: String::new(),
            edition: None,
            dependencies: BTreeMap::new(),
            remote_dependencies: BTreeMap::new(),
            energy: Energy::default(),
            test_roots: None,
        };
        let mut tables = BTreeMap::new();
        let mut keys = BTreeSet::new();
        let mut section = "";
        input.space(true);
        while !input.rest.is_empty() {
            if input.eat('[') {
                input.space(false);
                section = input.key()?;
                input.space(false);
                input.require(']')?;
                if !matches!(section, "package" | "dependencies" | "energy" | "test") {
                    return Err(input.error(format!("unknown table [{section}]")));
                }
                if tables.insert(section, input.line).is_some() {
                    return Err(input.error(format!("duplicate table [{section}]")));
                }
            } else {
                let key = input.key()?;
                input.space(false);
                input.require('=')?;
                input.space(false);
                if !keys.insert((section, key)) {
                    return Err(input.error(format!("duplicate key {key:?} in [{section}]")));
                }
                match (section, key) {
                    ("package", "name") => manifest.name = input.nonempty_string()?,
                    ("package", "version") => manifest.version = input.nonempty_string()?,
                    ("package", "edition") => {
                        let name = input.string()?;
                        manifest.edition = Some(
                            edition::lookup(&name)
                                .filter(|_| edition::is_supported(&name))
                                .ok_or_else(|| input.error(format!(
                                    "unsupported edition {name:?} (default edition: {DEFAULT_EDITION})"
                                )))?
                                .name,
                        );
                    }
                    ("dependencies", "std") => {
                        return Err(input.error("dependency name 'std' is reserved"));
                    }
                    ("dependencies", _) => match input.dependency()? {
                        ParsedDep::Path(path) => {
                            manifest.dependencies.insert(key.into(), path);
                        }
                        ParsedDep::Remote(remote) => {
                            manifest.remote_dependencies.insert(key.into(), remote);
                        }
                    },
                    ("energy", "params") => manifest.energy.params = Some(input.path()?),
                    ("energy", "budgets") => manifest.energy.budgets = Some(input.path()?),
                    ("energy", "lock") => manifest.energy.lock = Some(input.path()?),
                    ("test", "roots") => manifest.test_roots = Some(input.paths()?),
                    ("", _) => return Err(input.error("expected a table before any keys")),
                    _ => return Err(input.error(format!("unknown key {key:?} in [{section}]"))),
                }
            }
            input.space(false);
            if !input.rest.is_empty() && !input.eol() {
                return Err(input.error("expected end of line"));
            }
            input.space(true);
        }
        if manifest.name.is_empty() || manifest.version.is_empty() {
            return Err(Error {
                path: path.to_owned(),
                line: Some(tables.get("package").copied().unwrap_or(1)),
                message: "[package] requires name and version".into(),
            });
        }
        Ok(manifest)
    }
}

struct Input<'a> {
    rest: &'a str,
    path: &'a Path,
    line: usize,
}

impl<'a> Input<'a> {
    fn error(&self, message: impl Into<String>) -> Error {
        Error {
            path: self.path.to_owned(),
            line: Some(self.line),
            message: message.into(),
        }
    }

    fn eat(&mut self, ch: char) -> bool {
        if let Some(tail) = self.rest.strip_prefix(ch) {
            self.rest = tail;
            true
        } else {
            false
        }
    }

    fn require(&mut self, ch: char) -> Result<(), Error> {
        if self.eat(ch) {
            Ok(())
        } else {
            Err(self.error(format!("expected {ch:?}")))
        }
    }

    fn eol(&mut self) -> bool {
        if let Some(rest) = self
            .rest
            .strip_prefix("\r\n")
            .or_else(|| self.rest.strip_prefix('\n'))
        {
            self.rest = rest;
            self.line += 1;
            true
        } else {
            false
        }
    }

    fn space(&mut self, multiline: bool) {
        loop {
            self.rest = self.rest.trim_start_matches([' ', '\t']);
            if self.rest.starts_with('#') {
                self.rest = self.rest.find(['\r', '\n']).map_or("", |i| &self.rest[i..]);
            }
            if !multiline || !self.eol() {
                break;
            }
        }
    }

    fn key(&mut self) -> Result<&'a str, Error> {
        let end = self
            .rest
            .find(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '-'))
            .unwrap_or(self.rest.len());
        if end == 0 {
            return Err(self.error("expected a bare key"));
        }
        let (key, tail) = self.rest.split_at(end);
        self.rest = tail;
        Ok(key)
    }

    fn string(&mut self) -> Result<String, Error> {
        let Some(quote @ ('"' | '\'')) = self.rest.chars().next() else {
            return Err(self.error("expected a quoted string"));
        };
        self.eat(quote);
        let mut value = String::new();
        while let Some(ch) = self.rest.chars().next() {
            if ch == quote {
                self.eat(ch);
                return Ok(value);
            }
            if matches!(ch, '\u{0}'..='\u{8}' | '\u{a}'..='\u{1f}' | '\u{7f}') {
                break;
            }
            self.eat(ch);
            value.push(if ch == '\\' && quote == '"' {
                self.escape()?
            } else {
                ch
            });
        }
        Err(self.error("unterminated string or unescaped control character"))
    }

    fn escape(&mut self) -> Result<char, Error> {
        for (letter, value) in [
            ('"', '"'),
            ('\\', '\\'),
            ('b', '\u{8}'),
            ('f', '\u{c}'),
            ('n', '\n'),
            ('r', '\r'),
            ('t', '\t'),
        ] {
            if self.eat(letter) {
                return Ok(value);
            }
        }
        let digits = if self.eat('u') {
            4
        } else if self.eat('U') {
            8
        } else {
            return Err(self.error("invalid string escape"));
        };
        let hex = self
            .rest
            .get(..digits)
            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()));
        let value = hex
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .and_then(char::from_u32)
            .ok_or_else(|| self.error("invalid Unicode escape"))?;
        self.rest = &self.rest[digits..];
        Ok(value)
    }

    fn nonempty_string(&mut self) -> Result<String, Error> {
        let value = self.string()?;
        if value.is_empty() || value.contains('\0') {
            return Err(self.error("expected a nonempty string without NUL"));
        }
        Ok(value)
    }

    fn path(&mut self) -> Result<PathBuf, Error> {
        self.nonempty_string().map(PathBuf::from)
    }

    fn dependency(&mut self) -> Result<ParsedDep, Error> {
        if !self.eat('{') {
            return self.path().map(ParsedDep::Path);
        }
        let mut entries = Vec::new();
        self.space(false);
        if !self.eat('}') {
            loop {
                self.space(false);
                let key = self.key()?;
                self.space(false);
                self.require('=')?;
                self.space(false);
                let val = self.nonempty_string()?;
                entries.push((key.to_owned(), val));
                self.space(false);
                if self.eat('}') {
                    break;
                }
                self.require(',')?;
            }
        }
        parse_inline_dep(&entries).map_err(|msg| self.error(msg))
    }

    fn paths(&mut self) -> Result<Vec<PathBuf>, Error> {
        self.require('[')?;
        let mut paths = Vec::new();
        loop {
            self.space(true);
            if self.eat(']') {
                return Ok(paths);
            }
            paths.push(self.path()?);
            self.space(true);
            if self.eat(']') {
                return Ok(paths);
            }
            self.require(',')?;
        }
    }
}
